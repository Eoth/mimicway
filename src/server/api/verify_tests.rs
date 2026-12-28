//! `POST /api/verify` over HTTP: every call of a service that reached Mimicway is one the check knows of, whatever became
//! of it. The judge is what the test itself sent.
use crate::models::{MockConfig, Service};
use crate::server::test_support::{auth_disabled, mock_service, serve, temp_data_dir, test_state};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// A mocked service that answers after an hour, a relay to a target that never answers, and one that answers at once.
async fn services(delay_ms: u64) -> Vec<Service> {
    let mut slow = mock_service("slow", "late");
    slow.rules[0].method = "POST".into();
    slow.rules[0].response.chaos =
        Some(serde_json::from_value(json!({ "delay_ms": delay_ms })).unwrap());
    // Its connections are accepted by the system, and nobody reads them.
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut relay = mock_service("relay", "");
    relay.is_mocked = false;
    relay.real_target_url = format!("http://{}", silent.local_addr().unwrap());
    tokio::spawn(async move {
        let _silent = silent;
        std::future::pending::<()>().await
    });
    vec![slow, relay, mock_service("quick", "now")]
}

struct App {
    root: String,
    client: reqwest::Client,
}

impl App {
    async fn start() -> Self {
        Self::answering_after(3_600_000).await
    }

    async fn answering_after(delay_ms: u64) -> Self {
        let config = MockConfig {
            services: services(delay_ms).await,
            groups: vec![],
        };
        let data_dir = temp_data_dir("verify");
        let state = test_state(&data_dir, config, auth_disabled()).await;
        Self {
            root: serve(crate::server::build_router(state, &data_dir)).await,
            client: reqwest::Client::new(),
        }
    }

    async fn verify(&self, expectation: Value) -> (u16, Value) {
        let check = self.client.post(format!("{}/api/verify", self.root));
        let answer = check.json(&expectation).send().await.unwrap();
        (answer.status().as_u16(), answer.json().await.unwrap())
    }

    async fn logged(&self) -> Vec<(String, u64)> {
        let logs = self.client.get(format!("{}/api/logs", self.root));
        let logs: Vec<Value> = logs.send().await.unwrap().json().await.unwrap();
        let entry = |entry: &Value| {
            let mode = entry["mode"].as_str().unwrap().to_string();
            (mode, entry["status"].as_u64().unwrap())
        };
        logs.iter().map(entry).collect()
    }

