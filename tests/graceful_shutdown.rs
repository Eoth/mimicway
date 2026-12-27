//! Open the address printed by the binary, then stop it the way Kubernetes, Docker and systemd do (SIGTERM).
#![cfg(unix)]

use std::fs;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::time::{Duration, timeout};

#[tokio::test]
async fn the_announced_address_opens_the_ui_and_sigterm_drains_pending_writes() {
    let data_dir = std::env::temp_dir().join(format!("mimicway-sigterm-{}", fastrand::u64(..)));
    fs::create_dir_all(&data_dir).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mimicway"))
        .env_clear()
        .env("DATA_PATH", &data_dir)
        .env("STATIC_DIR", "frontend")
        .env("PORT", "0")
        .env("RUST_LOG", "off")
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("start the binary");

    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = timeout(Duration::from_secs(10), stdout.next_line())
        .await
        .expect("no interface address on stdout")
        .unwrap()
        .unwrap();
    let url = line.strip_prefix("Open Mimicway in a browser: ").unwrap();
    assert!(url.starts_with("http://127.0.0.1:") && url.ends_with('/'));
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let page = client.get(url).send().await.unwrap();
    assert_eq!(page.status(), 200);
    let html = page.text().await.unwrap();
    assert!(html.contains("<title>Mimicway</title>"));

    let service = serde_json::json!({
        "name": "drained", "listen_path": "", "real_target_url": "", "is_mocked": true,
        "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
    });
    let created = client
        .post(format!("{url}api/services"))
        .json(&service)
        .send()
        .await
        .unwrap();
    assert_eq!(created.status().as_u16(), 201);

    let killed = Command::new("kill")
        .arg("-TERM")
        .arg(child.id().unwrap().to_string())
        .status()
        .await
        .unwrap();
    assert!(killed.success());
    let status = child.wait().await.unwrap();
    assert_eq!(
        status.code(),
        Some(0),
        "SIGTERM must trigger the graceful shutdown, got {status:?}"
    );

    assert_eq!(stdout.next_line().await.unwrap(), None);
    let yaml = fs::read_to_string(data_dir.join("mock-config.yaml")).unwrap();
    assert!(
        yaml.contains("drained"),
        "the last mutation must be on disk after the drain"
    );
    let _ = fs::remove_dir_all(&data_dir);
}
