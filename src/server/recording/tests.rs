// The recording judged by the backend it was taken from: a real backend is called through the real router while its
// service is recorded, then it stops, the recording is saved with mock mode on, and the same requests, sent again in
// another order, must get the same status, headers and body from Mimicway alone. The requests are drawn (`Call`), and
// the backend answers from what it receives, whole or in chunks of unknown length.
//
// What this does not see: HTTP/2, TLS, a backend whose answers change with time (the last one is kept, tested by
// hand below), and a value a rule cannot read (`rules::tests`).
use super::*;
use crate::models::MockConfig;
use crate::server::AppState;
use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use futures_util::StreamExt;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use serde_json::{Value, json};

pub(super) struct App {
    pub root: String,
    pub state: AppState,
    pub client: reqwest::Client,
    pub data_dir: std::path::PathBuf,
}

impl App {
    /// Mimicway with one service in proxy mode, `s`, in front of `target`, recorded from now on.
    async fn recording(target: &str) -> Self {
        let app = Self::proxying(target).await;
        let started = app.api("POST", "", None).await;
        assert_eq!(started.0, 204, "{}", started.1);
        app
    }

    pub async fn proxying(target: &str) -> Self {
        let service = json!({
            "name": "s", "listen_path": "", "real_target_url": target, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
        });
        let config = MockConfig {
            services: vec![serde_json::from_value(service).unwrap()],
            groups: vec![],
        };
        let data_dir = temp_data_dir("recording");
        let state = test_state(&data_dir, config, auth_disabled()).await;
        let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        Self {
            root,
            state,
            client,
            data_dir,
        }
    }

