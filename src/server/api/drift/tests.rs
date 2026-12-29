//! The comparison through the real router: an application calls the mock, then the mock is compared with a real server
//! of the test, which keeps what it is asked.
use crate::models::{BodyFragment, Group, HeaderEntry, MockConfig, MockResponse, Rule, Service};
use crate::server::test_support::{auth_disabled, mock_service, serve, temp_data_dir, test_state};
use axum::response::IntoResponse;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// What the real service was asked: the method, the address, the value of `Authorization`, every header name, the body.
#[derive(Debug, Clone)]
struct Seen {
    method: String,
    address: String,
    authorization: Option<String>,
    headers: Vec<String>,
    body: String,
}

#[derive(Clone, Default)]
struct Backend(Arc<Mutex<Vec<Seen>>>);

impl Backend {
    /// A real service that answers with `answer`, whatever it is asked.
    async fn answering(
        &self,
        answer: impl Fn(&Seen) -> axum::response::Response + Clone + Send + Sync + 'static,
    ) -> String {
        let seen = self.0.clone();
        let handler = move |request: axum::extract::Request| async move {
            let (parts, body) = request.into_parts();
            let body = axum::body::to_bytes(body, 1024 * 1024).await.unwrap();
            let authorization = parts.headers.get("authorization");
            let asked = Seen {
                method: parts.method.to_string(),
                address: parts.uri.to_string(),
                authorization: authorization.map(|v| v.to_str().unwrap().to_string()),
                headers: parts.headers.keys().map(|k| k.to_string()).collect(),
                body: String::from_utf8(body.to_vec()).unwrap(),
            };
            let response = answer(&asked);
            seen.lock().unwrap().push(asked);
            response
        };
        serve(axum::Router::new().fallback(handler)).await
    }

    fn seen(&self) -> Vec<Seen> {
        self.0.lock().unwrap().clone()
    }
}

fn json_answer(status: u16, body: Value) -> axum::response::Response {
    let status = axum::http::StatusCode::from_u16(status).unwrap();
    (status, axum::Json(body)).into_response()
}

fn rule(name: &str, method: &str, sub_path: &str, template: &str) -> Rule {
    let mut rule: Rule = serde_json::from_value(json!({
        "name": name, "method": method, "sub_path": sub_path, "action": "mock", "conditions": {},
        "response": {"body": []}
    }))
    .unwrap();
    rule.response = MockResponse {
        headers: vec![HeaderEntry {
            name: "Content-Type".into(),
            value: "application/json; charset=utf-8".into(),
        }],
        body: vec![BodyFragment::Template {
            template: template.into(),
        }],
        ..rule.response
    };
    rule
}

