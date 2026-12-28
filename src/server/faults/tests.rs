// The failures of a response, read from the socket by the test itself (what was written before the connection closed)
// and by an HTTP client (which must see a transport error, or none), through the connection loop the server runs with.
//
// What this does not see: HTTP/2, which the server does not speak; and the packets, a closed connection being one
// whether it ends with FIN or RST.
use super::*;
use crate::models::{ChaosConfig, EventStream};
use crate::server::limits::Limits;
use crate::server::scenarios::Asked;
use crate::server::test_support::{auth_disabled, mock_service, temp_data_dir, test_state};
use crate::server::validation::validate_service;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn chaos(said: Value) -> ChaosConfig {
    serde_json::from_value(said).unwrap()
}

fn service(name: &str, body: &str, said: Value) -> Service {
    let mut service = mock_service(name, body);
    service.rules[0].response.chaos = Some(chaos(said));
    service
}

async fn start(services: Vec<Service>, limits: Limits) -> (String, crate::server::AppState) {
    let data = temp_data_dir("faults");
    let config = MockConfig {
        services,
        groups: vec![],
    };
    let state = test_state(&data, config, auth_disabled()).await;
    let app = crate::server::build_router_with(
        state.clone(),
        crate::server::ui_files::UiSource::Directory(data.clone()),
        crate::server::browser_guard::BrowserGuard::new(""),
        limits.clone(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        crate::server::limits::serve(listener, app, &limits, std::future::pending()).await;
    });
    (address, state)
}

/// All that the server writes for a call before it closes the connection, which the client leaves open.
async fn read_raw(address: &str, path: &str) -> String {
    exchange(
        address,
        &format!("GET {path} HTTP/1.1\r\nhost: localhost\r\n\r\n"),
    )
    .await
}

async fn exchange(address: &str, request: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut read = Vec::new();
    let closed = stream.read_to_end(&mut read);
    let closed = tokio::time::timeout(Duration::from_secs(20), closed).await;
    closed.expect("the connection is closed").unwrap();
    String::from_utf8(read).unwrap()
}

/// What an HTTP client gets: the status and the body, or none when the exchange fails.
async fn call(address: &str, path: &str) -> (Option<u16>, Option<String>) {
    match reqwest::get(format!("http://{address}{path}")).await {
        Ok(response) => (Some(response.status().as_u16()), response.text().await.ok()),
        Err(_) => (None, None),
    }
}

#[tokio::test]
async fn each_fault_closes_the_connection_where_it_says() {
    let whole = "0123456789".repeat(20_000);
    let failing = |fault: &str| json!({"error_rate": 1.0, "fault": fault});
    let mut stream = service("stream", "", failing("MidBody"));
    let event = |data: &str| json!({"data": data, "delay_ms": 0});
    let events = json!({"events": [event("one"), event("two"), event("three"), event("four")]});
    let events: EventStream = serde_json::from_value(events).unwrap();
    stream.rules[0].response.events = Some(events);
    let services = vec![
        service("none", &whole, failing("NoResponse")),
        service("headers", &whole, failing("AfterHeaders")),
        service("middle", &whole, failing("MidBody")),
        service("empty", "", failing("MidBody")),
        service(
            "status",
            &whole,
            json!({"error_rate": 1.0, "error_status": 503}),
        ),
        service(
            "never",
            &whole,
            json!({"error_rate": 0.0, "fault": "NoResponse"}),
        ),
        stream,
    ];
    let (address, state) = start(services, Limits::default()).await;

    assert_eq!(read_raw(&address, "/none").await, "");
    assert_eq!(call(&address, "/none").await, (None, None));

    let headers = read_raw(&address, "/headers").await;
    assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"), "{headers}");
    assert!(headers.contains("content-length: 200000\r\n"), "{headers}");
    assert!(
        headers.ends_with("\r\n\r\n"),
        "no byte of the body: {headers}"
    );
    assert_eq!(call(&address, "/headers").await, (Some(200), None));

    let middle = read_raw(&address, "/middle").await;
    let (head, body) = middle.split_once("\r\n\r\n").unwrap();
    assert!(head.contains("content-length: 200000"), "{head}");
    assert_eq!(body, &whole[..100_000]);
    assert_eq!(call(&address, "/middle").await, (Some(200), None));

    // Nothing to cut in it: its end is missing.
    assert_eq!(call(&address, "/empty").await, (Some(200), None));
    let injected = Some("chaos error injected".to_string());
    assert_eq!(call(&address, "/status").await, (Some(503), injected));
    assert_eq!(call(&address, "/never").await, (Some(200), Some(whole)));

    let events = read_raw(&address, "/stream").await;
    assert!(
        events.contains("data: one") && events.contains("data: two"),
        "{events}"
    );
    assert!(!events.contains("data: three"), "{events}");
    assert_eq!(call(&address, "/stream").await, (Some(200), None));

    let logged = serde_json::to_value(state.request_log.recent(100)).unwrap();
    for entry in logged.as_array().unwrap() {
        let expected = match entry["path"].as_str().unwrap() {
            "/none" => (json!("NoResponse"), 0),
            "/headers" => (json!("AfterHeaders"), 200),
            "/middle" | "/empty" | "/stream" => (json!("MidBody"), 200),
            "/status" => (Value::Null, 503),
            _ => (Value::Null, 200),
        };
        assert_eq!(
            (entry["fault"].clone(), entry["status"].as_u64()),
            (expected.0, Some(expected.1)),
            "{entry}"
        );
    }
}

