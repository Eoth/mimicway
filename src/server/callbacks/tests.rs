// Callbacks received by a real server, sent by the real router over real sockets.
//
// What this does not see: the system's HTTP proxy variables, which a test cannot set for itself alone; a name that
// resolves to a special address (engine/proxy/targets/tests.rs judges the resolver they share); and the form
// (frontend/e2e/callbacks.spec.js).
use super::*;
use crate::engine::{AllowedTargets, ProxyClient};
use crate::models::MockConfig;
use crate::server::test_support::{auth_disabled, mock_service, serve, temp_data_dir, test_state};
use crate::server::validation::validate_service;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Debug, Clone)]
struct Received {
    at: Instant,
    line: String,
    headers: HeaderMap,
    body: String,
}
type Inbox = Arc<Mutex<Vec<Received>>>;

/// A server that keeps every request, and answers 202, or 302 to `/moved`.
async fn receiver() -> (String, Inbox) {
    async fn keep(State(inbox): State<Inbox>, request: Request) -> (StatusCode, HeaderMap) {
        let at = Instant::now();
        let (parts, body) = request.into_parts();
        let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        inbox.lock().unwrap().push(Received {
            at,
            line: format!("{} {}", parts.method, parts.uri),
            headers: parts.headers,
            body: String::from_utf8(body.to_vec()).unwrap(),
        });
        let mut headers = HeaderMap::new();
        if parts.uri.path() != "/moved" {
            return (StatusCode::ACCEPTED, headers);
        }
        headers.insert(header::LOCATION, HeaderValue::from_static("/elsewhere"));
        (StatusCode::FOUND, headers)
    }
    let inbox = Inbox::default();
    let app = axum::Router::new().fallback(keep).with_state(inbox.clone());
    (serve(app).await, inbox)
}

fn service(name: &str, callbacks: Value) -> Service {
    let mut service = mock_service(name, "accepted");
    service.rules[0].method = "POST".into();
    service.rules[0].response.callbacks = serde_json::from_value(callbacks).unwrap();
    service
}

async fn start_with(service: Service, change: impl FnOnce(&mut AppState)) -> (String, AppState) {
    let data = temp_data_dir("callbacks");
    let config = MockConfig {
        services: vec![service],
        groups: vec![],
    };
    let mut state = test_state(&data, config, auth_disabled()).await;
    change(&mut state);
    let app = crate::server::build_router(state.clone(), &data);
    (serve(app).await, state)
}

async fn start(service: Service) -> (String, AppState) {
    start_with(service, |_| {}).await
}

async fn post(url: String, body: impl Into<reqwest::Body>) -> reqwest::Response {
    let request = reqwest::Client::new().post(url).body(body);
    request.send().await.unwrap()
}