    /// Calls `/recording{rest}` of the service: the status and the body, `null` when it is not JSON.
    async fn api(&self, method: &str, rest: &str, body: Option<Value>) -> (u16, Value) {
        let url = format!("{}/api/services/s/recording{rest}", self.root);
        let mut request = self.client.request(method.parse().unwrap(), url);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        let text = response.text().await.unwrap();
        // The store's own words: a disk that refuses a write is no fault of the recording.
        assert_ne!(status, 500, "{method} {rest}: {text}");
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub async fn get(&self, path: &str) -> (u16, String) {
        let url = format!("{}/s{path}", self.root);
        let response = self.client.get(url).send().await.unwrap();
        let status = response.status().as_u16();
        (status, response.text().await.unwrap_or_default())
    }

    /// What the recording left out, by reason.
    async fn left_out(&self) -> Value {
        self.api("GET", "", None).await.1["left_out"].clone()
    }
}

/// A local backend, stopped with the returned handle.
pub(super) async fn backend(app: axum::Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{address}"), task)
}

pub(super) fn answering<F>(answer: F) -> axum::Router
where
    F: Fn(&axum::http::request::Parts, &str) -> Response + Clone + Send + Sync + 'static,
{
    axum::Router::new().fallback(move |req: Request<Body>| {
        let answer = answer.clone();
        async move {
            let (parts, body) = req.into_parts();
            let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
            answer(&parts, &String::from_utf8_lossy(&body))
        }
    })
}

/// A body sent in pieces, without a length.
fn in_chunks(text: String) -> Body {
    let pieces: Vec<Result<Bytes, std::io::Error>> = text
        .into_bytes()
        .chunks(3)
        .map(|c| Ok(Bytes::copy_from_slice(c)))
        .collect();
    Body::from_stream(futures_util::stream::iter(pieces))
}

#[derive(Debug, Clone)]
struct Call {
    method: &'static str,
    target: String,
    body: Option<(&'static str, String)>,
}

fn any_call() -> impl Strategy<Value = Call> {
    let value = prop::sample::select(vec!["1", "2", "a%20b", "", "%C3%A9", "%7B%7Bx%7D%7D"]);
    let name = prop::sample::select(vec!["p", "q", "ts"]);
    let query = prop::collection::vec((name, value), 0..3).prop_map(|pairs| {
        pairs
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("&")
    });
    let path = prop::sample::select(vec!["", "/", "/a", "/a/%7Bid%7D", "/a/b", "/a/*"]);
    let id = 0..3u8;
    let body = prop_oneof![
        Just(None),
        id.clone().prop_map(|i| Some(("application/json", format!("{{\"id\": {i}, \"none\": null}}")))),
        id.clone().prop_map(|i| Some((
            "text/xml; charset=utf-8",
            format!("<e:Envelope xmlns:e=\"u\"><e:Body><Get{}><id>{i}</id></Get{}></e:Body></e:Envelope>", i % 2, i % 2)
        ))),
        id.clone().prop_map(|i| Some(("application/x-www-form-urlencoded", format!("id={i}&x=")))),
        id.prop_map(|i| Some(("text/plain", format!("line {i}\n{{{{seq}}}}")))),
    ];
    (
        prop::sample::select(vec!["GET", "POST", "PUT", "DELETE", "HEAD"]),
        path,
        query,
        body,
    )
        .prop_map(|(method, path, query, body)| Call {
            method,
            target: if query.is_empty() {
                path.into()
            } else {
                format!("{path}?{query}")
            },
            body: body.filter(|_| matches!(method, "POST" | "PUT")),
        })
}

static CALLS: AtomicUsize = AtomicUsize::new(0);

/// The backend of the property: what it answers depends on everything the request says, on its path and `q` alone, or
/// on nothing (`rule`); a quarter of its answers are errors, half have no length, and with `rule` 3 it says by a header
/// alone what differs. Each answer has an identifier of its own.
fn echoing(rule: u8) -> axum::Router {
    answering(move |parts, body| {
        let query = parts.uri.query().unwrap_or("");
        let q = url::form_urlencoded::parse(query.as_bytes())
            .filter(|(k, _)| k == "q")
            .last()
            .map(|(_, v)| v.into_owned());
        // As a rule reads it: the last value of a name, and the names in no order.
        let read: BTreeMap<String, String> = url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect();
        let segments = crate::engine::matcher::path_segments(parts.uri.path());
        let said = match rule {
            0 => format!("{} {segments:?} {read:?} {body}", parts.method),
            1 | 3 => format!("{segments:?} {q:?}"),
            _ => format!("{} {segments:?}", parts.method),
        };
        let sum: usize = said.bytes().map(usize::from).sum();
        let status = match rule {
            3 => 302,
            _ => [200, 201, 404, 503][sum % 4],
        };
        let text = match rule {
            3 => String::new(),
            _ => format!("{{{{path.0}}}} {said} é"),
        };
        let builder = Response::builder()
            .status(status)
            .header("content-type", "text/plain; charset=utf-8")
            .header("x-sum", sum)
            .header("x-request-id", CALLS.fetch_add(1, Ordering::Relaxed))
            .header("x-many", "1")
            .header("x-many", "{{seq}}")
            .header("set-cookie", "session=s3cr3t");
        let body = if sum.is_multiple_of(2) {
            Body::from(text)
        } else {
            in_chunks(text)
        };
        builder.body(body).unwrap()
    })
}

type Answer = (u16, Vec<(String, String)>, String);

/// An answer without what recording leaves out on purpose (credentials, the date) nor what says how it was carried, and
/// without what Mimicway adds to every answer.
async fn send(app: &App, call: &Call) -> Answer {
    let url = format!("{}/s{}", app.root, call.target);
    let mut request = app.client.request(call.method.parse().unwrap(), url);
    if let Some((content_type, body)) = &call.body {
        request = request
            .header("content-type", *content_type)
            .body(body.clone());
    }
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    let mut headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .filter(|(name, _)| {
            ![
                "set-cookie",
                "date",
                "content-length",
                "transfer-encoding",
                "x-request-id",
            ]
            .contains(&name.as_str())
        })
        .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_string()))
        .collect();
    headers.sort();
    (status, headers, response.text().await.unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recorded_session_is_answered_again_without_its_backend() {
    let mut runner =
        proptest::test_runner::TestRunner::new(crate::test_seed::config(1, 0x7265_636f_7264_0002));
    let mut fewer_rules = 0;
    for round in 0..45u8 {
        let calls = prop::collection::vec(any_call(), 1..25)
            .new_tree(&mut runner)
            .unwrap()
            .current();
        // Two rounds in three, every call to one address: there, a field may be found to change nothing.
        let calls: Vec<Call> = calls
            .into_iter()
            .map(|call| match call.target.split_once('?') {
                Some((_, query)) if round % 3 != 0 => Call {
                    method: "GET",
                    target: format!("/a?{query}"),
                    body: None,
                },
                _ => call,
            })
            .collect();
        let (target, running) = backend(echoing(round % 4)).await;
        let app = App::recording(&target).await;
        let mut recorded = Vec::new();
        for call in &calls {
            recorded.push(send(&app, call).await);
        }
        let (_, view) = app.api("GET", "", None).await;
        assert_eq!(
            (&view["calls"], &view["left_out"]),
            (&json!(calls.len()), &json!({})),
            "{calls:#?}"
        );
        running.abort();
        let _ = running.await;
        let (status, saved) = app.api("POST", "/save", Some(json!({"mock": true}))).await;
        assert_eq!((status, &saved["mocked"]), (200, &json!(true)), "{saved}");
        if view["rule_count"].as_u64() < view["requests"].as_u64() {
            fewer_rules += 1;
        }
        for (call, before) in calls.iter().zip(&recorded).rev() {
            let after = send(&app, call).await;
            assert_eq!(&after, before, "{call:?} among {calls:#?}\n{view:#}");
        }
        assert_eq!(app.state.observation.recording.held(), 0);
        let config = serde_json::to_string(&*app.state.store.snapshot().await).unwrap();
        assert!(!config.contains("s3cr3t"));
    }
    assert!(fewer_rules >= 5, "{fewer_rules}");
}

#[tokio::test]
async fn the_backend_is_asked_for_a_whole_answer_in_clear_and_the_caller_gets_it_unchanged() {
    let (target, _running) = backend(answering(|parts, _| {
        let sent = [
            "accept-encoding",
            "if-none-match",
            "if-modified-since",
            "accept",
            "authorization",
        ]
        .map(|name| format!("{name}={:?}", text(&parts.headers, name)));
        ([("etag", "\"1\"")], sent.join(" ")).into_response()
    }))
    .await;
    let app = App::recording(&target).await;
    let response = app
        .client
        .get(format!("{}/s/x", app.root))
        .header("accept-encoding", "gzip, br")
        .header("if-none-match", "\"1\"")
        .header("if-modified-since", "Sun, 01 Nov 2026 00:00:00 GMT")
        .header("accept", "text/plain")
        .header("authorization", "Bearer t")
        .send()
        .await
        .unwrap();
    assert_eq!(response.headers()["etag"], "\"1\"");
    assert_eq!(
        response.text().await.unwrap(),
        "accept-encoding=Some(\"identity\") if-none-match=None if-modified-since=None accept=Some(\"text/plain\") \
         authorization=Some(\"Bearer t\")"
    );
}

#[tokio::test]
async fn what_is_not_recorded_is_relayed_and_said() {
    let (target, running) = backend(answering(|parts, _| {
        let big = "x".repeat(MAX_RECORDING_BYTES + 1);
        match parts.uri.path() {
            "/image" => vec![0x89, b'P', 0xff].into_response(),
            "/gzip" => ([("content-encoding", "gzip")], "packed").into_response(),
            "/part" => (StatusCode::PARTIAL_CONTENT, "par").into_response(),
            "/same" => StatusCode::NOT_MODIFIED.into_response(),
            "/big" => big.into_response(),
            "/big-chunks" => {
                let pieces =
                    futures_util::stream::iter([big, "end".into()].map(Ok::<_, std::io::Error>));
                Body::from_stream(pieces).into_response()
            }
            "/cut" => {
                // Cut once the head and the first bytes are gone: before, the caller would get no answer at all.
                let half = futures_util::stream::iter([Ok(Bytes::from("half"))]);
                let cut = futures_util::stream::once(async {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    Err(std::io::Error::other("cut"))
                });
                Body::from_stream(half.chain(cut)).into_response()
            }
            _ => "ok".into_response(),
        }
    }))
    .await;
    let app = App::recording(&target).await;
    let size = |(status, body): (u16, String)| (status, body.len());
    for path in ["/image", "/gzip", "/part", "/same", "/cut", "/ok"] {
        app.get(path).await;
    }
    assert_eq!(size(app.get("/big").await), (200, MAX_RECORDING_BYTES + 1));
    assert_eq!(
        size(app.get("/big-chunks").await),
        (200, MAX_RECORDING_BYTES + 4)
    );
    let odd = app
        .client
        .request("PROPFIND".parse().unwrap(), format!("{}/s/x", app.root));
    odd.send().await.unwrap();
    running.abort();
    let _ = running.await;
    assert_eq!(app.get("/gone").await.0, 502);
    assert_eq!(
        app.left_out().await,
        json!({"not_text": 1, "encoded": 1, "partial": 2, "too_large": 2, "interrupted": 1, "method": 1, "no_answer": 1})
    );
    let (_, view) = app.api("GET", "", None).await;
    assert_eq!(
        (&view["calls"], &view["rules"][0]["sub_path"]),
        (&json!(1), &json!("/ok"))
    );
}

#[tokio::test]
async fn a_caller_that_leaves_before_the_end_records_nothing() {
    let (send_rest, rest) = tokio::sync::oneshot::channel::<()>();
    let rest = Arc::new(Mutex::new(Some(rest)));
    let (target, _running) = backend(answering(move |_, _| {
        let rest = rest.lock().unwrap().take();
        let head = futures_util::stream::iter([Ok::<_, std::io::Error>(Bytes::from("half"))]);
        let tail = futures_util::stream::once(async move {
            if let Some(rest) = rest {
                let _ = rest.await;
            }
            Ok(Bytes::from("rest"))
        });
        Body::from_stream(head.chain(tail)).into_response()
    }))
    .await;
    let app = App::recording(&target).await;
    let response = app
        .client
        .get(format!("{}/s/x", app.root))
        .send()
        .await
        .unwrap();
    let mut body = response.bytes_stream();
    assert_eq!(body.next().await.unwrap().unwrap(), "half");
    drop(body);
    for _ in 0..200 {
        if app.left_out().await == json!({"interrupted": 1}) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(app.left_out().await, json!({"interrupted": 1}));
    assert_eq!(app.state.observation.recording.held(), 0);
    drop(send_rest);
}

#[tokio::test]
async fn a_request_sent_again_keeps_the_last_answer_and_is_said_to_have_changed() {
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    let (target, _running) = backend(answering(move |_, _| {
        // 1, 1, 2, 2, 3...
        (counted.fetch_add(1, Ordering::SeqCst) / 2 + 1)
            .to_string()
            .into_response()
    }))
    .await;
    let app = App::recording(&target).await;
    for _ in 0..5 {
        app.get("/x").await;
    }
    let (_, view) = app.api("GET", "", None).await;
    let of = |name: &str| view[name].as_u64().unwrap();
    assert_eq!(
        (of("calls"), of("requests"), of("changed"), of("rule_count")),
        (5, 1, 2, 1)
    );
    assert_eq!(view["rules"][0]["calls"], 5);
    app.api("POST", "/save", Some(json!({"mock": true}))).await;
    assert_eq!(app.get("/x").await, (200, "3".into()));
}

/// Records what `answer` says to each of `calls` (method, path, headers, body), stops the backend, saves the rules and
/// returns what the same calls get then, with the application.
async fn replayed(
    answer: impl Fn(&axum::http::request::Parts, &str) -> Response + Clone + Send + Sync + 'static,
    calls: &[Sent<'_>],
) -> (App, Vec<Heard>, Vec<Heard>) {
    let (target, running) = backend(answering(answer)).await;
    let app = App::recording(&target).await;
    let mut before = Vec::new();
    for call in calls {
        before.push(app.hear(call).await);
    }
    running.abort();
    let _ = running.await;
    let saved = app.api("POST", "/save", Some(json!({"mock": true}))).await;
    assert_eq!(saved.0, 200, "{}", saved.1);
    let mut after = Vec::new();
    for call in calls {
        after.push(app.hear(call).await);
    }
    (app, before, after)
}

type Pairs<'a> = &'a [(&'a str, &'a str)];
/// A method, a path, headers and a body.
type Sent<'a> = (&'a str, &'a str, Pairs<'a>, &'a str);
/// A status, a `Location` and a body.
type Heard = (u16, Option<String>, String);

impl App {
    async fn hear(&self, (method, path, headers, body): &Sent<'_>) -> Heard {
        let url = format!("{}/s{path}", self.root);
        let mut request = self.client.request(method.parse().unwrap(), url);
        for (name, value) in *headers {
            request = request.header(*name, *value);
        }
        let response = request.body(body.to_string()).send().await.unwrap();
        let location = response.headers().get("location");
        let location = location.map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned());
        (
            response.status().as_u16(),
            location,
            response.text().await.unwrap(),
        )
    }

    async fn saved(&self) -> String {
        serde_json::to_string(&*self.state.store.snapshot().await).unwrap()
    }
}

const FORM: Pairs = &[("content-type", "application/x-www-form-urlencoded")];
const JSON: Pairs = &[("content-type", "application/json")];

#[tokio::test]
async fn a_condition_on_what_the_backend_holds_is_relayed_as_it_is() {
    let guard = |parts: &axum::http::request::Parts, _: &str| {
        let guard = text(&parts.headers, "if-none-match");
        format!("{} {guard:?}", parts.method).into_response()
    };
    let (target, _running) = backend(answering(guard)).await;
    let app = App::recording(&target).await;
    let only_if_absent: Pairs = &[("if-none-match", "*")];
    for (method, heard) in [("PUT", "PUT Some(\"*\")"), ("GET", "GET None")] {
        let answer = app.hear(&(method, "/doc", only_if_absent, "")).await;
        assert_eq!(answer.2, heard);
    }
}

#[tokio::test]
async fn no_secret_a_request_sends_is_saved_nor_shown() {
    let secret = "Zx81-hidden-Q";
    let long = "a1B2c3D4e5F6a7B8c9D0";
    let forms = [
        "password=SHORT&password_confirmation=SHORT",
        "passwordConfirm=SHORT",
        "password1=SHORT",
        "motDePasse=SHORT&mdp=SHORT",
        "pin=SHORT",
        "secretKey=SHORT&user_token=SHORT&authenticity_token=SHORT",
        "next_access_token=SHORT&async_token=SHORT&credentials[value]=SHORT",
        "code=LONG&key=LONG&auth=SHORT",
    ];
    let bodies = [
        "{\"credentials\":[{\"type\":\"password\",\"value\":\"SHORT\"}]}",
        "{\"password\":{\"value\":\"SHORT\"}}",
        "<Login><Password><Text>SHORT</Text></Password></Login>",
        "<Password><Value>SHORT</Value></Password>",
        "<Envelope><Body><Token><Value>SHORT</Value></Token></Body></Envelope>",
        // Not read as a field, its value being too long, and its name written with the number of a letter.
        "{\"pa\\u0073sword\":\"SHORT FILL\"}",
        "{\"pa\\u0073sword\":\"SHORT FILL!\"}",
    ];
    let fill = |text: &str| {
        text.replace("SHORT", secret)
            .replace("LONG", long)
            .replace("FILL", &"q".repeat(400))
    };
    let mut sent: Vec<(&str, String, Pairs, String)> = Vec::new();
    for form in forms {
        sent.push(("GET", format!("/q?{}", fill(form)), &[], String::new()));
        sent.push(("POST", "/form".into(), FORM, fill(form)));
    }
    for body in bodies {
        sent.push(("POST", "/body".into(), JSON, fill(body)));
    }
    let calls: Vec<_> = sent
        .iter()
        .map(|(method, path, headers, body)| (*method, path.as_str(), *headers, body.as_str()))
        .collect();
    let echo = |_: &axum::http::request::Parts, body: &str| body.len().to_string().into_response();
    let (target, _running) = backend(answering(echo)).await;
    let app = App::recording(&target).await;
    for call in &calls {
        app.hear(call).await;
    }
    let (_, view) = app.api("GET", "", None).await;
    assert_eq!(app.api("POST", "/save", Some(json!({}))).await.0, 200);
    for said in [view.to_string(), app.saved().await] {
        assert!(!said.contains(secret) && !said.contains(long), "{said}");
    }
}

#[tokio::test]
async fn a_recorded_wsdl_is_answered_without_the_backend_beside_any_rule() {
    let (target, running) = backend(answering(|parts, _| {
        parts
            .uri
            .query()
            .unwrap_or("none")
            .to_string()
            .into_response()
    }))
    .await;
    let app = App::recording(&target).await;
    let own = |name: &str, relays: bool| {
        let mut rule = crate::server::test_support::mock_service("s", "mine")
            .rules
            .remove(0);
        rule.name = name.into();
        rule.sub_path = Some(if relays { "/*" } else { "/own" }.into());
        rule.action = if relays {
            crate::models::RuleAction::Proxy
        } else {
            rule.action
        };
        rule
    };
    let set = |cfg: &mut MockConfig| {
        // Its third rule would take every request: the recorded ones go before the relay, after the first one.
        cfg.services[0].rules = vec![own("first", false), own("relay", true), own("last", false)];
        Ok::<(), ()>(())
    };
    app.state.store.try_update(set).await.unwrap().unwrap();
    let asked = [
        "/ws?wsdl",
        "/ws?WSDL",
        "/ws?wsdl&v=1",
        "/own?wsdl",
        "/ws?q=1",
        "/own",
    ];
    for path in asked {
        app.get(path).await;
    }
    running.abort();
    let _ = running.await;
    let saved = app
        .api("POST", "/save", Some(json!({"mock": true})))
        .await
        .1;
    assert_eq!(
        (&saved["rules_added"], &saved["rules_covered"]),
        (&json!(5), &json!(1))
    );
    let mut answers = Vec::new();
    for path in asked {
        answers.push(app.get(path).await.1);
    }
    assert_eq!(answers, ["wsdl", "WSDL", "wsdl&v=1", "wsdl", "q=1", "mine"]);
}

#[tokio::test]
async fn what_was_recorded_without_a_word_can_be_saved() {
    let headers = |_: &axum::http::request::Parts, _: &str| {
        let mut answer = Response::builder();
        for i in 0..12 {
            answer = answer.header(format!("x-h{i}"), "v");
        }
        answer
            .body(Body::from("{\n  \"a\": 1\n}\n".repeat(20)))
            .unwrap()
    };
    let (target, _running) = backend(answering(headers)).await;
    let app = App::recording(&target).await;
    let parameters: String = (0..13).map(|i| format!("&p{i}=v")).collect();
    for i in 0..600 {
        app.get(&format!("/items/{i}?x{parameters}")).await;
    }
    // Bodies of short lines, each indented in the file.
    for i in 0..8 {
        let lines = format!("{}{i}", "a\n".repeat(60_000));
        app.hear(&("POST", "/lines", &[("content-type", "text/plain")], &lines))
            .await;
    }
    let (_, view) = app.api("GET", "", None).await;
    assert!(
        view["left_out"]["full"].as_u64() > Some(0),
        "{}",
        view["left_out"]
    );
    let saved = app.api("POST", "/save", Some(json!({}))).await;
    assert_eq!(
        (saved.0, &saved.1["rules_added"]),
        (200, &view["rule_count"]),
        "{}",
        saved.1
    );
}

#[tokio::test]
async fn requests_a_rule_reads_alike_are_not_mixed_up() {
    // A redirect that only adds the final `/`: given to both addresses, it would send the caller round for ever.
    let (app, _, after) = replayed(
        |parts, _| match (parts.uri.path(), text(&parts.headers, "accept").as_deref()) {
            ("/a", _) => (StatusCode::MOVED_PERMANENTLY, [("location", "/a/")]).into_response(),
            // Elsewhere, under a name that ends alike: an answer as any other.
            ("/c", _) => (StatusCode::FOUND, [("location", "/other/c/")]).into_response(),
            ("/b", _) => {
                (StatusCode::FOUND, [("location", "/login/?été".as_bytes())]).into_response()
            }
            (_, accept) => format!("{} {accept:?}", parts.uri.path()).into_response(),
        },
        &[
            ("GET", "/a/", &[], ""),
            ("GET", "/a", &[], ""),
            ("GET", "/b", &[], ""),
            ("GET", "/x%20", &[], ""),
            ("GET", "/x", &[], ""),
            // The last line of a header sent twice is the one a rule reads.
            (
                "GET",
                "/n",
                &[("accept", "text/html"), ("accept", "text/plain")],
                "",
            ),
            ("GET", "/n", &[("accept", "application/json")], ""),
            ("GET", "/c", &[], ""),
        ],
    )
    .await;
    let page = |text: &str| (200, None, text.to_string());
    assert_eq!(after[0], page("/a/ Some(\"*/*\")"));
    assert_eq!(after[1], page("/a/ Some(\"*/*\")"));
    assert_eq!(after[2], (302, Some("/login/?été".into()), String::new()));
    assert_eq!(after[3], page("/x%20 Some(\"*/*\")"));
    assert_eq!(after[4], page("/x Some(\"*/*\")"));
    assert_eq!(after[6], page("/n Some(\"application/json\")"));
    assert_eq!(after[7], (302, Some("/other/c/".into()), String::new()));
    assert_eq!(app.api("GET", "", None).await.1["recording"], false);
}

#[test]
fn a_redirect_moves_the_slash_only_when_it_leads_to_the_same_address() {
    for (target, sub_path, own_path, location, moves) in [
        ("http://h", "/a", "/s/a", "/a/", true),
        ("http://h/svc", "/a", "/s/a", "/svc/a/", true),
        ("http://h/svc/", "/a/", "/s/a/", "http://h/svc/a?x=1", true),
        ("http://h/svc", "", "/s", "/svc/", true),
        // Followed by the caller from the address it asked: a relative one, or one the backend took from `Host`.
        ("http://h/svc", "/a", "/s/a", "a/", true),
        ("http://h/svc", "/a/", "/s/a/", "../a", true),
        ("http://h/svc", "/a", "/s/a", "/s/a/", true),
        (
            "http://h/svc",
            "/a",
            "/s/a",
            "http://mimicway:7342/s/a/",
            true,
        ),
        (
            "http://h/svc",
            "/a",
            "/s/a",
            "http://mimicway:7342/svc/a/",
            false,
        ),
        ("http://h/svc", "/a", "/s/a", "/a/", false),
        ("http://h", "/a", "/s/a", "/b/a/", false),
        ("http://h", "/a", "/s/a", "http://other/a/", false),
        ("http://h", "/a", "/s/a", "/a", false),
        ("http://h:8080", "/a", "/s/a", "http://h:9090/a/", false),
        ("http://h:8080", "/a", "/s/a", "https://h/a/", true),
        ("http://h", "", "/s/", "/login/", false),
        ("", "/a", "/s/a", "/a/", false),
    ] {
        let asked = AskedAddress {
            target,
            sub_path,
            own: Some("mimicway:7342"),
            own_path,
        };
        let found = only_moves_the_slash(&asked, location);
        assert_eq!(found, moves, "{target} {sub_path} {own_path} {location}");
    }
}

#[test]
fn an_answer_is_another_one_by_what_it_says_never_by_the_mark_of_its_call() {
    let state = RecordingState::default();
    let answered = |body: &str, headers: Vec<(&str, String)>| {
        let mut entry = sized(&state, "/a", 1);
        entry.answer = body.into();
        entry.headers = headers.into_iter().map(|(n, v)| (n.into(), v)).collect();
        entry
    };
    let same = |body: &str, name: &'static str| {
        let [one, two] = ["1", "2"].map(|v| answered(body, vec![(name, v.to_string())]));
        one.answered() == two.answered()
    };
    // Whatever a server, a cache or a proxy adds to each call.
    for name in [
        "date",
        "age",
        "cf-ray",
        "x-amz-cf-id",
        "x-amzn-requestid",
        "x-amzn-trace-id",
        "x-azure-ref",
        "x-served-by",
        "x-cache",
        "x-cache-hits",
        "x-timer",
        "x-ratelimit-remaining",
        "ratelimit-reset",
        "content-security-policy",
        "x-request-id",
        "x-correlation-id",
        "traceparent",
        "server-timing",
        "x-envoy-upstream-service-time",
        "via",
        "nel",
        "expires",
        "last-modified",
        "x-kong-proxy-latency",
        "x-cloud-trace-context",
        "x-b3-spanid",
        "x-transaction-id",
        "x-process-time",
        "x-amz-id-2",
        "report-to",
        "set-cookie",
    ] {
        assert!(same("text", name) && same("", name), "{name}");
    }
    for name in [
        "location",
        "content-type",
        "link",
        "retry-after",
        "x-total-count",
    ] {
        assert!(!same("text", name) && !same("", name), "{name}");
    }
    // Without a body, the headers are the answer.
    for name in ["etag", "x-exists"] {
        assert!(same("text", name) && !same("", name), "{name}");
    }
}

#[tokio::test]
async fn a_save_that_a_cap_would_refuse_is_said_before_it_is_asked() {
    let (target, _running) = backend(answering(|parts, _| {
        parts.uri.path().to_string().into_response()
    }))
    .await;
    let app = App::recording(&target).await;
    for i in 0..3 {
        app.get(&format!("/items/{i}")).await;
    }
    let refusals = async || {
        let view = app.api("GET", "", None).await.1;
        [&view["refusal"], &view["refusal_replacing"]].map(|r| r.as_str().map(str::to_string))
    };
    assert_eq!(refusals().await, [None, None]);
    // The rules the service has leave no room for those of the recording.
    let filled = app.state.store.update(|config| {
        let mut rule = crate::server::test_support::mock_service("s", "mine")
            .rules
            .remove(0);
        config.services[0].rules = (0..999)
            .map(|i| {
                rule.name = format!("r{i}");
                rule.sub_path = Some(format!("/own/{i}"));
                rule.clone()
            })
            .collect();
    });
    filled.await.unwrap();
    let [beside, instead] = refusals().await;
    assert!(beside.as_ref().unwrap().contains("MAX_RULES_PER_GROUP"));
    assert_eq!(instead, None);
    let refused = app.api("POST", "/save", Some(json!({}))).await;
    assert_eq!(
        (refused.0, refused.1["error"].as_str()),
        (409, beside.as_deref())
    );
    let saved = app
        .api("POST", "/save", Some(json!({"replace": true})))
        .await;
    assert_eq!((saved.0, &saved.1["rules_removed"]), (200, &json!(999)));
}

#[tokio::test]
async fn an_address_of_mimicway_is_the_one_its_own_caller_used() {
    let address = Arc::new(std::sync::OnceLock::<String>::new());
    let known = address.clone();
    let (target, running) = backend(answering(move |parts, _| {
        let to = format!("{}{}/next", known.get().unwrap(), parts.uri.path());
        (StatusCode::FOUND, [("location", to)]).into_response()
    }))
    .await;
    address.set(target.clone()).unwrap();
    let app = App::recording(&target).await;
    app.hear(&("GET", "/a", &[], "")).await;
    app.hear(&("GET", "/b", &[("host", "other.example")], ""))
        .await;
    running.abort();
    app.api("POST", "/save", Some(json!({"mock": true}))).await;
    let location = |heard: Heard| heard.1.unwrap();
    assert_eq!(
        location(app.hear(&("GET", "/a", &[], "")).await),
        format!("{}/s/a/next", app.root)
    );
    assert_eq!(
        location(app.hear(&("GET", "/b", &[], "")).await),
        "http://other.example/s/b/next"
    );
}

#[tokio::test]
async fn an_empty_recording_never_takes_the_place_of_the_rules_of_the_service() {
    let (target, running) = backend(axum::Router::new()).await;
    running.abort();
    let app = App::recording(&target).await;
    let own = crate::server::test_support::mock_service("s", "mine").rules;
    let filled = app
        .state
        .store
        .update(|config| config.services[0].rules = own);
    filled.await.unwrap();
    let both = Some(json!({"replace": true, "mock": true}));
    assert_eq!(app.api("POST", "/save", both).await.0, 409);
    let config = app.state.store.snapshot().await;
    assert_eq!(config.services[0].rules.len(), 1);
    assert!(
        !config.services[0].is_mocked && app.state.observation.recording.is_recording(None, "s")
    );
}

#[tokio::test]
async fn the_rules_a_recording_replaces_are_in_a_backup_however_recent_they_are() {
    let (target, _running) = backend(answering(|_, _| "x".into_response())).await;
    let app = App::recording(&target).await;
    app.get("/a").await;
    for name in ["first", "just-before"] {
        let mut own = crate::server::test_support::mock_service("s", "mine").rules;
        own[0].name = name.into();
        let filled = app
            .state
            .store
            .update(|config| config.services[0].rules = own);
        filled.await.unwrap();
    }
    assert_eq!(
        app.api("POST", "/save", Some(json!({"replace": true})))
            .await
            .0,
        200
    );
    app.state.store.flush().await;
    let backups = std::fs::read_dir(app.data_dir.join("backups")).unwrap();
    let held = |entry: std::io::Result<std::fs::DirEntry>| {
        let path = entry.unwrap().path();
        path.is_file()
            && std::fs::read_to_string(path)
                .unwrap()
                .contains("just-before")
    };
    assert!(backups.into_iter().any(held));
}

#[tokio::test]
async fn a_caller_gone_before_any_answer_is_counted() {
    let (target, _running) = backend(axum::Router::new().fallback(|| async {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    }))
    .await;
    let app = App::recording(&target).await;
    let call = app.client.get(format!("{}/s/slow", app.root));
    let call = call.timeout(std::time::Duration::from_millis(300)).send();
    assert!(call.await.is_err());
    for _ in 0..200 {
        if app.left_out().await == json!({"interrupted": 1}) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("{}", app.left_out().await);
}

#[test]
fn a_recording_being_saved_takes_nothing_more_and_is_saved_once() {
    let state = RecordingState::default();
    let key = RecordingState::key(None, "s");
    let left_out = || state.snapshot(None, "s").map(|s| s.left_out);
    state.start(None, "s");
    state.keep(&key, 0, sized(&state, "/a", 1));
    let saving = state.save(None, "s").unwrap();
    assert!(state.save(None, "s").is_none());
    state.keep(&key, 0, sized(&state, "/b", 1));
    assert_eq!(left_out(), Some(BTreeMap::from([(LeftOut::Saving, 1)])));
    assert!(saving.goes_on());
    // Given up: the recording goes on as it was.
    drop(saving);
    state.keep(&key, 0, sized(&state, "/c", 1));
    assert_eq!(state.snapshot(None, "s").unwrap().calls, 2);
    // Discarded and started again while it was being saved: the new one is another recording.
    let saving = state.save(None, "s").unwrap();
    state.stop(None, "s");
    assert!(!saving.goes_on());
    state.start(None, "s");
    assert!(!saving.goes_on());
    assert_eq!(saving.done(), 0);
    assert!(state.is_recording(None, "s"));
    let saving = state.save(None, "s").unwrap();
    // About to be forgotten: a recording asked for now would be too.
    assert!(!state.start(None, "s"));
    for path in ["/d", "/e"] {
        state.keep(&key, saving.snapshot.generation, sized(&state, path, 1));
    }
    // Asked before the save, and answered after it.
    let still = state
        .recorder(None, "s", "http://h", "/f", &HashMap::new())
        .unwrap();
    assert_eq!(saving.done(), 3);
    drop(still);
    assert!(!state.is_recording(None, "s"));
    assert!(state.start(None, "s"));
}

impl RecordingState {
    /// Adds a call to a recording in progress, for the tests of what becomes of it.
    pub(crate) fn hold_a_call(&self, group: Option<&str>, name: &str) {
        let (generation, _) = self.going_by(group, name).unwrap();
        self.keep(&Self::key(group, name), generation, sized(self, "/a", 1));
    }
}

/// An entry of a recording, as large as `size` with its path.
fn sized(state: &RecordingState, path: &str, size: usize) -> Entry {
    let mut held = Held::new(&state.held);
    assert!(held.grow(size));
    Entry {
        seq: 0,
        method: "GET".into(),
        sub_path: path.into(),
        path_params: BTreeMap::new(),
        query: BTreeMap::new(),
        negotiation: BTreeMap::new(),
        content_type: None,
        body: vec![],
        status: 200,
        headers: vec![],
        answer: String::new(),
        own: None,
        held,
    }
}

#[test]
fn a_recording_stays_within_its_bounds_and_says_what_it_left_out() {
    let state = RecordingState::default();
    let key = RecordingState::key(None, "s");
    let full = |state: &RecordingState| {
        let left_out = state.snapshot(None, "s").unwrap().left_out;
        left_out.get(&LeftOut::Full).copied().unwrap_or(0)
    };
    state.start(None, "s");
    for i in 0..MAX_REQUESTS {
        state.keep(&key, 0, sized(&state, &format!("/{i}"), 1));
    }
    assert_eq!((full(&state), state.held()), (0, MAX_REQUESTS));
    state.keep(&key, 0, sized(&state, "/more", 1));
    assert_eq!((full(&state), state.held()), (1, MAX_REQUESTS));
    // A known request still takes its new answer, up to the bytes the recording may hold.
    state.keep(
        &key,
        0,
        sized(&state, "/0", MAX_RECORDING_BYTES - MAX_REQUESTS + 1),
    );
    assert_eq!((full(&state), state.held()), (1, MAX_RECORDING_BYTES));
    state.keep(&key, 0, sized(&state, "/1", 2));
    assert_eq!((full(&state), state.held()), (2, MAX_RECORDING_BYTES));
    // Started again: what a relay of the recording before brings is not its own.
    state.stop(None, "s");
    assert_eq!(state.held(), 0);
    state.start(None, "s");
    state.keep(&key, 0, sized(&state, "/late", 1));
    assert_eq!(state.snapshot(None, "s").unwrap().calls, 0);
    // Starting a recording in progress keeps what it holds.
    state.keep(&key, 1, sized(&state, "/kept", 1));
    state.start(None, "s");
    assert_eq!(state.snapshot(None, "s").unwrap().calls, 1);
}

#[test]
fn copies_in_progress_count_against_what_all_recordings_may_hold() {
    let total = Arc::new(AtomicUsize::new(0));
    let chunk = vec![b'x'; MAX_RECORDING_BYTES];
    let mut copies: Vec<Copy> = (0..MAX_HELD_BYTES / MAX_RECORDING_BYTES)
        .map(|_| Copy::new(&total))
        .collect();
    for copy in &mut copies {
        copy.push(&chunk);
        assert!(copy.bytes.is_ok());
    }
    let mut late = Copy::new(&total);
    late.push(b"x");
    assert_eq!(late.bytes.err(), Some(LeftOut::Full));
    copies[0].push(b"x");
    assert_eq!(copies[0].bytes.as_ref().err(), Some(&LeftOut::TooLarge));
    assert_eq!(
        total.load(Ordering::Relaxed),
        MAX_HELD_BYTES - MAX_RECORDING_BYTES
    );
    drop(copies);
    assert_eq!(total.load(Ordering::Relaxed), 0);
}

#[test]
fn two_requests_are_the_same_one_only_when_every_part_is() {
    let state = RecordingState::default();
    let make = |change: &dyn Fn(&mut Entry)| {
        let mut entry = sized(&state, "/a", 0);
        change(&mut entry);
        entry.digest()
    };
    let pair = |k: &str, v: &str| BTreeMap::from([(k.to_string(), v.to_string())]);
    let digests = [
        make(&|_| ()),
        make(&|e| e.method = "PUT".into()),
        make(&|e| e.sub_path = "/a/b".into()),
        make(&|e| e.sub_path = "/a%2Fb".into()),
        make(&|e| e.query = pair("a", "b")),
        make(&|e| e.path_params = pair("a", "b")),
        make(&|e| e.query = pair("ab", "")),
        make(&|e| e.body = b"ab".to_vec()),
        make(&|e| drop(e.negotiation.insert("accept", "a".into()))),
    ];
    let distinct: std::collections::HashSet<_> = digests.iter().collect();
    assert_eq!(distinct.len(), digests.len());
    assert_eq!(make(&|e| e.sub_path = "//a/".into()), digests[0]);
    assert_eq!(make(&|e| e.status = 500), digests[0]);
}

#[tokio::test]
async fn a_recording_starts_on_a_relay_only_and_never_beside_automatic_mode() {
    let app = App::proxying("http://127.0.0.1:1").await;
    let observe = |body: Value| {
        let url = format!("{}/api/services/s/observe", app.root);
        app.client.post(url).json(&body).send()
    };
    assert_eq!(app.api("GET", "", None).await.1["recording"], false);
    assert_eq!(app.api("POST", "/save", Some(json!({}))).await.0, 409);
    assert_eq!(
        observe(json!({"mode": "automatic"}))
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(app.api("POST", "", None).await.0, 400);
    assert_eq!(
        observe(json!({"mode": "manual"})).await.unwrap().status(),
        204
    );
    assert_eq!(app.api("POST", "", None).await.0, 204);
    assert_eq!(app.api("GET", "", None).await.1["recording"], true);
    assert_eq!(
        observe(json!({"mode": "automatic"}))
            .await
            .unwrap()
            .status(),
        400
    );
    assert_eq!(app.api("DELETE", "", None).await.0, 204);
    assert_eq!(app.api("GET", "", None).await.1["recording"], false);
    app.state
        .store
        .try_update(|cfg| {
            cfg.services[0].is_mocked = true;
            Ok::<(), ()>(())
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(app.api("POST", "", None).await.0, 400);
}

#[tokio::test]
async fn saving_adds_to_the_rules_or_replaces_them() {
    let (target, _running) = backend(answering(|parts, _| {
        parts.uri.path().to_string().into_response()
    }))
    .await;
    let app = App::recording(&target).await;
    let own = |sub_path: &str| crate::models::Rule {
        name: "mine".into(),
        sub_path: Some(sub_path.into()),
        ..crate::server::test_support::mock_service("s", "mine")
            .rules
            .remove(0)
    };
    let set_rules = |rules: Vec<crate::models::Rule>| {
        let store = app.state.store.clone();
        async move {
            let change = |cfg: &mut MockConfig| {
                cfg.services[0].rules = rules;
                cfg.services[0].is_mocked = false;
                Ok::<(), ()>(())
            };
            store.try_update(change).await.unwrap().unwrap();
        }
    };
    set_rules(vec![own("/a")]).await;
    app.get("/a").await;
    app.get("/b").await;
    let (_, view) = app.api("GET", "", None).await;
    let of = |name: &str| view[name].as_u64().unwrap();
    assert_eq!(
        (of("rule_count"), of("existing_rules"), of("covered_rules")),
        (2, 1, 1)
    );
    let (_, saved) = app.api("POST", "/save", Some(json!({}))).await;
    assert_eq!(
        saved,
        json!({"rules_added": 1, "rules_removed": 0, "rules_covered": 1, "mocked": false, "calls_missed": 0})
    );
    assert_eq!(app.api("GET", "", None).await.1["recording"], false);
    app.api("POST", "", None).await;
    app.get("/a").await;
    let (_, saved) = app
        .api(
            "POST",
            "/save",
            Some(json!({"replace": true, "mock": true})),
        )
        .await;
    assert_eq!(
        saved,
        json!({"rules_added": 1, "rules_removed": 2, "rules_covered": 0, "mocked": true, "calls_missed": 0})
    );
    assert_eq!(app.get("/a").await, (200, "/a".into()));
    assert_eq!(app.get("/b").await.0, 404);
}

/// Every file under a directory, read whole.
pub(super) fn all_bytes(dir: &std::path::Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        match path.is_dir() {
            true => bytes.extend(all_bytes(&path)),
            false => bytes.extend(std::fs::read(path).unwrap()),
        }
    }
    bytes
}

/// One customer, told by every kind of answer and asked for in every part of a request: nothing of them is in the files,
/// they stay one customer, and every request is answered.
#[tokio::test]
async fn nobody_is_written_and_everybody_stays_the_same() {
    let answer = |parts: &axum::http::request::Parts, _: &str| {
        let json = [("content-type", "application/json")];
        let person =
            "\"firstName\":\"Zéphyrine\",\"lastName\":\"Dupontel\",\"email\":\"zeph@corp.fr\"";
        let kinds = "\"phone\":\"0671829314\",\"iban\":\"FR7630006000011234567890189\",\
            \"card\":\"4539578763621486\",\"nir\":\"185077505612323\",\"birthDate\":\"1985-07-14\",\
            \"address\":{\"street\":\"17 rue des Zinnias\",\"city\":\"Quimperlé\",\"zip\":\"29300\"}";
        match parts.uri.path() {
            "/customers" => {
                (json, format!("{{\"items\": [{{\"id\":7,{person}}}]}}")).into_response()
            }
            "/customers/7" => (json, format!("{{\"id\": 7, {person}, {kinds}}}")).into_response(),
            "/soap" => (
                [("content-type", "text/xml")],
                "<r><customer mail=\"zeph@corp.fr\"><nom>Zéphyrine Dupontel</nom></customer></r>",
            )
                .into_response(),
            "/token" => (
                [("content-type", "application/x-www-form-urlencoded")],
                "access_token=zk8Qw77xTq01&email=zeph%40corp.fr&lastName=Dupontel",
            )
                .into_response(),
            "/login" => (json, "{\"cartToken\":\"zk8Qw77xTq01\"}").into_response(),
            "/go" => (
                StatusCode::FOUND,
                [
                    ("location", "/me?email=zeph%40corp.fr"),
                    ("x-user", "zeph@corp.fr"),
                ],
            )
                .into_response(),
            _ => "found".into_response(),
        }
    };
    let customer = "{\"email\":\"zeph@corp.fr\",\"lastName\":\"Dupontel\",\"plan\":\"gold\"}";
    let calls: &[Sent] = &[
        ("GET", "/customers?email=zeph%40corp.fr", &[], ""),
        ("GET", "/customers/7", &[], ""),
        ("GET", "/soap", &[], ""),
        ("GET", "/token", &[], ""),
        ("GET", "/login", &[], ""),
        ("GET", "/go", &[], ""),
        ("GET", "/carts/zk8Qw77xTq01", &[], ""),
        ("GET", "/by-mail/zeph%40corp.fr", &[], ""),
        ("GET", "/search?q=Dupontel", &[], ""),
        ("POST", "/save", JSON, customer),
        ("POST", "/save", FORM, "lastName=Dupontel&phone=0671829314"),
        ("POST", "/note", &[], "call zeph@corp.fr"),
    ];
    let (app, before, after) = replayed(answer, calls).await;
    app.state.store.flush().await;
    let written = String::from_utf8_lossy(&all_bytes(&app.data_dir)).into_owned();
    assert!(written.contains("/by-mail/{email}"), "{written}");
    for value in [
        "phyrine",
        "Dupontel",
        "zeph@",
        "zeph%40",
        "corp.fr",
        "0671829314",
        "30006000011234567890189",
        "4539578763621486",
        "185077505612323",
        "1985-07-14",
        "Zinnias",
        "Quimperl",
        "29300",
        "zk8Qw77xTq01",
    ] {
        assert!(!written.contains(value), "{value} is written:\n{written}");
    }
    for (before, after) in before.iter().zip(&after) {
        assert_eq!(before.0, after.0, "{after:?}");
    }
    let read = |at: usize| -> Value { serde_json::from_str(&after[at].2).unwrap() };
    let (list, one) = (&read(0)["items"][0], read(1));
    for field in ["id", "firstName", "lastName", "email"] {
        assert_eq!(list[field], one[field]);
    }
    let name = |field: &str| one[field].as_str().unwrap().to_string();
    let full = format!("{} {}", name("firstName"), name("lastName"));
    assert!(
        after[2].2.contains(&format!("<nom>{full}</nom>")),
        "{}",
        after[2].2
    );
    assert!(after[2].2.contains(&name("email")));
    // Another customer, whom nobody recorded, is answered too, and so is the token the application was given.
    let token = read(4)["cartToken"].as_str().unwrap().to_string();
    assert_ne!(token, "zk8Qw77xTq01");
    for path in [
        "/customers?email=other%40x.org",
        &format!("/carts/{token}"),
        "/by-mail/a%40b.org",
    ] {
        assert_eq!(app.get(path).await.0, 200, "{path}");
    }
    // Who asks for something else gets no answer meant for a person.
    for path in ["/customers?email=none", "/by-mail/none"] {
        assert_ne!(app.get(path).await.0, 200, "{path}");
    }
}

#[tokio::test]
async fn the_user_chooses_what_is_replaced() {
    let answer = |parts: &axum::http::request::Parts, _: &str| match parts.uri.path() {
        "/me" => (
            [("content-type", "application/json")],
            "{\"pseudo\":\"Zedzed\",\"email\":\"zeph@corp.fr\",\"note\":\"to zeph@corp.fr\",\
              \"extra\":[{\"key\":\"badge\",\"value\":\"B7741\"}],\"lastName\":\"Dupontel\"}",
        )
            .into_response(),
        _ => "found".into_response(),
    };
    let (target, _running) = backend(answering(answer)).await;
    let app = App::recording(&target).await;
    for path in [
        "/me",
        "/s?q=Zedzed",
        "/s?lastName=Dupontel",
        "/by/zeph@corp.fr",
    ] {
        app.get(path).await;
    }
    let listed = |view: &Value| {
        let fields = view["replaced"].as_array().unwrap().iter();
        let one = |f: &Value| {
            format!(
                "{} {} {} {}",
                f["field"], f["kind"], f["values"], f["chosen"]
            )
        };
        fields.map(one).collect::<Vec<_>>()
    };
    let (_, view) = app.api("GET", "", None).await;
    assert_eq!(
        listed(&view),
        [
            "\"/\" \"email\" 1 false",
            "\"email\" \"email\" 1 false",
            "\"lastName\" \"last_name\" 2 false",
            "\"note\" \"email\" 1 false",
        ]
    );
    let choose = async |field: &str, becomes: &str| {
        let body = json!({"field": field, "as": becomes});
        app.api("PUT", "/fields", Some(body)).await.0
    };
    assert_eq!(choose("Pseudo", "first_name").await, 204);
    assert_eq!(choose("badge", "credential").await, 204);
    assert_eq!(choose("last_name", "kept").await, 204);
    assert_eq!(choose("note", "kept").await, 204);
    assert_eq!(choose("/", "kept").await, 204);
    assert!(choose("x", "no_such_kind").await >= 400);
    assert_eq!(choose(&"x".repeat(300), "kept").await, 400);
    let (_, view) = app.api("GET", "", None).await;
    assert_eq!(
        listed(&view),
        [
            "\"/\" null 0 true",
            "\"lastname\" null 0 true",
            "\"note\" null 0 true",
            "\"badge\" \"credential\" 1 true",
            "\"pseudo\" \"first_name\" 1 true",
            "\"email\" \"email\" 1 false",
            "\"q\" \"first_name\" 1 false",
        ]
    );
    assert!(!view["replaced"].to_string().contains("Zedzed"));
    // A choice taken back.
    assert_eq!(choose("/", "detected").await, 204);
    let saved = app.api("POST", "/save", Some(json!({"mock": true}))).await;
    assert_eq!(saved.0, 200, "{}", saved.1);
    assert_eq!(choose("email", "kept").await, 409);
    let written = app.saved().await;
    for gone in ["Zedzed", "B7741", "/by/zeph"] {
        assert!(!written.contains(gone), "{gone} in {written}");
    }
    let (_, me) = app.get("/me").await;
    let me: Value = serde_json::from_str(&me).unwrap();
    assert_eq!(
        (&me["lastName"], &me["note"]),
        (&json!("Dupontel"), &json!("to zeph@corp.fr"))
    );
    assert_ne!(me["email"], "zeph@corp.fr");
    assert_eq!(app.get("/s?lastName=Dupontel").await.0, 200);
    assert_ne!(app.get("/s?lastName=Else").await.0, 200);
}

/// The user keeps what the answers say; a credential is still written in no condition and in no path.
#[tokio::test]
async fn a_field_kept_writes_no_credential_of_a_request() {
    const JWT: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ6ZWQifQ.c2lnbmF0dXJlMTIz";
    let answer = |parts: &axum::http::request::Parts, _: &str| match parts.uri.path() {
        "/login" => (
            [("content-type", "application/json")],
            r#"{"session_token":"tok8f7d6c5b4a"}"#,
        )
            .into_response(),
        _ => "found".into_response(),
    };
    for kept in [&["/", "ref"][..], &["session_token", "/", "ref"]] {
        let (target, _running) = backend(answering(answer)).await;
        let app = App::recording(&target).await;
        let asked = [
            format!("/reset/{JWT}"),
            "/session/tok8f7d6c5b4a".to_string(),
            "/s?ref=tok8f7d6c5b4a".to_string(),
        ];
        app.get("/login").await;
        for path in &asked {
            app.get(path).await;
        }
        for field in kept {
            let body = json!({"field": field, "as": "kept"});
            assert_eq!(app.api("PUT", "/fields", Some(body)).await.0, 204);
        }
        let (status, saved) = app.api("POST", "/save", Some(json!({"mock": true}))).await;
        assert_eq!(status, 200, "{saved}");
        let service = app.state.store.snapshot().await.services[0].clone();
        for rule in &service.rules {
            let asks = json!([rule.name, rule.sub_path, rule.conditions]).to_string();
            for secret in ["eyJ", "tok8f7d6c5b4a"] {
                assert!(!asks.contains(secret), "{kept:?}: {asks}");
            }
        }
        for path in &asked {
            assert_eq!(app.get(path).await.0, 200, "{kept:?}: {path}");
        }
    }
}

/// A password that is the name of its own field, as test data often has, hides nothing of the request: the rule says
/// that the field is there.
#[tokio::test]
async fn a_password_that_is_the_name_of_its_field_leaves_the_field_named() {
    let (target, _running) = backend(answering(|_, body| {
        let answer = match body.contains("password") {
            true => "welcome",
            false => "missing",
        };
        answer.into_response()
    }))
    .await;
    let app = App::recording(&target).await;
    let login = async |body: &str| {
        let url = format!("{}/s/login", app.root);
        let request = app.client.post(url).body(body.to_string());
        let request = request.header("content-type", "application/json");
        request.send().await.unwrap().text().await.unwrap()
    };
    let calls = [
        (r#"{"username":"admin","password":"password"}"#, "welcome"),
        (r#"{"username":"admin"}"#, "missing"),
    ];
    for (body, answer) in calls {
        assert_eq!(login(body).await, answer);
    }
    let (status, saved) = app.api("POST", "/save", Some(json!({"mock": true}))).await;
    assert_eq!(status, 200, "{saved}");
    for (body, answer) in calls {
        assert_eq!(login(body).await, answer);
    }
}

/// The fields the user adds as the panel and its rules show them, and what they become.
#[tokio::test]
async fn a_field_is_added_under_the_name_the_rules_show() {
    let answer = |parts: &axum::http::request::Parts, _: &str| {
        match parts.uri.path() {
        "/me" => (
            [("content-type", "application/json")],
            r#"{"salary":1234.50,"debt":-300,"rate":1.5e3,"text":"Zedzed","user":{"content":"Zedzod"}}"#,
        )
            .into_response(),
        _ => "found".into_response(),
    }
    };
    let (target, _running) = backend(answering(answer)).await;
    let app = App::recording(&target).await;
    app.get("/me").await;
    app.get("/s?user.pseudo=Zadzad&filter%5Bnick%5D=Zudzud")
        .await;
    for (field, kind) in [
        ("salary", "national"),
        ("debt", "phone"),
        ("rate", "city"),
        ("text", "first_name"),
        ("content", "first_name"),
        ("user.pseudo", "first_name"),
        ("filter[nick]", "first_name"),
    ] {
        let body = json!({"field": field, "as": kind});
        assert_eq!(
            app.api("PUT", "/fields", Some(body)).await.0,
            204,
            "{field}"
        );
    }
    let saved = app.api("POST", "/save", Some(json!({"mock": true}))).await;
    assert_eq!(saved.0, 200, "{}", saved.1);
    let written = app.saved().await;
    for gone in ["Zedzed", "Zedzod", "Zadzad", "Zudzud"] {
        assert!(!written.contains(gone), "{gone} in {written}");
    }
    let (_, me) = app.get("/me").await;
    let me: Value = serde_json::from_str(&me).unwrap_or_else(|e| panic!("{e}: {me}"));
    for (field, before) in [("salary", 1234.5), ("debt", -300.0), ("rate", 1.5e3)] {
        assert_ne!(me[field].as_f64(), Some(before), "{field}");
    }
    assert!(me["salary"].is_f64() && me["debt"].as_i64().unwrap() < 0 && me["rate"].is_f64());
    assert_eq!(
        app.get("/s?user.pseudo=Zed&filter%5Bnick%5D=Zud").await.0,
        200
    );
}

/// What the user chose is always listed, or it could be undone nowhere.
#[tokio::test]
async fn the_fields_chosen_come_first_in_a_long_list() {
    let answer = |_: &axum::http::request::Parts, _: &str| {
        let fields: Vec<String> = (0..300)
            .map(|i| format!("\"f{i}\":\"z{i}@corp.fr\""))
            .collect();
        let body = format!("{{{},\"zz\":\"Zed\"}}", fields.join(","));
        ([("content-type", "application/json")], body).into_response()
    };
    let (target, _running) = backend(answering(answer)).await;
    let app = App::recording(&target).await;
    app.get("/me").await;
    for (field, status) in [("zz", 204), ("not_there", 204), ("_", 400), ("$ -", 400)] {
        let body = json!({"field": field, "as": "last_name"});
        assert_eq!(
            app.api("PUT", "/fields", Some(body)).await.0,
            status,
            "{field}"
        );
    }
    let (_, view) = app.api("GET", "", None).await;
    let listed = view["replaced"].as_array().unwrap();
    assert_eq!((listed.len(), &view["replaced_count"]), (200, &json!(302)));
    assert_eq!(
        (&listed[0]["field"], &listed[0]["values"]),
        (&json!("notthere"), &json!(0))
    );
    assert_eq!(listed[1]["field"], "zz");
}

/// What is read of a recording does not move while more is recorded.
#[test]
fn a_snapshot_keeps_the_calls_it_was_taken_with() {
    let state = RecordingState::default();
    let key = RecordingState::key(None, "s");
    state.start(None, "s");
    state.keep(&key, 0, sized(&state, "/list", 2));
    let snapshot = state.snapshot(None, "s").unwrap();
    state.keep(&key, 0, sized(&state, "/list", 2));
    assert_eq!((snapshot.calls, &snapshot.calls_of[..]), (1, &[1][..]));
    let now = state.snapshot(None, "s").unwrap();
    assert_eq!((now.calls, &now.calls_of[..]), (2, &[2][..]));
}

/// A long answer is read apart, after a short one that came later: the last answer its caller got is the one kept.
#[test]
fn an_answer_read_late_does_not_take_the_place_of_a_later_one() {
    let state = RecordingState::default();
    let key = RecordingState::key(None, "s");
    state.start(None, "s");
    let entry = |seq: u64, answer: &str, size: usize| Entry {
        seq,
        answer: answer.into(),
        ..sized(&state, "/list", size)
    };
    state.keep(&key, 0, entry(1, "[]", 2));
    state.keep(&key, 0, entry(0, "[1,2,3]", 700));
    let snapshot = state.snapshot(None, "s").unwrap();
    assert_eq!(snapshot.entries[0].answer, "[]");
    assert_eq!((snapshot.calls, snapshot.changed), (2, 1));
    assert_eq!(snapshot.calls_of, [2]);
    drop(snapshot);
    assert_eq!(state.held(), 2);
    state.keep(&key, 0, entry(2, "[4]", 5));
    assert_eq!(state.snapshot(None, "s").unwrap().entries[0].answer, "[4]");
}

/// Who saves as soon as they have a long answer saves it.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_answer_is_in_the_recording_saved_right_after() {
    let long = format!("[{}0]", "{\"lastName\":\"Dupontel\"},".repeat(3_000));
    assert!(long.len() > MAX_READ_AT_ONCE);
    let (target, _backend) = backend(answering(move |_, _| long.clone().into_response())).await;
    let app = App::recording(&target).await;
    assert_eq!(app.get("/list").await.0, 200);
    let (status, saved) = app.api("POST", "/save", Some(json!({"mock": true}))).await;
    assert_eq!((status, &saved["rules_added"]), (200, &json!(1)), "{saved}");
}

/// What a request says is a credential, for the judge below: where it is said, and where it comes back.
#[derive(Debug, Clone, Copy)]
enum At {
    Password,
    SessionToken,
    JsonPassword,
    JsonNested,
    FormPassword,
    XmlPassword,
    AnswerToken,
}

/// A request that holds `value` under a name that says nothing, or in its path.
fn coming_back(
    form: usize,
    value: &str,
) -> (
    String,
    BTreeMap<String, String>,
    Option<&'static str>,
    String,
) {
    let query = |name: &str, value: String| BTreeMap::from([(name.to_string(), value)]);
    let none = BTreeMap::new;
    let json = Some("application/json");
    match form {
        0 => ("/s".into(), query("ref", value.into()), None, String::new()),
        1 => (format!("/p/{value}"), none(), None, String::new()),
        2 => (
            format!("/p/a%40corp.fr%2C{value}"),
            none(),
            None,
            String::new(),
        ),
        3 => (format!("/p/x,{value}"), none(), None, String::new()),
        4 => ("/j".into(), none(), json, json!({"ref": value}).to_string()),
        5 => (
            "/j".into(),
            none(),
            json,
            json!({"a": [{"b": {"ref": value}}]}).to_string(),
        ),
        6 => (
            "/j".into(),
            none(),
            json,
            format!("[{}\"{value}\"]", "1,".repeat(40)),
        ),
        7 => (
            "/f".into(),
            none(),
            Some("application/x-www-form-urlencoded"),
            format!("ref={value}&x=1"),
        ),
        8 => (
            "/x".into(),
            none(),
            Some("text/xml"),
            format!("<a><ref>{value}</ref></a>"),
        ),
        9 => (
            "/s".into(),
            query("next", format!("/go/{value}")),
            None,
            String::new(),
        ),
        10 => (
            "/s".into(),
            query("next", format!("https://h.test/go?ref={value}&x=1")),
            None,
            String::new(),
        ),
        11 => ("/s".into(), query(value, "1".into()), None, String::new()),
        12 => (
            "/j".into(),
            none(),
            json,
            json!({"a": {value: 1}}).to_string(),
        ),
        13 => (
            "/x".into(),
            none(),
            Some("text/xml"),
            format!("<{value}><id>1</id></{value}>"),
        ),
        14 => (
            "/x".into(),
            none(),
            Some("text/xml"),
            format!("<Envelope><Body><{value}><id>1</id></{value}></Body></Envelope>"),
        ),
        15 => (
            "/f".into(),
            none(),
            Some("application/x-www-form-urlencoded"),
            format!("{value}=1"),
        ),
        _ => ("/h".into(), none(), None, String::new()),
    }
}

proptest! {
    #![proptest_config(crate::test_seed::config(400, 0xC4ED_E471))]

    /// The judge of what the user keeps: whatever the choices, a value that a request or an answer gives as a credential
    /// is in no name, path nor condition of a rule, wherever it comes back.
    #[test]
    fn no_credential_is_written_in_what_a_rule_asks_for(
        value in prop::sample::select(vec![
            "tok8f7d6c5b4a", "AlbatrosBleu", "0612345678", "zed7@corp.fr", "correct-horse-2",
            "blue.red7rose", "blue]red7rose", "zebra9marine",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ6ZWQifQ.c2lnbmF0dXJlMTIz",
        ]),
        said in prop::sample::select(vec![
            At::Password, At::SessionToken, At::JsonPassword, At::JsonNested, At::FormPassword, At::XmlPassword,
            At::AnswerToken,
        ]),
        forms in prop::collection::vec(0_usize..17, 1..5),
        choices in prop::collection::vec(
            (
                prop::sample::select(vec!["/", "ref", "password", "session_token", "next", "", "x"]),
                prop::sample::select(vec![None, Some(personal::Kind::FirstName), Some(personal::Kind::Phone)]),
            ),
            0..5,
        ),
        first in any::<bool>(),
    ) {
        // An answer gives a credential by its name for one word with a digit (`personal::fits`).
        prop_assume!(!matches!(said, At::AnswerToken) || value.contains(|c: char| c.is_ascii_digit()));
        let state = RecordingState::default();
        let entry = |seq: u64, (path, query, media, body): (String, BTreeMap<String, String>, Option<&str>, String)| {
            Entry {
                seq,
                query,
                content_type: media.map(str::to_string),
                body: body.into_bytes(),
                answer: seq.to_string(),
                ..sized(&state, &path, 10)
            }
        };
        let none = BTreeMap::new;
        let json = Some("application/json");
        let login = match said {
            At::Password => ("/login".into(), BTreeMap::from([("password".into(), value.into())]), None, String::new()),
            At::SessionToken => ("/login".into(), BTreeMap::from([("session_token".into(), value.into())]), None, String::new()),
            At::JsonPassword => ("/login".into(), none(), json, json!({"password": value}).to_string()),
            At::JsonNested => ("/login".into(), none(), json, json!({"auth": {"secret": {"value": value}}}).to_string()),
            At::FormPassword => ("/login".into(), none(), Some("application/x-www-form-urlencoded"), format!("password={value}")),
            At::XmlPassword => ("/login".into(), none(), Some("text/xml"), format!("<a><password>{value}</password></a>")),
            At::AnswerToken => ("/login".into(), none(), None, String::new()),
        };
        let mut login = entry(100, login);
        if matches!(said, At::AnswerToken) {
            login.headers = vec![("content-type".into(), "application/json".into())];
            login.answer = json!({"session_token": value}).to_string();
        }
        let mut entries: Vec<Arc<Entry>> = forms
            .iter()
            .enumerate()
            .map(|(seq, form)| {
                let mut one = entry(seq as u64, coming_back(*form, value));
                one.headers = vec![(value.to_lowercase(), "1".into()), ("x-kept".into(), "1".into())];
                Arc::new(one)
            })
            .collect();
        entries.insert(if first { 0 } else { entries.len() }, Arc::new(login));
        let mut chosen = personal::Choices::default();
        for (field, kind) in choices {
            chosen.set(field, Some(kind));
        }
        let calls = vec![1; entries.len()];
        let covers = crate::server::suggestion::links::Covers::from_config(&crate::models::MockConfig::empty());
        let planned = rules::plan(&entries, &calls, &covers, &personal::Seeds::drawn(), &chosen);
        for recorded in &planned.rules {
            let rule = &recorded.rule;
            let headers: Vec<&String> = rule.response.headers.iter().map(|h| &h.name).collect();
            let asks = json!([rule.name, rule.sub_path, rule.conditions, headers]).to_string();
            prop_assert!(!asks.to_lowercase().contains(&value.to_lowercase()), "{}", asks);
        }
    }
}