/// Each failure, in each response where a cut could pass for the end: the client meets an error, and the log says what it
/// met. The judges are the socket and an HTTP client.
#[tokio::test]
async fn a_cut_that_would_not_be_seen_is_no_response_at_all() {
    let cases = [
        ("no-content", "GET", "1.1", json!({"status": 204})),
        ("not-modified", "GET", "1.1", json!({"status": 304})),
        ("head", "HEAD", "1.1", json!({})),
        ("said-shorter", "GET", "1.1", json!({"length": "0"})),
        ("empty-old", "GET", "1.0", json!({"body": ""})),
        ("stream-head", "HEAD", "1.1", json!({"events": true})),
        ("stream-old", "GET", "1.0", json!({"events": true})),
        // These are seen: a length, or a last chunk, is missed.
        ("seen", "GET", "1.1", json!({})),
        ("seen-old", "GET", "1.0", json!({})),
        ("seen-empty", "GET", "1.1", json!({"body": ""})),
        ("seen-longer", "GET", "1.1", json!({"length": "10"})),
        ("seen-stream", "GET", "1.1", json!({"events": true})),
    ];
    for fault in ["AfterHeaders", "MidBody"] {
        let of_case = |(name, _, _, said): &(&str, &str, &str, Value)| {
            let body = said["body"].as_str().unwrap_or("0123456789");
            let mut service = service(name, body, json!({"error_rate": 1.0, "fault": fault}));
            let response = &mut service.rules[0].response;
            response.status = said["status"].as_u64().unwrap_or(200) as u16;
            if let Some(length) = said["length"].as_str() {
                response.headers = vec![crate::models::HeaderEntry {
                    name: "Content-Length".into(),
                    value: length.into(),
                }];
            }
            if said["events"].is_boolean() {
                let events = json!({"events": [{"data": "one"}, {"data": "two"}]});
                response.events = Some(serde_json::from_value(events).unwrap());
            }
            service.rules[0].method = "GET".into();
            let mut head = service.rules[0].clone();
            head.method = "HEAD".into();
            head.name = "head".into();
            service.rules.push(head);
            service
        };
        let services = cases.iter().map(of_case).collect();
        let (address, state) = start(services, Limits::default()).await;
        for (name, method, version, _) in &cases {
            let request = format!("{method} /{name} HTTP/{version}\r\nhost: localhost\r\n\r\n");
            let read = exchange(&address, &request).await;
            let entry = serde_json::to_value(state.request_log.recent(1)).unwrap();
            let logged = (entry[0]["fault"].clone(), entry[0]["status"].clone());
            if name.starts_with("seen") {
                assert!(read.starts_with("HTTP/1."), "{fault} {name}: {read}");
                assert_eq!(logged, (json!(fault), json!(200)), "{name}");
            } else {
                assert_eq!(read, "", "{fault} {name}");
                assert_eq!(logged, (json!("NoResponse"), json!(0)), "{name}");
            }
            if *method == "GET" && *version == "1.1" {
                let got = call(&address, &format!("/{name}")).await;
                assert_eq!(got.1, None, "{fault} {name}: {got:?}");
            }
        }
    }
}