/// The callbacks of the log, the oldest first, once there are `count`.
async fn logged(state: &AppState, count: usize) -> Vec<Value> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let mut entries = state.request_log.recent(200);
        entries.reverse();
        entries.retain(|entry| entry.mode == "callback");
        if entries.len() >= count {
            let entries = entries
                .iter()
                .map(|entry| serde_json::to_value(entry).unwrap());
            return entries.collect();
        }
        assert!(Instant::now() < deadline, "{} of {count}", entries.len());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn callbacks_carry_the_values_of_the_request_in_the_order_written() {
    let (there, inbox) = receiver().await;
    let (base, state) = start(service(
        "pay",
        json!([
            {
                "url": "{{body.callback_url}}/{{body.id}}?token=s3cret", "delay_ms": 300,
                "headers": [{"name": "X-Order", "value": "{{query.order}}"}, {"name": "X-Bad", "value": "{{body.lines}}"}],
                "body": "{\"id\": \"{{body.id}}\", \"status\": \"processing\"}"
            },
            {"url": format!("{there}/done"), "method": "PUT", "body": "done {{body.id}}"}
        ]),
    ))
    .await;
    let asked = json!({"id": "p-42", "callback_url": there, "lines": "a\nb"}).to_string();
    let answer = post(format!("{base}/pay?order=7"), asked).await;
    assert_eq!(answer.text().await.unwrap(), "accepted");
    let answered = Instant::now();

    let entries = logged(&state, 2).await;
    let received = inbox.lock().unwrap().clone();
    let [first, second] = &received[..] else {
        panic!("{received:?}");
    };
    assert_eq!(first.line, "POST /p-42?token=s3cret");
    assert!(first.at - answered >= Duration::from_millis(250));
    assert_eq!(first.body, r#"{"id": "p-42", "status": "processing"}"#);
    assert_eq!(first.headers["x-order"], "7");
    assert!(!first.headers.contains_key("x-bad"), "{:?}", first.headers);
    assert_eq!(first.headers["content-type"], "application/json");
    assert_eq!(first.headers[HOP_HEADER], "callback");
    assert_eq!(second.line, "PUT /done");
    assert_eq!(second.body, "done p-42");
    assert!(!second.headers.contains_key("content-type"));

    let entry = &entries[0];
    let said = [
        &entry["method"],
        &entry["path"],
        &entry["target_url"],
        &entry["status"],
    ];
    let target = format!("{there}/p-42");
    assert_eq!(
        said,
        [&json!("POST"), &json!("/p-42"), &json!(target), &json!(202)]
    );
    assert_eq!(entry["rule_matched"], "any");
    assert_eq!(
        entry["callback"],
        json!({"body": first.body, "body_truncated": false})
    );
    assert!(!entries[0].to_string().contains("s3cret"));
}

#[tokio::test]
async fn a_callback_leaves_once_the_response_is_over() {
    let (there, inbox) = receiver().await;
    let callbacks = json!([{"url": there}]);
    let mut slow = service("slow", callbacks.clone());
    let chaos =
        json!({"delay_ms": 0, "error_rate": 0.0, "error_status": 500, "bytes_per_second": 10});
    slow.rules[0].response.chaos = Some(serde_json::from_value(chaos).unwrap());
    let mut stream = service("stream", callbacks.clone());
    let events = json!({"events": [{"data": "1"}, {"data": "2", "delay_ms": 600}]});
    stream.rules[0].response.events = Some(serde_json::from_value(events).unwrap());
    let mut empty = service("empty", callbacks);
    empty.rules[0].response.body.clear();
    empty.rules[0].response.status = 204;
    for service in [slow, stream, empty] {
        let name = service.name.clone();
        let (base, state) = start(service).await;
        post(format!("{base}/{name}"), "")
            .await
            .bytes()
            .await
            .unwrap();
        let read = Instant::now();
        logged(&state, 1).await;
        let received = inbox.lock().unwrap().pop().unwrap();
        assert!(received.at > read, "{name}");
    }
}

#[tokio::test]
async fn a_rule_that_fails_to_answer_calls_nobody_back() {
    let (there, inbox) = receiver().await;
    let failing = |chaos: Value| {
        let mut service = service("svc", json!([{"url": there}]));
        service.rules[0].response.chaos = Some(serde_json::from_value(chaos).unwrap());
        service
    };
    for chaos in [
        json!({"delay_ms": 0, "error_rate": 1.0, "error_status": 503}),
        json!({"delay_ms": 0, "error_rate": 1.0, "error_status": 503, "fault": "NoResponse"}),
        json!({"delay_ms": 0, "error_rate": 1.0, "error_status": 503, "fault": "MidBody"}),
    ] {
        let (base, _) = start(failing(chaos)).await;
        let _ = reqwest::Client::new()
            .post(format!("{base}/svc"))
            .send()
            .await;
    }
    let limited = json!({"delay_ms": 0, "error_rate": 0.0, "error_status": 500, "limit": {"calls": 1, "seconds": 60}});
    let (base, state) = start(failing(limited)).await;
    for status in [200, 429] {
        let answer = post(format!("{base}/svc"), "").await;
        assert_eq!(answer.status(), status);
    }
    logged(&state, 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(inbox.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_callback_that_no_server_answers_says_why() {
    let (there, inbox) = receiver().await;
    let nobody = crate::test_ports::reserve_port();
    let big = "x".repeat(MAX_BYTES + 1);
    let service = |url: &str| service("svc", json!([{"url": url, "body": "{{body.text}}"}]));
    let table: Vec<(Service, &str, u16, Option<&str>)> = vec![
        (service("{{query.none}}"), "", 0, Some("bad_address")),
        (
            service("{{body.to}}"),
            "file:///etc/passwd",
            0,
            Some("bad_address"),
        ),
        (
            service("{{body.to}}"),
            "http://169.254.169.254/latest",
            0,
            Some("refused_target"),
        ),
        (
            service("{{body.to}}"),
            "http://[::ffff:a9fe:a9fe]/",
            0,
            Some("refused_target"),
        ),
        (
            service("{{body.to}}"),
            "http://0.0.0.0/",
            0,
            Some("refused_target"),
        ),
        (
            service(&format!("http://127.0.0.1:{nobody}/")),
            "",
            0,
            Some("unreachable"),
        ),
        (service(&format!("{there}/moved")), "", 302, None),
        (
            service(&format!("{there}/{{{{body.to}}}}")),
            &big,
            0,
            Some("too_large"),
        ),
    ];
    for (service, to, status, failure) in table {
        let (base, state) = start(service).await;
        let body = json!({"to": to, "text": "small"}).to_string();
        assert_eq!(post(format!("{base}/svc"), body).await.status(), 200);
        let entry = logged(&state, 1).await.remove(0);
        assert_eq!(entry["status"], status, "{entry}");
        assert_eq!(entry["callback"]["failure"], json!(failure), "{entry}");
    }
    // The redirection was not followed.
    let lines: Vec<String> = inbox
        .lock()
        .unwrap()
        .iter()
        .map(|one| one.line.clone())
        .collect();
    assert_eq!(lines, ["POST /moved"]);
}

/// Whoever calls a service may give the address of its callback: it opens neither the management API nor, to others than
/// this machine, what listens on this machine.
#[tokio::test]
async fn a_request_does_not_choose_a_callback_to_what_it_could_not_reach() {
    let (base, state) = start(service(
        "svc",
        json!([{"url": "{{body.to}}", "method": "DELETE"}]),
    ))
    .await;
    let to = json!({"to": format!("{base}/api/config/reset")}).to_string();
    post(format!("{base}/svc"), to).await;
    assert_eq!(logged(&state, 1).await[0]["status"], 403);
    assert_eq!(state.store.snapshot().await.services.len(), 1);

    let (there, inbox) = receiver().await;
    let port = there.rsplit_once(':').unwrap().1;
    let proxy = ProxyClient::new();
    for host in ["127.0.0.1", "[::ffff:127.0.0.1]", "localhost"] {
        let url = url::Url::parse(&format!("http://{host}:{port}/")).unwrap();
        let send = |to_loopback| {
            let (url, headers) = (url.clone(), HeaderMap::new());
            proxy.call_back(
                reqwest::Method::POST,
                url,
                headers,
                String::new(),
                to_loopback,
            )
        };
        let refused = send(false).await.unwrap_err().0;
        assert_eq!(refused, FailureCause::RefusedTarget, "{host}");
        assert_eq!(send(true).await.unwrap(), 202, "{host}");
    }
    assert_eq!(inbox.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn a_rule_that_calls_itself_back_stops() {
    let own = crate::test_ports::reserve_port();
    let itself = service(
        "again",
        json!([{"url": format!("http://127.0.0.1:{own}/again")}, {"url": format!("http://127.0.0.1:{own}/again")}]),
    );
    let data = temp_data_dir("callbacks");
    let config = MockConfig {
        services: vec![itself],
        groups: vec![],
    };
    let state = test_state(&data, config, auth_disabled()).await;
    let app = crate::server::build_router(state.clone(), &data);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", own))
        .await
        .unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    post(format!("http://127.0.0.1:{own}/again"), "").await;
    // 2, 4 and 8 calls, then the 16 of the last ones that are not made.
    let entries = logged(&state, 30).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(logged(&state, 30).await.len(), 30);
    let stopped = entries
        .iter()
        .filter(|one| one["callback"]["failure"] == "chain");
    assert_eq!(stopped.count(), 16);
}

#[tokio::test]
async fn callbacks_go_where_the_list_allows() {
    let (there, inbox) = receiver().await;
    let calling = |url: &str| service("svc", json!([{"url": url}]));
    for (list, failure) in [("127.0.0.1", None), ("10.0.0.0/8", Some("refused_target"))] {
        let targets = AllowedTargets::parse(list).unwrap();
        let restricted = ProxyClient::restricted(targets);
        let (base, state) = start_with(calling(&there), |state| state.proxy = restricted).await;
        post(format!("{base}/svc"), "").await;
        let entry = logged(&state, 1).await.remove(0);
        assert_eq!(
            entry["callback"]["failure"],
            json!(failure),
            "{list}: {entry}"
        );
        // Saving says so at once, for an address that is written.
        let save = async |service: &Service| {
            let request = reqwest::Client::new().put(format!("{base}/api/services/svc"));
            request
                .json(service)
                .send()
                .await
                .unwrap()
                .status()
                .as_u16()
        };
        let other = format!("{there}/other/{{{{body.id}}}}");
        assert_eq!(
            save(&calling(&other)).await,
            200,
            "an origin already stored"
        );
        let elsewhere = calling("http://192.0.2.1/{{body.id}}");
        assert_eq!(save(&elsewhere).await, 400, "{list}");
        assert_eq!(save(&calling("{{body.url}}")).await, 200);
    }
    assert_eq!(inbox.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn the_callbacks_that_wait_are_bounded_together() {
    let (there, inbox) = receiver().await;
    let (base, state) = start(service(
        "svc",
        json!([{"url": there, "body": "{{body.text}}"}]),
    ))
    .await;
    let room = Arc::clone(&state.callbacks.0);
    let taken = room
        .try_acquire_many(WAITING_KIB as u32 - LEAST_KIB as u32)
        .unwrap();
    // Alone, a small one fits, and one of 65 KiB does not.
    for (size, failure) in [(65 * 1024, Some("too_many")), (1, None), (1, None)] {
        let body = json!({"text": "x".repeat(size)}).to_string();
        post(format!("{base}/svc"), body).await;
        let entry = logged(&state, 1).await.remove(0);
        assert_eq!(entry["callback"]["failure"], json!(failure), "{size}");
        assert_eq!(entry["callback"]["body_truncated"], size > max_body_size());
        state.request_log.clear(|_, _| true);
        let deadline = Instant::now() + Duration::from_secs(10);
        while room.available_permits() < LEAST_KIB {
            assert!(Instant::now() < deadline, "the room is not given back");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    drop(taken);
    assert_eq!(inbox.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_service_that_goes_takes_its_callbacks_with_it() {
    let (there, inbox) = receiver().await;
    let (base, state) = start(service("svc", json!([{"url": there, "delay_ms": 400}]))).await;
    post(format!("{base}/svc"), "").await;
    state.store.replace(MockConfig::empty()).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.callbacks.0.available_permits() < WAITING_KIB {
        assert!(Instant::now() < deadline, "the callback still waits");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(inbox.lock().unwrap().is_empty());
}

#[test]
fn an_address_is_known_when_nothing_of_the_request_can_change_its_host() {
    let origin = |url: &str| {
        let callback = json!({"url": url});
        written_origin(&serde_json::from_value(callback).unwrap())
    };
    for (url, known) in [
        ("http://api.test", Some("http://api.test")),
        ("https://api.test:8443/a?b", Some("https://api.test:8443")),
        ("http://api.test/{{body.id}}", Some("http://api.test")),
        ("http://u:p@api.test/{{body.id}}", Some("http://api.test")),
        ("http://api.test{{body.id}}", None),
        ("http://api.test:{{body.port}}/a", None),
        ("http://{{body.host}}/a", None),
        ("http:///{{body.host}}/a", None),
        ("{{body.url}}", None),
        ("{{body.url}}/http://api.test/", None),
        ("file:///a/b", None),
    ] {
        assert_eq!(origin(url).as_deref(), known, "{url}");
    }
}

#[test]
fn a_callback_that_could_never_leave_is_not_saved() {
    let refused = |change: Value, words: &str| {
        let mut one = json!({"url": "http://api.test/"});
        one.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let message = validate_service(&service("svc", json!([one])))
            .unwrap_err()
            .message;
        assert!(message.contains(words), "{message}");
    };
    for url in [
        "",
        "api.test/a",
        "localhost:80/a",
        "ftp://api.test/",
        "http://",
        "file:///{{body.a}}",
    ] {
        refused(json!({"url": url}), "address of callback 1");
    }
    refused(json!({"method": "ANY"}), "\"ANY\"");
    refused(json!({"delay_ms": MAX_CALLBACK_DELAY_MS + 1}), "600001 ms");
    for name in [
        "",
        "a b",
        "Host",
        "Content-Length",
        "Transfer-Encoding",
        "mimicway-hop",
    ] {
        refused(
            json!({"headers": [{"name": name, "value": "1"}]}),
            "cannot send the header",
        );
    }
    let many = |count: usize| service("svc", json!(vec![json!({"url": "{{body.url}}"}); count]));
    validate_service(&many(MAX_CALLBACKS)).unwrap();
    assert!(validate_service(&many(MAX_CALLBACKS + 1)).is_err());
}
