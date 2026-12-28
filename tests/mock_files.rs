//! `MOCKS_DIR`, `mimicway validate` and `mimicway schema`, run as the binary: a mock committed in a repository reaches a
//! running instance, however the files are put there, and an invalid one fails the command with the words of the
//! interface.
#![cfg(unix)]

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::time::{Duration, Instant, sleep, timeout};

fn empty_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mimicway-files-{}", fastrand::u64(..)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn service(name: &str, text: &str) -> String {
    format!(
        "name: {name}\nis_mocked: true\nrules:\n- name: r\n  method: GET\n  response:\n    body:\n    - {{type: Literal, value: {text}}}\n"
    )
}

struct App {
    url: String,
    client: reqwest::Client,
    _child: Child,
}

impl App {
    async fn reading(mocks: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mimicway"))
            .env_clear()
            .env("DATA_PATH", empty_dir())
            .env("MOCKS_DIR", mocks)
            .env("PORT", "0")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut said = BufReader::new(child.stdout.take().unwrap()).lines();
        let url = timeout(Duration::from_secs(20), async {
            loop {
                let line = said.next_line().await.unwrap().expect("an address");
                if let Some(url) = line.strip_prefix("Open Mimicway in a browser: ") {
                    return url.to_string();
                }
            }
        });
        let url = url.await.expect("an address in time");
        // The logs go on: an output nobody reads would stop the server.
        tokio::spawn(async move { while let Ok(Some(_)) = said.next_line().await {} });
        Self {
            url,
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            _child: child,
        }
    }

    async fn get(&self, path: &str) -> String {
        let answer = self.client.get(format!("{}{path}", self.url)).send().await;
        answer.unwrap().text().await.unwrap()
    }

    /// Where the system has no watch left to give, which an editor open on a large project is enough for, the files are
    /// read on demand. The CI has some, and proves the rest.
    async fn told(&self) {
        let source = self.get("api/config/source").await;
        if source.contains("\"followed\":false") && std::env::var_os("GITHUB_ACTIONS").is_none() {
            eprintln!("NO WATCH left on this machine: the files are read again on demand");
            let reload = self.client.post(format!("{}api/config/reload", self.url));
            reload.send().await.unwrap();
        }
    }

    async fn answers(&self, path: &str, text: &str) {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let said = self.get(path).await;
            if said == text {
                return;
            }
            assert!(Instant::now() < until, "{path} says {said:?}, not {text:?}");
            self.told().await;
            sleep(Duration::from_millis(50)).await;
        }
    }
}