/// A client that asks for a body and reads none of it: the places it holds are free again once a write has waited as long
/// as a write may. The body is larger than what the system keeps for a socket.
#[tokio::test]
async fn a_client_that_reads_nothing_gives_its_places_back() {
    let large = "x".repeat(8 << 20);
    let services = vec![
        service("mute", &large, json!({"bytes_per_second": u32::MAX})),
        service("slow", "0123456789", json!({"bytes_per_second": 1000})),
    ];
    let stall = Duration::from_millis(400);
    let limits = Limits::new(16, 1 << 20)
        .with_streams(33)
        .with_patience(stall, stall);
    let (address, _) = start(services, limits).await;
    let mut mute = tokio::net::TcpStream::connect(&address).await.unwrap();
    let request = b"GET /mute HTTP/1.1\r\nhost: localhost\r\n\r\n";
    mute.write_all(request).await.unwrap();
    tokio::time::sleep(stall / 4).await;
    assert_eq!(call(&address, "/slow").await.0, Some(503));
    let deadline = Instant::now() + Duration::from_secs(10);
    while call(&address, "/slow").await.0 != Some(200) {
        assert!(Instant::now() < deadline, "its places are never free");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // One that reads, however late each time, gets it all.
    let mut reader = tokio::net::TcpStream::connect(&address).await.unwrap();
    reader.write_all(request).await.unwrap();
    let mut read = 0;
    let mut piece = vec![0; 1 << 20];
    let started = Instant::now();
    while read < large.len() {
        tokio::time::sleep(stall / 4).await;
        let got = reader.read(&mut piece).await.unwrap();
        assert!(got > 0, "closed after {read} bytes");
        read += got;
    }
    assert!(started.elapsed() > stall);
}

/// A client that reads slowly all the time, far less in the time a write may wait than what the system would hold for it.
#[tokio::test]
async fn a_client_that_reads_slowly_without_a_pause_is_not_taken_for_a_silent_one() {
    let large = "x".repeat(12 << 20);
    let stall = Duration::from_millis(1000);
    let limits = Limits::default().with_patience(stall, stall);
    let (address, _) = start(vec![mock_service("large", &large)], limits).await;
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(16 * 1024).unwrap();
    let mut reader = socket.connect(address.parse().unwrap()).await.unwrap();
    let request = b"GET /large HTTP/1.1\r\nhost: localhost\r\n\r\n";
    reader.write_all(request).await.unwrap();
    let started = Instant::now();
    let mut piece = vec![0; 16 * 1024];
    while started.elapsed() < 4 * stall {
        tokio::time::sleep(stall / 50).await;
        reader.read_exact(&mut piece).await.expect("not closed");
    }
}

#[tokio::test]
async fn a_slow_body_larger_than_all_the_places_takes_them_all() {
    let large = "x".repeat(1 << 20);
    let limits = Limits::new(16, 1 << 20).with_streams(2);
    let slow = service("slow", &large, json!({"bytes_per_second": u32::MAX}));
    let (address, _) = start(vec![slow], limits).await;
    assert_eq!(call(&address, "/slow").await, (Some(200), Some(large)));
}

#[tokio::test]
async fn a_server_that_stops_does_not_wait_for_a_slow_response_to_end() {
    let slow = service("slow", "0123456789", json!({"bytes_per_second": 1}));
    let data = temp_data_dir("faults-stop");
    let config = MockConfig {
        services: vec![slow],
        groups: vec![],
    };
    let state = test_state(&data, config, auth_disabled()).await;
    let app = crate::server::build_router(state, &data);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let grace = Duration::from_millis(300);
    let limits = Limits::default().with_patience(grace, grace);
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let serving = tokio::spawn(async move {
        crate::server::limits::serve(listener, app, &limits, async {
            let _ = stopped.await;
        })
        .await;
    });
    let answered = reqwest::get(format!("http://{address}/slow"));
    assert_eq!(answered.await.unwrap().status(), 200);
    stop.send(()).unwrap();
    let stopped = tokio::time::timeout(Duration::from_secs(5), serving).await;
    stopped.expect("the server stops").unwrap();
}

#[tokio::test]
async fn a_slow_body_takes_its_time_and_comes_whole() {
    let text = "é123456789".repeat(300);
    let services = vec![
        // 3,300 bytes at 6,600 a second.
        service("slow", &text, json!({"bytes_per_second": 6600})),
        service(
            "cut",
            &text,
            json!({"bytes_per_second": 6600, "error_rate": 1.0, "fault": "MidBody"}),
        ),
        service("bare", "", json!({"bytes_per_second": 1})),
        service("bytewise", "abc", json!({"bytes_per_second": 5})),
    ];
    let (address, _) = start(services, Limits::default()).await;
    for (path, expected, least) in [
        ("/slow", Some(text.as_str()), 480),
        ("/cut", None, 240),
        ("/bare", Some(""), 0),
        ("/bytewise", Some("abc"), 580),
    ] {
        let started = std::time::Instant::now();
        let (status, body) = call(&address, path).await;
        assert_eq!((status, body.as_deref()), (Some(200), expected), "{path}");
        let took = started.elapsed().as_millis();
        assert!(took >= least, "{path}: {took} ms");
    }
}

#[tokio::test]
async fn slow_bodies_take_the_places_of_the_streams() {
    let whole = |length: usize| Content::Text(vec![0; length].into()).places();
    assert_eq!([0, 262_143, 262_144, 10 << 20].map(whole), [1, 1, 2, 41]);
    let services = vec![
        service(
            "cut",
            "0123456789",
            json!({"bytes_per_second": 1, "error_rate": 1.0, "fault": "MidBody"}),
        ),
        service("slow", "0123456789", json!({"bytes_per_second": 1})),
        service("quick", "ok", json!({"error_rate": 0.0})),
    ];
    let (address, state) = start(services, Limits::new(16, 1 << 20).with_streams(1)).await;
    let first = reqwest::get(format!("http://{address}/slow"))
        .await
        .unwrap();
    // A refusal is whole: the log gives it no failure.
    assert_eq!(call(&address, "/cut").await.0, Some(503));
    assert_eq!(state.request_log.recent(1)[0].fault, None);
    assert_eq!(call(&address, "/slow").await.0, Some(503));
    assert_eq!(call(&address, "/quick").await.0, Some(200));
    drop(first);
    // The place is free once the server sees that the client left.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let again = reqwest::get(format!("http://{address}/slow"))
            .await
            .unwrap();
        if again.status() == 200 {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the place of a client gone is never free"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[test]
fn the_longest_slow_body_takes_ten_minutes() {
    for length in [1, 599, 600, 601, 1 << 20, 12_345_678] {
        for asked in [1, 3, 1_000, u32::MAX] {
            let rate = rate_of(asked, length);
            assert!(rate >= asked as usize && length.div_ceil(rate) <= MAX_SLOW_SECONDS);
            assert!(rate == asked as usize || length.div_ceil(rate - 1) > MAX_SLOW_SECONDS);
        }
    }
}

/// A limit against a list of the calls it took, over drawn times.
#[test]
fn a_limit_takes_its_calls_then_refuses_until_its_time_is_over() {
    crate::test_seed::draw_from(0x6c69_6d69_7431);
    for _ in 0..200 {
        let limit = CallLimit {
            calls: fastrand::u32(1..5),
            seconds: fastrand::u32(1..20),
        };
        let service = service("shop", "", json!({}));
        let (headers, query) = Default::default();
        let asked = Asked {
            headers: &headers,
            query: &query,
        };
        let answering = Answering::new(&service.rules[0], "shop", asked, None);
        let limits = CallLimits::default();
        let started = Instant::now();
        let mut now = 0;
        let mut window: Option<(u64, u32)> = None;
        for _ in 0..40 {
            now += fastrand::u64(0..6);
            let (since, taken) = match window {
                Some((since, taken)) if now < since + u64::from(limit.seconds) => (since, taken),
                _ => (now, 0),
            };
            let expected = (taken == limit.calls).then(|| since + u64::from(limit.seconds) - now);
            window = Some((since, taken + u32::from(expected.is_none())));
            let at = started + Duration::from_secs(now);
            assert_eq!(limits.refuses(&service, &answering, limit, at), expected);
        }
    }
}

#[tokio::test]
async fn a_rule_past_its_limit_answers_429_and_starts_again_when_it_changes() {
    let limited = |calls: u32| {
        service(
            "few",
            "ok",
            json!({"limit": {"calls": calls, "seconds": 3600}}),
        )
    };
    let mut other = limited(1);
    other.name = "other".into();
    let (address, state) = start(vec![limited(2), other], Limits::default()).await;
    let statuses = async |path: &str| {
        let mut all = vec![];
        for _ in 0..3 {
            all.push(call(&address, path).await.0.unwrap());
        }
        all
    };
    assert_eq!(statuses("/few").await, [200, 200, 429]);
    assert_eq!(statuses("/other").await, [200, 429, 429]);
    let refused = reqwest::get(format!("http://{address}/few")).await.unwrap();
    let wait: u64 = refused.headers()["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((3590..=3600).contains(&wait), "{wait}");

    // The other service changes: this one goes on counting. Its rule is renamed: it starts again.
    let change = async |edit: fn(&mut MockConfig)| {
        let edited = state.store.try_update(|config| {
            edit(config);
            Ok::<_, std::convert::Infallible>(())
        });
        edited.await.unwrap().unwrap();
    };
    change(|config| config.services[1].rules[0].name = "renamed".into()).await;
    assert_eq!(statuses("/few").await, [429, 429, 429]);
    assert_eq!(statuses("/other").await, [200, 429, 429]);
    assert_eq!(state.call_limits.lock().len(), 2);
    change(|config| drop(config.services.pop())).await;
    assert_eq!(state.call_limits.lock().len(), 1);
}

/// Only the answers of a rule count for the state of its service: a call past the limit, or one that asks for a time that
/// cannot be read, moves nothing.
#[tokio::test]
async fn a_call_that_is_refused_is_no_answer_of_a_state() {
    let mut build = service(
        "build",
        "running",
        json!({"limit": {"calls": 1, "seconds": 1}}),
    );
    build.rules[0].state =
        serde_json::from_value(json!({"only_in": "start", "go_to": "done", "after": 2})).unwrap();
    let mut done = service("build", "done", json!({}));
    done.rules[0].name = "done".into();
    build.rules.push(done.rules.remove(0));
    let (address, _) = start(vec![build], Limits::default()).await;
    let ask = async |time: &[u8]| {
        let value = reqwest::header::HeaderValue::from_bytes(time).unwrap();
        let request = reqwest::Client::new().get(format!("http://{address}/build"));
        let response = request.header("X-Mimicway-Time", value).send().await;
        let response = response.unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    };
    for unreadable in ["tomorrow", "31 décembre"] {
        assert_eq!(ask(unreadable.as_bytes()).await.0, 400);
    }
    assert_eq!(ask(b"31 d\xe9cembre").await.0, 400);
    assert_eq!(ask(b"+0s").await, (200, "running".into()));
    assert_eq!(ask(b"+0s").await.0, 429);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(ask(b"+0s").await, (200, "running".into()));
    assert_eq!(ask(b"+0s").await, (200, "done".into()));
}

#[test]
fn a_rule_keeps_its_faults_and_refuses_what_cannot_be() {
    let said = json!({
        "delay_ms": null, "delay_min_ms": null, "delay_max_ms": null, "error_rate": 1.0, "error_status": 500,
        "fault": "MidBody", "bytes_per_second": 10, "limit": {"calls": 1, "seconds": 86400}
    });
    let kept = service("shop", "", said.clone());
    assert!(validate_service(&kept).is_ok());
    assert_eq!(
        serde_json::to_value(&kept.rules[0].response.chaos).unwrap(),
        said
    );
    let former = serde_json::to_value(chaos(json!({"error_rate": 1.0}))).unwrap();
    assert_eq!(former.as_object().unwrap().len(), 5, "{former}");
    for wrong in [
        json!({"bytes_per_second": 0}),
        json!({"limit": {"calls": 0, "seconds": 1}}),
        json!({"limit": {"calls": 1, "seconds": 0}}),
        json!({"limit": {"calls": 1, "seconds": 86401}}),
    ] {
        assert_eq!(
            validate_service(&service("shop", "", wrong))
                .unwrap_err()
                .field,
            "rules"
        );
    }
}