fn orders(target: &str) -> Service {
    Service {
        real_target_url: format!("{target}/v2"),
        rules: vec![
            rule(
                "one order",
                "GET",
                "/orders/{id}",
                r#"{"id": "{{path.id}}", "total": 3}"#,
            ),
            rule("new order", "POST", "/orders", r#"{"id": "1"}"#),
        ],
        ..mock_service("shop", "")
    }
}

struct Mock {
    root: String,
    client: reqwest::Client,
}

impl Mock {
    async fn of(service: Service, allowed_targets: Option<&str>) -> Self {
        let dir = temp_data_dir("drift");
        let groups = service.group_name.iter().map(|name| {
            let group = json!({"name": name, "code": "team1", "admins": [], "members": []});
            serde_json::from_value::<Group>(group).unwrap()
        });
        let config = MockConfig {
            groups: groups.collect(),
            services: vec![service],
        };
        let mut state = test_state(&dir, config, auth_disabled()).await;
        if let Some(list) = allowed_targets {
            let targets = crate::engine::AllowedTargets::parse(list).unwrap();
            state.proxy = crate::engine::ProxyClient::restricted(targets);
        }
        Self {
            root: serve(crate::server::build_router(state, &dir)).await,
            client: reqwest::Client::new(),
        }
    }

    async fn get(&self, path: &str) -> String {
        let answer = self.client.get(format!("{}{path}", self.root)).send().await;
        answer.unwrap().text().await.unwrap()
    }

    async fn compare(&self, service: &str, asked: Value) -> (u16, Value) {
        let url = format!("{}/api{service}/drift", self.root);
        let answer = self.client.post(url).json(&asked).send().await.unwrap();
        (answer.status().as_u16(), answer.json().await.unwrap())
    }
}

#[tokio::test]
async fn a_field_changed_in_the_real_service_is_a_drift_of_its_rule() {
    let backend = Backend::default();
    let changed = Arc::new(Mutex::new(false));
    let now = changed.clone();
    let target = backend
        .answering(move |_| match *now.lock().unwrap() {
            false => json_answer(200, json!({"id": "A-7", "total": 12.5})),
            true => json_answer(200, json!({"id": "A-7", "amount": "secret-12.5"})),
        })
        .await;
    let mock = Mock::of(orders(&target), None).await;
    mock.get("/shop/orders/42").await;

    let (status, same) = mock.compare("/services/shop", json!({})).await;
    assert_eq!(status, 200, "{same}");
    assert_eq!(
        same["compared"],
        json!([{
            "rule": "one order", "method": "GET", "path": "/shop/orders/42", "verdict": "same",
            "mock_status": 200, "real_status": 200, "differences": [], "difference_count": 0
        }])
    );

    *changed.lock().unwrap() = true;
    let (_, drifted) = mock.compare("/services/shop", json!({})).await;
    let found = &drifted["compared"][0];
    assert_eq!(found["verdict"], "different");
    assert_eq!(
        found["differences"],
        json!([{"what": "extra", "path": "total"}, {"what": "missing", "path": "amount"}])
    );
    // No value of the real service is in the answer.
    assert!(!drifted.to_string().contains("secret"), "{drifted}");
    // A comparison is no call of the application.
    let logs: Value = serde_json::from_str(&mock.get("/api/logs").await).unwrap();
    assert_eq!(logs.as_array().unwrap().len(), 1, "{logs}");
}

#[tokio::test]
async fn the_request_of_the_log_is_sent_again_without_what_would_change_its_answer() {
    let backend = Backend::default();
    let target = backend.answering(|_| json_answer(200, json!({}))).await;
    let mut service = orders(&target);
    service.group_name = Some("team".into());
    let mock = Mock::of(service, None).await;
    let url = format!(
        "{}/team1/shop/orders/a%20b?b=2&a=%C3%A9+x&mimicway-scenario=none&flag&b=%E9&c=d%20e",
        mock.root
    );
    let sent = mock.client.get(url).headers(
        [
            ("authorization", "Bearer of-the-application"),
            ("cookie", "session=1"),
            ("if-none-match", "\"1\""),
            ("range", "bytes=0-1"),
            ("accept-encoding", "gzip"),
            ("x-mimicway-scenario", "none"),
            ("x-tenant", "blue"),
        ]
        .into_iter()
        .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
        .collect::<reqwest::header::HeaderMap>(),
    );
    let sent = sent.send().await.unwrap();
    assert_eq!(sent.status(), 200, "{}", sent.text().await.unwrap());

    let asked = json!({"authorization": " Bearer given "});
    let (_, answer) = mock.compare("/groups/team/services/shop", asked).await;
    assert_eq!(answer["compared"][0]["real_status"], 200, "{answer}");
    let [seen] = &backend.seen()[..] else {
        panic!("one request: {:?}", backend.seen());
    };
    assert_eq!(
        seen.address,
        "/v2/orders/a%20b?b=2&a=%C3%A9+x&flag&b=%E9&c=d%20e"
    );
    assert_eq!(seen.authorization.as_deref(), Some("Bearer given"));
    assert!(seen.headers.contains(&"x-tenant".to_string()));
    for gone in ["cookie", "if-none-match", "range", "x-mimicway-scenario"] {
        assert!(!seen.headers.contains(&gone.to_string()), "{gone}");
    }
    assert!(!answer.to_string().contains("given"));
}

#[tokio::test]
async fn a_method_that_may_change_something_is_sent_only_when_it_is_named() {
    let backend = Backend::default();
    let target = backend
        .answering(|_| json_answer(201, json!({"id": 7})))
        .await;
    let mock = Mock::of(orders(&target), None).await;
    let post = mock.client.post(format!("{}/shop/orders", mock.root));
    post.body("{\"sku\": 1}").send().await.unwrap();

    let (_, answer) = mock.compare("/services/shop", json!({})).await;
    let left = json!([{"reason": "method", "method": "POST", "count": 1}]);
    assert_eq!(answer, json!({"compared": [], "not_sent": left}));
    assert_eq!(backend.seen().len(), 0);

    let (_, answer) = mock
        .compare("/services/shop", json!({"methods": ["POST"]}))
        .await;
    assert_eq!(
        answer["compared"][0]["differences"],
        json!([
            {"what": "status", "mock": 200, "real": 201},
            {"what": "type", "path": "id", "mock": ["text"], "real": ["number"]}
        ])
    );
    let seen = backend.seen();
    assert_eq!(
        (seen[0].method.as_str(), seen[0].body.as_str()),
        ("POST", "{\"sku\": 1}")
    );
}

#[tokio::test]
async fn a_backend_that_wants_credentials_gives_no_difference() {
    let backend = Backend::default();
    let target = backend
        .answering(|seen| match &seen.authorization {
            None => json_answer(401, json!({"error": "who are you?"})),
            Some(_) => json_answer(200, json!({"id": "1", "total": 1})),
        })
        .await;
    let mock = Mock::of(orders(&target), None).await;
    mock.get("/shop/orders/1").await;
    let (_, answer) = mock.compare("/services/shop", json!({})).await;
    let found = &answer["compared"][0];
    assert_eq!(found["verdict"], "credentials");
    assert_eq!(found["real_status"], 401);
    assert_eq!(found["differences"], json!([]));

    let given = json!({"authorization": "Bearer t"});
    let (_, answer) = mock.compare("/services/shop", given).await;
    assert_eq!(answer["compared"][0]["verdict"], "same");
    let wrong = json!({"authorization": "a\nb"});
    assert_eq!(mock.compare("/services/shop", wrong).await.0, 400);
}

/// The log hides `Authorization`: a rule told by it answered, and is the one compared.
#[tokio::test]
async fn a_rule_told_by_a_hidden_header_is_the_one_that_answered() {
    let backend = Backend::default();
    let target = backend
        .answering(|_| json_answer(200, json!({"id": "1", "total": 1})))
        .await;
    let on_authorization = |rule: Rule, operator: Value| Rule {
        conditions: serde_json::from_value(json!({"all_of": [{
            "source": {"type": "Header", "key": "authorization"}, "operator": operator,
        }]}))
        .unwrap(),
        ..rule
    };
    let path = "/orders/{id}";
    let mut nobody = rule("nobody", "GET", path, "{\"error\": \"who are you?\"}");
    nobody.response.status = 401;
    let service = |rules| Service {
        rules,
        ..orders(&target)
    };
    let of_alice = on_authorization(
        rule("of alice", "GET", path, r#"{"id": "1", "total": 3}"#),
        json!({"type": "Eq", "value": "Bearer alice"}),
    );
    // Any value: also the mark that the log writes in the place of the one it hides.
    let of_the_mark = on_authorization(
        rule("of the mark", "GET", path, "{}"),
        json!({"type": "Contains", "value": "redacted"}),
    );
    let mock = Mock::of(service(vec![of_the_mark, of_alice, nobody]), None).await;
    let call = async |token: &str, id: u32| {
        let call = mock.client.get(format!("{}/shop/orders/{id}", mock.root));
        call.header("authorization", token).send().await.unwrap();
    };
    call("Bearer alice", 1).await;
    call("Bearer bob", 2).await;
    let (_, answer) = mock.compare("/services/shop", json!({})).await;
    let said = |at: usize| {
        let one = &answer["compared"][at];
        (one["rule"].clone(), one["verdict"].clone())
    };
    assert_eq!(said(0), (json!("nobody"), json!("different")), "{answer}");
    assert_eq!(said(1), (json!("of alice"), json!("same")), "{answer}");
}

/// The rules corrected since: what the log hides makes no rule answer that would not any more.
#[tokio::test]
async fn a_rule_changed_since_is_judged_by_what_can_be_told() {
    let backend = Backend::default();
    let target = backend
        .answering(|_| json_answer(200, json!({"id": "1", "total": 1})))
        .await;
    let on = |name: &str, conditions: Value| Rule {
        conditions: serde_json::from_value(conditions).unwrap(),
        ..rule(name, "GET", "/orders/{id}", r#"{"id": "1", "total": 3}"#)
    };
    let token = json!({"source": {"type": "Header", "key": "Authorization"}, "operator": {"type": "Eq", "value": "Bearer t"}});
    let there = json!({"source": {"type": "Header", "key": "Authorization"}, "operator": {"type": "Exists"}});
    let version = |v: &str| json!({"source": {"type": "QueryParam", "key": "v"}, "operator": {"type": "Eq", "value": v}});
    let service = |rules: Vec<Rule>| Service {
        rules,
        ..orders(&target)
    };
    let last = || on("last", json!({}));
    let first = on("first", json!({"all_of": [token.clone(), version("1")]}));
    let mock = Mock::of(service(vec![first, last()]), None).await;
    let call = mock
        .client
        .get(format!("{}/shop/orders/1?v=1", mock.root))
        .header("authorization", "Bearer t");
    call.send().await.unwrap();

    for (now, answers) in [
        (
            vec![on(
                "first",
                json!({"all_of": [token.clone(), version("1")]}),
            )],
            "first",
        ),
        (
            vec![on(
                "first",
                json!({"all_of": [token.clone(), version("2")]}),
            )],
            "last",
        ),
        (
            vec![
                on("new", json!({})),
                on("first", json!({"all_of": [there.clone()]})),
            ],
            "new",
        ),
        (vec![on("new", json!({"all_of": [there.clone()]}))], "new"),
        (vec![on("new", json!({"all_of": [token.clone()]}))], "last"),
        (
            vec![on("new", json!({"any_of": [token.clone(), version("1")]}))],
            "new",
        ),
        (
            vec![on("new", json!({"any_of": [token.clone(), version("2")]}))],
            "last",
        ),
        (
            vec![on(
                "first",
                json!({"any_of": [token.clone(), version("2")]}),
            )],
            "first",
        ),
        (
            vec![on(
                "first",
                json!({"all_of": [token.clone()], "any_of": [version("2")]}),
            )],
            "last",
        ),
    ] {
        let rules: Vec<Rule> = now.into_iter().chain([last()]).collect();
        let said = json!(rules).to_string();
        let url = format!("{}/api/services/shop", mock.root);
        let put = mock.client.put(url).json(&service(rules)).send().await;
        assert_eq!(put.unwrap().status(), 200);
        let (_, answer) = mock.compare("/services/shop", json!({})).await;
        assert_eq!(answer["compared"][0]["rule"], answers, "{said}: {answer}");
    }
}

#[tokio::test]
async fn the_authorization_given_takes_the_place_of_the_one_of_the_address() {
    let backend = Backend::default();
    let target = backend.answering(|_| json_answer(200, json!({}))).await;
    let mock = Mock::of(orders(&target.replace("//", "//user:pass@")), None).await;
    mock.get("/shop/orders/1").await;
    mock.compare("/services/shop", json!({"authorization": "Bearer t"}))
        .await;
    mock.compare("/services/shop", json!({})).await;
    let seen = backend.seen();
    let sent = |at: usize| {
        let names = seen[at].headers.iter();
        let times = names.filter(|name| *name == "authorization").count();
        (times, seen[at].authorization.clone().unwrap())
    };
    assert_eq!(sent(0), (1, "Bearer t".into()));
    assert_eq!(sent(1), (1, "Basic dXNlcjpwYXNz".into()));
}

/// The rules of a service may cost what their scripts may, for each request of the log: only those that are sent are
/// paid, and the calls to the mocks do not wait for them (this test has one thread, as a container of one processor).
#[tokio::test]
async fn a_comparison_keeps_no_call_waiting_and_runs_the_scripts_of_what_it_sends() {
    let backend = Backend::default();
    let target = backend.answering(|_| json_answer(200, json!({}))).await;
    let mut service = orders(&target);
    let mock = Arc::new(Mock::of(service.clone(), None).await);
    for id in 0..12 {
        mock.get(&format!("/shop/orders/{id}")).await;
    }
    // Ends at the limit of operations, each of them on a long text: slow however fast the machine and the build are.
    let endless =
        r#"let s = "ab"; while s.len() < 1000000 { s += s; } loop { s.to_upper().to_lower(); }"#;
    service.rules[0].script = Some(endless.into());
    let url = format!("{}/api/services/shop", mock.root);
    let put = mock.client.put(url).json(&service).send().await;
    assert_eq!(put.unwrap().status(), 200);
    let started = std::time::Instant::now();
    mock.get("/shop/orders/12").await;
    let one = started.elapsed();
    let comparing = mock.clone();
    let comparison =
        tokio::spawn(async move { comparing.compare("/services/shop", json!({})).await });
    let mut longest = std::time::Duration::ZERO;
    while !comparison.is_finished() {
        let started = std::time::Instant::now();
        mock.get("/api/health").await;
        longest = longest.max(started.elapsed());
    }
    let (_, answer) = comparison.await.unwrap();
    assert_eq!(answer["compared"].as_array().unwrap().len(), 3);
    assert_eq!(answer["not_sent"][0]["count"], 10);
    assert!(longest < one / 2, "{longest:?} for a script of {one:?}");
}

#[tokio::test]
async fn each_request_is_sent_once_and_three_of_a_rule_at_most() {
    let backend = Backend::default();
    let target = backend
        .answering(|_| json_answer(200, json!({"id": "1", "total": 1})))
        .await;
    let mock = Mock::of(orders(&target), None).await;
    for id in [1, 2, 2, 3, 4, 5] {
        mock.get(&format!("/shop/orders/{id}")).await;
    }
    let (_, answer) = mock.compare("/services/shop", json!({})).await;
    let paths: Vec<_> = backend.seen().into_iter().map(|s| s.address).collect();
    assert_eq!(paths, ["/v2/orders/5", "/v2/orders/4", "/v2/orders/3"]);
    let left = json!([{"reason": "bound", "method": "GET", "count": 2}]);
    assert_eq!(answer["not_sent"], left);
}

#[tokio::test]
async fn nothing_is_sent_outside_the_allowed_targets_nor_where_a_redirection_leads() {
    let elsewhere = Backend::default();
    let other = elsewhere.answering(|_| json_answer(200, json!({}))).await;
    let backend = Backend::default();
    let target = backend
        .answering(move |_| axum::response::Redirect::temporary(&other).into_response())
        .await;
    let mock = Mock::of(orders(&target), Some("10.0.0.0/8")).await;
    mock.get("/shop/orders/1").await;
    let (_, answer) = mock.compare("/services/shop", json!({})).await;
    assert_eq!(answer["compared"][0]["verdict"], "refused_target");
    assert_eq!(backend.seen().len(), 0);

    let mock = Mock::of(orders(&target), None).await;
    mock.get("/shop/orders/1").await;
    let (_, answer) = mock.compare("/services/shop", json!({})).await;
    assert_eq!(answer["compared"][0]["real_status"], 307);
    assert_eq!((backend.seen().len(), elsewhere.seen().len()), (1, 0));
}

#[tokio::test]
async fn an_answer_that_cannot_be_read_says_why() {
    let backend = Backend::default();
    let target = backend
        .answering(|seen| {
            let ty = [("content-type", "application/json; charset=utf-8")];
            match seen.address.as_str() {
                "/v2/orders/large" => (ty, "1".repeat(1024 * 1024 + 1)).into_response(),
                "/v2/orders/zip" => {
                    let zip = [ty[0], ("content-encoding", "br")];
                    (zip, "x").into_response()
                }
                _ => (ty, "not a document").into_response(),
            }
        })
        .await;
    let mock = Mock::of(orders(&target), None).await;
    for id in ["large", "zip", "text"] {
        mock.get(&format!("/shop/orders/{id}")).await;
    }
    let (_, answer) = mock.compare("/services/shop", json!({})).await;
    let said: Vec<_> = answer["compared"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["unread"].clone(), c["verdict"].clone()))
        .collect();
    assert_eq!(
        said,
        [
            (Value::Null, json!("different")),
            (json!("encoded"), json!("same")),
            (json!("too_large"), json!("same")),
        ],
        "{answer}"
    );
}

#[tokio::test]
async fn a_service_without_a_target_and_a_rule_that_is_gone_say_so() {
    let mock = Mock::of(
        Service {
            real_target_url: String::new(),
            ..orders("http://localhost:1")
        },
        None,
    )
    .await;
    assert_eq!(mock.compare("/services/shop", json!({})).await.0, 400);

    let backend = Backend::default();
    let target = backend.answering(|_| json_answer(200, json!({}))).await;
    let mock = Mock::of(orders(&target), None).await;
    mock.get("/shop/orders/1").await;
    let mut service = serde_json::to_value(orders(&target)).unwrap();
    service["rules"].as_array_mut().unwrap().remove(0);
    let url = format!("{}/api/services/shop", mock.root);
    let put = mock.client.put(url).json(&service).send().await.unwrap();
    assert_eq!(put.status(), 200);
    let (_, answer) = mock.compare("/services/shop", json!({})).await;
    let left = json!([{"reason": "no_rule", "method": "GET", "count": 1}]);
    assert_eq!(answer, json!({"compared": [], "not_sent": left}));
    assert_eq!(backend.seen().len(), 0);
}