#[tokio::test]
async fn a_changed_file_reaches_the_running_instance() {
    let mocks = empty_dir();
    std::fs::write(mocks.join("shop.yaml"), service("shop", "one")).unwrap();
    let app = App::reading(&mocks).await;
    app.answers("shop", "one").await;
    // Written in place, replaced by a rename as an editor or git does, in a new directory, then removed.
    std::fs::write(mocks.join("shop.yaml"), service("shop", "two")).unwrap();
    app.answers("shop", "two").await;
    std::fs::write(mocks.join(".new"), service("shop", "three")).unwrap();
    std::fs::rename(mocks.join(".new"), mocks.join("shop.yaml")).unwrap();
    app.answers("shop", "three").await;
    std::fs::create_dir(mocks.join("team")).unwrap();
    std::fs::write(mocks.join("team/pay.yaml"), service("pay", "paid")).unwrap();
    app.answers("pay", "paid").await;
    std::fs::write(mocks.join("team/pay.yaml"), service("pay", "refused")).unwrap();
    app.answers("pay", "refused").await;

    // A wrong file changes nothing, and is said.
    std::fs::write(
        mocks.join("team/wrong.yaml"),
        "name: a b\nis_mocked: true\n",
    )
    .unwrap();
    std::fs::write(mocks.join("shop.yaml"), service("shop", "four")).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while !app
        .get("api/config/source")
        .await
        .contains("team/wrong.yaml")
    {
        assert!(Instant::now() < until);
        app.told().await;
        sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(app.get("shop").await, "three");
    std::fs::remove_file(mocks.join("team/wrong.yaml")).unwrap();
    app.answers("shop", "four").await;

    // The management API changes nothing of it.
    let reset = app.client.delete(format!("{}api/config/reset", app.url));
    let refused = reset.send().await.unwrap();
    assert_eq!(refused.status().as_u16(), 409);
    assert!(refused.text().await.unwrap().contains("read from files"));
    assert_eq!(app.get("shop").await, "four");
}

/// As Kubernetes mounts a ConfigMap, whose files are links behind one that turns, and as git-sync does.
#[tokio::test]
async fn a_link_turned_to_other_files_is_followed() {
    let root = empty_dir();
    for (revision, text) in [("r1", "one"), ("r2", "two"), ("r3", "three")] {
        let mocks = root.join(revision).join("mocks");
        std::fs::create_dir_all(&mocks).unwrap();
        std::fs::write(mocks.join("shop.yaml"), service("shop", text)).unwrap();
    }
    let turn = |link: &Path, to: &str| {
        let new = link.with_file_name(".turning");
        symlink(to, &new).unwrap();
        std::fs::rename(&new, link).unwrap();
    };
    let current = root.join("current");
    turn(&current, "r1");
    let of_git = App::reading(&current.join("mocks")).await;

    let mounted = empty_dir();
    let data = mounted.join("..data");
    turn(&data, root.join("r1/mocks").to_str().unwrap());
    symlink("..data/shop.yaml", mounted.join("shop.yaml")).unwrap();
    let of_map = App::reading(&mounted).await;

    of_git.answers("shop", "one").await;
    of_map.answers("shop", "one").await;
    for (revision, text) in [("r2", "two"), ("r3", "three")] {
        turn(&current, revision);
        turn(&data, root.join(revision).join("mocks").to_str().unwrap());
        of_git.answers("shop", text).await;
        of_map.answers("shop", text).await;
    }
}

/// Every name on the way to what is read is watched, wherever it is and even while nothing is there.
#[tokio::test]
async fn a_change_is_seen_on_the_way_to_the_files_as_well() {
    let root = empty_dir();
    let mocks = root.join("app/mocks");
    std::fs::create_dir_all(&mocks).unwrap();
    // Two links one after the other, to a file in a directory of its own.
    let away = root.join("away");
    std::fs::create_dir_all(away.join("one")).unwrap();
    std::fs::create_dir_all(away.join("two")).unwrap();
    std::fs::write(away.join("one/pay.yaml"), service("pay", "one")).unwrap();
    std::fs::write(away.join("two/pay.yaml"), service("pay", "two")).unwrap();
    symlink("one", away.join("stable")).unwrap();
    symlink("../../away/stable/pay.yaml", mocks.join("pay.yaml")).unwrap();
    let app = App::reading(&mocks).await;
    app.answers("pay", "one").await;
    std::fs::write(away.join("one/pay.yaml"), service("pay", "more")).unwrap();
    app.answers("pay", "more").await;
    symlink("two", away.join("turning")).unwrap();
    std::fs::rename(away.join("turning"), away.join("stable")).unwrap();
    app.answers("pay", "two").await;

    // The files that rules answer with, behind a link to their directory.
    let digest = "7692c3ad3540bb803c020b3aee66cd8887123234ea0c6e7143c0add73ff431ed"; // of "one"
    let answer = format!(
        "name: file\nis_mocked: true\nrules:\n- name: r\n  method: GET\n  response: {{file: {{sha256: {digest}, name: a}}}}\n"
    );
    std::fs::create_dir(away.join("answers")).unwrap();
    symlink("../../away/answers", mocks.join("files")).unwrap();
    std::fs::write(mocks.join("file.yaml"), answer).unwrap();
    sleep(Duration::from_millis(700)).await;
    std::fs::write(away.join("answers/a.txt"), "one").unwrap();
    app.answers("file", "one").await;
    std::fs::remove_file(mocks.join("file.yaml")).unwrap();

    // The directory is gone for longer than a change is waited for, with the one that holds it, then back.
    std::fs::rename(root.join("app"), root.join("gone")).unwrap();
    sleep(Duration::from_millis(700)).await;
    assert_eq!(app.get("pay").await, "two");
    std::fs::create_dir(root.join("app")).unwrap();
    sleep(Duration::from_millis(300)).await;
    std::fs::create_dir(&mocks).unwrap();
    std::fs::write(mocks.join("pay.yaml"), service("pay", "back")).unwrap();
    app.answers("pay", "back").await;
    std::fs::write(mocks.join("pay.yaml"), service("pay", "again")).unwrap();
    app.answers("pay", "again").await;
}

/// `MOCKS_DIR=. mimicway > server.log`: what the server writes among the mocks does not have it read them again.
#[tokio::test]
async fn a_log_among_the_mocks_is_no_change_of_them() {
    let mocks = empty_dir();
    std::fs::write(mocks.join("shop.yaml"), service("shop", "one")).unwrap();
    let log = std::fs::File::create(mocks.join("server.log")).unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_mimicway"))
        .env_clear()
        .env("MOCKS_DIR", ".")
        .env("PORT", "0")
        .current_dir(&mocks)
        .stdout(log)
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    sleep(Duration::from_secs(2)).await;
    server.kill().await.unwrap();
    let log = std::fs::read_to_string(mocks.join("server.log")).unwrap();
    let times = log.matches("mocks read from their files").count();
    // Its data come in `./data`: a new directory may be one of mocks.
    assert!((1..=2).contains(&times), "{log}");
}

/// A home that others may go through and not list: a link in it may be turned without anybody being told.
#[tokio::test]
async fn a_link_where_nothing_can_be_watched_is_said_not_to_be_followed() {
    use std::os::unix::fs::PermissionsExt;
    let root = empty_dir();
    let allowed = |mode| std::fs::set_permissions(&root, PermissionsExt::from_mode(mode));
    std::fs::create_dir(root.join("one")).unwrap();
    std::fs::write(root.join("one/shop.yaml"), service("shop", "one")).unwrap();
    symlink("one", root.join("current")).unwrap();
    allowed(0o311).unwrap();
    if std::fs::read_dir(&root).is_ok() {
        return; // The super-user lists everything.
    }
    let app = App::reading(&root.join("current")).await;
    app.answers("shop", "one").await;
    sleep(Duration::from_millis(500)).await;
    let source = app.get("api/config/source").await;
    allowed(0o755).unwrap();
    assert!(source.contains("\"followed\":false"), "{source}");
}

fn run(args: &[&str]) -> (Option<i32>, String, String) {
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_mimicway"))
        .args(args)
        .env_clear()
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (run.status.code(), text(run.stdout), text(run.stderr))
}

#[tokio::test]
async fn validate_fails_with_the_words_of_the_interface_where_the_server_would() {
    let mocks = empty_dir();
    let dir = mocks.to_str().unwrap();
    std::fs::write(mocks.join("shop.yaml"), service("shop", "one")).unwrap();
    let (code, said, _) = run(&["validate", dir]);
    assert_eq!(
        (code, said.as_str()),
        (Some(0), "Valid. Files: 1; services: 1; groups: 0.\n")
    );

    let wrong = r#"{"services": [{"name": "a b", "listen_path": "", "real_target_url": "", "is_mocked": true,
        "wsdl_mode": "auto", "rules": []}], "groups": []}"#;
    std::fs::write(mocks.join("wrong.json"), wrong).unwrap();
    let app = App::reading(&{
        let good = empty_dir();
        std::fs::write(good.join("ok.yaml"), service("ok", "ok")).unwrap();
        good
    })
    .await;
    let put = app.client.put(format!("{}api/config", app.url));
    let import = put.header("content-type", "application/json").body(wrong);
    let refusal: serde_json::Value = import.send().await.unwrap().json().await.unwrap();
    let message = refusal["error"].as_str().unwrap();
    let (code, said, problems) = run(&["validate", dir]);
    assert_eq!((code, said.as_str()), (Some(1), ""));
    assert_eq!(problems, format!("wrong.json: {message}\n"));

    let started = std::process::Command::new(env!("CARGO_BIN_EXE_mimicway"))
        .env_clear()
        .env("MOCKS_DIR", dir)
        .env("DATA_PATH", empty_dir())
        .env("PORT", "0")
        .output()
        .unwrap();
    assert_eq!(started.status.code(), Some(2));
    assert!(String::from_utf8(started.stderr).unwrap().contains(message));
}

