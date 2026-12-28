// Files sent to the management API, then answered by rules, through the connection loop the server runs with. An HTTP
// client reads them, and must get the bytes that were sent.
use crate::models::{BodyFile, HeaderEntry, MockConfig, Service};
use crate::server::limits::Limits;
use crate::server::test_support::{auth_disabled, mock_service, temp_data_dir, test_state};
use crate::server::validation::validate_service;
use crate::store::MAX_FILE_BYTES;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

async fn start() -> (String, crate::server::AppState) {
    let data = temp_data_dir("api-files");
    let empty = MockConfig {
        services: vec![],
        groups: vec![],
    };
    let state = test_state(&data, empty, auth_disabled()).await;
    let limits = Limits::default();
    let app = crate::server::build_router_with(
        state.clone(),
        crate::server::ui_files::UiSource::Directory(data.clone()),
        crate::server::browser_guard::BrowserGuard::new(""),
        limits.clone(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        crate::server::limits::serve(listener, app, &limits, std::future::pending()).await;
    });
    (address, state)
}

async fn send(address: &str, bytes: Vec<u8>) -> (u16, Value) {
    let request = reqwest::Client::new().post(format!("{address}/api/files"));
    let response = request.body(bytes).send().await.unwrap();
    let status = response.status().as_u16();
    (status, response.json().await.unwrap_or_default())
}

fn answering_with(name: &str, sha256: &str, chaos: Value) -> Service {
    let mut service = mock_service(name, "the body it replaces");
    let response = &mut service.rules[0].response;
    response.headers = vec![HeaderEntry {
        name: "Content-Type".into(),
        value: "application/pdf".into(),
    }];
    response.file = Some(BodyFile {
        sha256: sha256.into(),
        name: "invoice.pdf".into(),
    });
    response.chaos = serde_json::from_value(chaos).unwrap();
    service
}

/// Every byte there is, in an order that repeats at no power of two: a piece out of place shows.
fn bytes(length: usize) -> Vec<u8> {
    (0..length)
        .map(|at| (at % 251 + at / 65_521) as u8)
        .collect()
}

#[tokio::test]
async fn a_rule_returns_a_file_byte_for_byte() {
    let (address, state) = start().await;
    let mut services = Vec::new();
    let lengths = [0, 1, 65_536, 65_537, MAX_FILE_BYTES];
    for length in lengths {
        let (status, kept) = send(&address, bytes(length)).await;
        assert_eq!(status, 201, "{length}: {kept}");
        let sha256 = kept["sha256"].as_str().unwrap();
        let service = answering_with(&format!("f{length}"), sha256, Value::Null);
        validate_service(&service).unwrap();
        services.push(service);
    }
    let groups = vec![];
    let config = MockConfig { services, groups };
    state.store.replace(config).await.unwrap();
    for length in lengths {
        let url = format!("{address}/f{length}");
        let response = reqwest::get(&url).await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-type"], "application/pdf");
        assert_eq!(response.content_length(), Some(length as u64));
        assert!(response.bytes().await.unwrap() == bytes(length), "{length}");
    }
}

#[tokio::test]
async fn a_file_is_cut_or_slowed_by_the_failures_of_its_rule() {
    let (address, state) = start().await;
    let (_, kept) = send(&address, bytes(200_000)).await;
    let sha256 = kept["sha256"].as_str().unwrap();
    let cut = json!({"error_rate": 1.0, "fault": "MidBody"});
    let slow = json!({"error_rate": 0.0, "bytes_per_second": 400_000});
    let config = MockConfig {
        services: vec![
            answering_with("cut", sha256, cut),
            answering_with("slow", sha256, slow),
        ],
        groups: vec![],
    };
    state.store.replace(config).await.unwrap();
    let mut response = reqwest::get(format!("{address}/cut")).await.unwrap();
    let mut read = Vec::new();
    while let Ok(Some(part)) = response.chunk().await {
        read.extend_from_slice(&part);
    }
    assert!(read == bytes(200_000)[..100_000], "{} bytes", read.len());
    let since = Instant::now();
    let response = reqwest::get(format!("{address}/slow")).await.unwrap();
    assert!(response.bytes().await.unwrap() == bytes(200_000));
    assert!(since.elapsed() >= Duration::from_millis(500));
}

#[tokio::test]
async fn a_file_that_is_not_here_is_said_by_its_rule() {
    let (address, state) = start().await;
    let elsewhere = "ab".repeat(32);
    // The second one as a configuration edited by hand may say it: nothing outside the files is read.
    let config = MockConfig {
        services: vec![
            answering_with("missing", &elsewhere, Value::Null),
            answering_with("outside", "../mock-config.yaml", Value::Null),
        ],
        groups: vec![],
    };
    state.store.replace(config).await.unwrap();
    for name in ["missing", "outside"] {
        let response = reqwest::get(format!("{address}/{name}")).await.unwrap();
        assert_eq!(response.status(), 500);
        let said = response.text().await.unwrap();
        assert!(said.contains("invoice.pdf"), "{said}");
    }
}

#[tokio::test]
async fn a_file_is_read_back_as_a_download_and_one_too_large_is_refused() {
    let (address, _) = start().await;
    let page = b"<script>alert(1)</script>".to_vec();
    let (_, kept) = send(&address, page.clone()).await;
    let sha256 = kept["sha256"].as_str().unwrap();
    let response = reqwest::get(format!("{address}/api/files/{sha256}"));
    let response = response.await.unwrap();
    let header = |name: &str| response.headers()[name].to_str().unwrap().to_string();
    assert_eq!(header("content-type"), "application/octet-stream");
    assert_eq!(header("content-disposition"), "attachment");
    assert_eq!(header("x-content-type-options"), "nosniff");
    assert_eq!(response.bytes().await.unwrap(), page);
    for unknown in ["ab".repeat(32), "..%2Fmock-config.yaml".into()] {
        let response = reqwest::get(format!("{address}/api/files/{unknown}"));
        assert_eq!(response.await.unwrap().status(), 404);
    }
    let (status, _) = send(&address, vec![0; MAX_FILE_BYTES + 1]).await;
    assert_eq!(status, 413);
}

#[test]
fn a_file_that_no_response_can_hold_is_refused() {
    let digest = "ab".repeat(32);
    let refused = |change: &dyn Fn(&mut Service), words: &str| {
        let mut service = answering_with("files", &digest, Value::Null);
        change(&mut service);
        let said = validate_service(&service).unwrap_err().message;
        assert!(said.contains(words), "{said}");
    };
    let response = |service: &mut Service, change: &dyn Fn(&mut crate::models::MockResponse)| {
        change(&mut service.rules[0].response)
    };
    refused(
        &|s| response(s, &|r| r.file.as_mut().unwrap().sha256 = "../a".into()),
        "SHA-256",
    );
    refused(
        &|s| response(s, &|r| r.file.as_mut().unwrap().name = " ".into()),
        "has a name",
    );
    refused(&|s| response(s, &|r| r.status = 204), "status 204");
    let events = json!({"events": [{"data": "a"}]});
    let events: crate::models::EventStream = serde_json::from_value(events).unwrap();
    refused(
        &|s| response(s, &|r| r.events = Some(events.clone())),
        "not both",
    );
}