    /// Waits for a check to find `found` calls, and says whether `count: 0` is still "verified" then.
    async fn found(&self, expectation: &Value, found: u64) -> bool {
        for _ in 0..500 {
            let verdict = self.verify(expectation.clone()).await.1;
            if verdict["found"] == found {
                return verdict["verified"] == true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{:?}", self.verify(expectation.clone()).await);
    }

    async fn connect(&self, request: &str) -> TcpStream {
        let address = self.root.strip_prefix("http://").unwrap();
        let mut client = TcpStream::connect(address).await.unwrap();
        client.write_all(request.as_bytes()).await.unwrap();
        client
    }
}

fn post(path: &str, length: usize, body: &str) -> String {
    format!("POST {path} HTTP/1.1\r\nhost: a\r\ncontent-length: {length}\r\n\r\n{body}")
}

#[tokio::test]
async fn a_call_without_an_answer_yet_or_ever_is_a_call() {
    let app = App::start().await;
    for (request, path) in [
        (post("/slow/pay", 2, "{}"), "/slow/pay"),
        (post("/slow/half", 9, "{}"), "/slow/half"),
        (post("/relay/pay", 2, "{}"), "/relay/pay"),
    ] {
        let none = json!({ "path": path, "count": 0 });
        assert_eq!(app.verify(none.clone()).await.1["verified"], true);
        let before = app.logged().await.len();
        let client = app.connect(&request).await;
        // In progress: known to the check, and not in the log yet.
        assert!(!app.found(&none, 1).await, "{path}");
        assert_eq!(app.logged().await.len(), before, "{path}");
        drop(client);
        for _ in 0..500 {
            if app.logged().await.len() > before {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(app.logged().await.len(), before + 1, "{path}");
        assert!(!app.found(&none, 1).await, "{path}");
    }
}

#[tokio::test]
async fn what_a_call_without_an_answer_holds_is_known_once_its_body_has_come() {
    let app = App::start().await;
    let with_id = |id: &str| {
        let condition = json!({
            "source": { "type": "JsonPointer", "key": "/id" },
            "operator": { "type": "Eq", "value": id }
        });
        json!({ "path": "/slow/*", "conditions": { "all_of": [condition] }, "count": 0 })
    };
    let _whole = app.connect(&post("/slow/pay", 10, r#"{"id":"7"}"#)).await;
    assert!(!app.found(&with_id("7"), 1).await);
    assert_eq!(app.verify(with_id("8")).await.1["verified"], true);
    // Of the second one, nobody knows what it holds.
    let _half = app.connect(&post("/slow/pay", 10, r#"{"id"#)).await;
    app.found(&json!({ "path": "/slow/*" }), 2).await;
    let verdict = app.verify(with_id("8")).await.1;
    assert_eq!(
        (&verdict["verified"], &verdict["undecided"]),
        (&json!(false), &json!(1))
    );
}

#[tokio::test]
async fn an_answer_without_a_rule_nor_a_target_is_logged_once() {
    let app = App::start().await;
    let too_long = crate::server::limits::MAX_SERVICE_BODY + 1;
    let mut client = app.connect(&post("/quick/pay", too_long, "{}")).await;
    let mut answer = [0; 12];
    client.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"HTTP/1.1 413");
    assert_eq!(app.logged().await, [("refused".to_string(), 413)]);
    let quick = app.client.get(format!("{}/quick/pay", app.root));
    assert_eq!(quick.send().await.unwrap().status().as_u16(), 200);
    let logged = [("mock".to_string(), 200), ("refused".to_string(), 413)];
    assert_eq!(app.logged().await, logged);
    let two = app
        .verify(json!({ "path": "/quick/pay", "count": 2 }))
        .await;
    assert_eq!(two.1["verified"], true);
}

#[tokio::test]
async fn a_call_in_progress_goes_with_its_service() {
    let app = App::start().await;
    let _client = app.connect(&post("/slow/pay", 2, "{}")).await;
    let none = json!({ "count": 0 });
    assert!(!app.found(&none, 1).await);
    let gone = app.client.delete(format!("{}/api/services/slow", app.root));
    assert!(gone.send().await.unwrap().status().is_success());
    assert_eq!(app.verify(none).await.1["verified"], true);
}

#[tokio::test]
async fn a_path_that_no_service_answers_is_refused() {
    let app = App::start().await;
    let (status, refusal) = app
        .verify(json!({ "path": "/payments/7", "count": 0 }))
        .await;
    assert_eq!(status, 400);
    assert!(refusal["error"].as_str().unwrap().contains("/payments/7"));
    let other = json!({ "service": "quick", "path": "/slow/pay", "count": 0 });
    assert_eq!(app.verify(other).await.0, 400);
    let misspelled = json!({ "path": "/quick/*", "conditions": { "allOf": [] } });
    let (status, refusal) = app.verify(misspelled).await;
    assert_eq!(status, 422, "{refusal}");
    assert!(refusal["error"].as_str().unwrap().contains("allOf"));
}

/// What is still being answered when a test starts again belongs to the one before, whatever starts it again.
#[tokio::test]
async fn a_call_begun_before_starting_again_is_not_one_of_what_follows() {
    let app = App::answering_after(1_500).await;
    let slow = format!("{}/api/services/slow", app.root);
    let service: Value = app
        .client
        .get(&slow)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    for again in ["reset", "clear", "recreate"] {
        let mut client = app.connect(&post("/slow/pay", 2, "{}")).await;
        app.found(&json!({ "path": "/slow/pay" }), 1).await;
        let api = |path: &str| format!("{}/api/{path}", app.root);
        let done = match again {
            "reset" => vec![app.client.post(api("runtime/reset"))],
            "clear" => vec![app.client.delete(api("logs"))],
            _ => vec![
                app.client.delete(&slow),
                app.client.post(api("services")).json(&service),
            ],
        };
        for request in done {
            assert!(
                request.send().await.unwrap().status().is_success(),
                "{again}"
            );
        }
        let none = json!({ "path": "/slow/pay", "count": 0 });
        assert_eq!(
            app.verify(none.clone()).await.1["verified"],
            true,
            "{again}"
        );
        let mut answer = [0; 12];
        client.read_exact(&mut answer).await.unwrap();
        assert_eq!(&answer, b"HTTP/1.1 200", "{again}");
        assert_eq!(app.verify(none).await.1["verified"], true, "{again}");
        assert_eq!(app.logged().await, [], "{again}");
        // The next one counts.
        let next = app.client.post(format!("{}/slow/pay", app.root)).send();
        assert_eq!(next.await.unwrap().status().as_u16(), 200);
        let one = json!({ "path": "/slow/pay", "count": 1 });
        assert_eq!(app.verify(one).await.1["verified"], true, "{again}");
        let cleared = app.client.delete(api("logs")).send().await;
        assert!(cleared.unwrap().status().is_success());
    }
}