#[test]
fn schema_prints_a_json_schema() {
    let (code, said, _) = run(&["schema"]);
    assert_eq!(code, Some(0));
    let schema: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert!(jsonschema::validator_for(&schema).is_ok());
}

/// The YAML examples of the page, each in the file it names.
fn examples(page: &str) -> Vec<(String, String)> {
    let mut blocks = page.split("```yaml\n");
    let mut said = blocks.next().unwrap();
    let mut examples = Vec::new();
    for block in blocks {
        let (text, after) = block.split_once("```").unwrap();
        let file = said.rsplit("`mocks/").next().unwrap();
        examples.push((
            file.split('`').next().unwrap().to_string(),
            text.to_string(),
        ));
        said = after;
    }
    examples
}

#[tokio::test]
async fn the_examples_of_the_page_answer_as_it_says() {
    let pages = [
        include_str!("../docs/en/mocks-as-files.md"),
        include_str!("../docs/fr/mocks-as-files.md"),
    ];
    let [english, french] = pages.map(examples);
    // The third is a line for an editor.
    let (english, french) = (&english[..2], &french[..2]);
    assert_eq!(english, french);
    let mocks = empty_dir();
    for (file, text) in english {
        std::fs::write(mocks.join(file), text).unwrap();
    }
    // Where the page has the schema kept.
    std::fs::write(mocks.join("mimicway.schema.json"), run(&["schema"]).1).unwrap();
    let app = App::reading(&mocks).await;
    let answer = app.get("shop1/orders/orders/42").await;
    assert_eq!(answer, r#"{"id": "42", "status": "paid"}"#);
}
