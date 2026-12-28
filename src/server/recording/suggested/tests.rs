// The proofs of a recording, asked of the rules suggested from observed traffic: through the real router and a real
// backend, nothing personal is in the files automatic mode writes nor in a suggestion, one customer stays one, and a
// request that held a personal value is answered.
//
// What this does not see: the recognition itself (`personal::tests`), and a value observed that nothing recognises.
use super::super::tests::{App, all_bytes, answering, backend};
use super::*;
use axum::response::IntoResponse;
use serde_json::{Value, json};

const HIDDEN: &[&str] = &[
    "phyrine",
    "Dupontel",
    "Martinache",
    "zeph",
    "corp.fr",
    "0671829314",
    "zk8Qw77xTq01",
    "Quimperl",
];

fn customers() -> axum::Router {
    answering(|parts, body| {
        let json = [("content-type", "application/json")];
        let zephyrine =
            "\"firstName\":\"Zéphyrine\",\"lastName\":\"Dupontel\",\"email\":\"zeph@corp.fr\"";
        let query = parts.uri.query().unwrap_or_default();
        match parts.uri.path() {
            "/customers" if query.contains("zeph") => {
                (json, format!("{{\"items\": [{{\"id\":7,{zephyrine}}}]}}")).into_response()
            }
            "/customers" => (json, "{\"items\": []}").into_response(),
            // A customer number tells the answers apart as well as the address does.
            "/orders" if query.contains("number=7") => {
                (json, format!("{{\"count\":3,{zephyrine}}}")).into_response()
            }
            "/orders" => (json, "{\"count\":5,\"lastName\":\"Martinache\"}").into_response(),
            "/me" => (
                [
                    ("content-type", "application/json"),
                    ("x-user", "zeph@corp.fr"),
                ],
                format!(
                    "{{{zephyrine},\"phone\":\"0671829314\",\"token\":\"zk8Qw77xTq01\",\
                    \"address\":{{\"street\":\"17 rue X\",\"city\":\"Quimperlé\"}}}}"
                ),
            )
                .into_response(),
            "/sessions/zk8Qw77xTq01" => (json, "{\"open\":true}").into_response(),
            // A block per item asked for, each with the same name written by the backend.
            "/lines" => {
                let asked: Value = serde_json::from_str(body).unwrap();
                let line = |item: &Value| {
                    format!(
                        "<line><ref>{}</ref><lastName>Dupontel</lastName></line>",
                        item["ref"].as_str().unwrap()
                    )
                };
                let lines: String = asked["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(line)
                    .collect();
                (
                    [("content-type", "text/xml")],
                    format!("<lines>{lines}</lines>"),
                )
                    .into_response()
            }
            _ => "found".into_response(),
        }
    })
}

async fn call_all(app: &App) {
    for path in [
        "/customers?email=zeph%40corp.fr",
        "/customers?email=zeph%40corp.fr",
        "/customers?email=other%40corp.fr",
        "/orders?email=zeph%40corp.fr&number=7",
        "/orders?email=other%40corp.fr&number=8",
        "/orders?email=zeph%40corp.fr&number=7",
        "/me",
        "/me",
        "/me",
        "/sessions/zk8Qw77xTq01",
        "/sessions/zk8Qw77xTq01",
        "/sessions/zk8Qw77xTq01",
    ] {
        assert_eq!(app.get(path).await.0, 200, "{path}");
    }
    for refs in [&["a1", "b2"][..], &["c3"], &["d4", "e5", "f6"]] {
        assert_eq!(lines(app, refs).await.0, 200);
    }
}

async fn lines(app: &App, refs: &[&str]) -> (u16, String) {
    let items: Vec<Value> = refs.iter().map(|r| json!({"ref": r})).collect();
    let url = format!("{}/s/lines", app.root);
    let request = app.client.post(url).json(&json!({"items": items}));
    let response = request.send().await.unwrap();
    (response.status().as_u16(), response.text().await.unwrap())
}

async fn observe(app: &App, mode: &str) {
    let url = format!("{}/api/services/s/observe", app.root);
    let request = app.client.post(url).json(&json!({"mode": mode}));
    assert!(request.send().await.unwrap().status().is_success());
}

fn assert_hidden(text: &str) {
    for value in HIDDEN {
        assert!(!text.contains(value), "{value} is written:\n{text}");
    }
}

/// The answers of the mock, asked in place of the backend.
async fn judge_the_mock(app: &App) {
    let read = async |path: &str| -> Value {
        let (status, body) = app.get(path).await;
        assert_eq!(status, 200, "{path}: {body}");
        assert_hidden(&body);
        serde_json::from_str(&body).unwrap()
    };
    let me = read("/me").await;
    // The answer that most calls got, for whoever asks by an address.
    for email in ["zeph%40corp.fr", "nobody%40x.org"] {
        let found = read(&format!("/customers?email={email}")).await;
        for field in ["firstName", "lastName", "email"] {
            assert_eq!(found["items"][0][field], me[field]);
        }
    }
    assert_eq!(app.get("/customers?email=none").await.0, 404);
    // Beside apart by the number, which is nobody's.
    assert_eq!(
        read("/orders?email=a%40b.org&number=7").await["lastName"],
        me["lastName"]
    );
    assert_eq!(read("/orders?email=a%40b.org&number=8").await["count"], 5);
    // The token the application is given leads where the real one did.
    let token = me["token"].as_str().unwrap();
    assert_eq!(read(&format!("/sessions/{token}")).await["open"], true);
}

#[tokio::test]
async fn automatic_mode_writes_nobody() {
    let (target, backend) = backend(customers()).await;
    let app = App::proxying(&target).await;
    observe(&app, "automatic").await;
    call_all(&app).await;
    app.state.observation.automatic.settled().await;
    let rules = |app: &App| {
        let state = app.state.clone();
        async move { state.store.snapshot().await.services[0].rules.clone() }
    };
    let before = rules(&app).await;
    assert_eq!(app.get("/me").await.0, 200);
    app.state.observation.automatic.settled().await;
    assert_eq!(
        rules(&app).await,
        before,
        "the same rules after another call"
    );

    backend.abort();
    app.state
        .store
        .try_update(|config| {
            config.services[0].is_mocked = true;
            Ok::<_, ()>(())
        })
        .await
        .unwrap()
        .unwrap();
    app.state.store.flush().await;
    assert_hidden(&String::from_utf8_lossy(&all_bytes(&app.data_dir)));
    judge_the_mock(&app).await;
}

#[tokio::test]
async fn an_accepted_suggestion_names_nobody() {
    let (target, backend) = backend(customers()).await;
    let app = App::proxying(&target).await;
    observe(&app, "manual").await;
    call_all(&app).await;
    let url = format!("{}/api/services/s/suggestions", app.root);
    let answer = app.client.get(url).send().await.unwrap();
    let mut suggestions: Vec<Value> = answer.json().await.unwrap();
    let mut rules = Vec::new();
    for suggestion in &mut suggestions {
        // What was observed is shown beside the rules, never in them.
        suggestion.as_object_mut().unwrap().remove("paths");
        assert_hidden(&suggestion.to_string());
        if suggestion["sub_path"] == "/lines" {
            // The script of the list would write the name in clear, and no other rule explains the answers.
            assert_eq!(suggestion["outcome"], "VarianceUnexplained");
            continue;
        }
        let several = suggestion["rules"].as_array().cloned();
        for rule in several.unwrap_or_else(|| vec![suggestion["rule"].clone()]) {
            assert!(rule.is_object(), "{suggestion}");
            rules.push(json!({
                "name": format!("r{}", rules.len()), "method": rule["method"], "sub_path": rule["sub_path"], "action": "mock",
                "conditions": rule["conditions"], "response": rule["response"], "script": rule["script"],
            }));
        }
    }
    let of = |path: &str| {
        let found = suggestions.iter().find(|s| s["sub_path"] == path);
        found.unwrap_or_else(|| panic!("{path} in {suggestions:?}"))
    };
    assert_eq!(of("/customers")["merged"], 1);
    assert_eq!(of("/orders")["merged"], 0);
    // The suggestion already read it as an identifier.
    assert_eq!(of("/sessions/{id}")["merged"], 0);
    let replaced = of("/me")["replaced"].as_array().unwrap();
    for field in ["lastName", "phone", "token", "city"] {
        assert!(replaced.contains(&json!(field)), "{field} in {replaced:?}");
    }
    let endpoints = app.state.observation.endpoints(None, "s");
    let as_observed = crate::server::suggestion::suggest_for_service(&endpoints);
    let lines = as_observed.iter().find(|s| s.sub_path == "/lines").unwrap();
    assert!(rules_of(&lines.outcome)[0].list.is_some(), "{lines:?}");

    backend.abort();
    app.state
        .store
        .try_update(|config| {
            config.services[0].is_mocked = true;
            config.services[0].rules = serde_json::from_value(Value::Array(rules)).unwrap();
            Ok::<_, ()>(())
        })
        .await
        .unwrap()
        .unwrap();
    judge_the_mock(&app).await;
}

/// A backend that puts personal values where a suggestion writes names: of a parameter it repeats, of the items of a
/// list, of a header; and answers that only the order of the calls would choose between.
fn echoes() -> axum::Router {
    answering(|parts, body| {
        let query = parts.uri.query().unwrap_or_default();
        let json = [("content-type", "application/json")];
        match parts.uri.path() {
            "/echo" => {
                let value = query.split_once('=').map_or("", |(_, value)| value);
                (json, json!({ "code": value }).to_string()).into_response()
            }
            "/items" => {
                let asked: Value = serde_json::from_str(body).unwrap();
                let line = |item: &Value| {
                    format!(
                        "<line><ref>{}</ref></line>",
                        item["zed@corp.fr"].as_str().unwrap()
                    )
                };
                let lines: String = asked["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(line)
                    .collect();
                (
                    [("content-type", "text/xml")],
                    format!("<lines>{lines}</lines>"),
                )
                    .into_response()
            }
            "/start" => (
                [
                    ("content-type", "application/json"),
                    ("x-next", "/go?lastName=Dupontel"),
                ],
                "{\"alias\":\"Dupontel\"}",
            )
                .into_response(),
            "/lookup" if query.contains("a%40") => "yes".into_response(),
            "/lookup" => "no".into_response(),
            _ if query.ends_with("one") => "X".into_response(),
            _ => "Y".into_response(),
        }
    })
}

#[tokio::test]
async fn a_personal_value_in_a_name_or_a_header_is_written_nowhere() {
    let (target, _backend) = backend(echoes()).await;
    let app = App::proxying(&target).await;
    observe(&app, "automatic").await;
    for value in ["alpha", "beta", "gamma"] {
        app.get(&format!("/echo?0612345678={value}")).await;
        app.get("/start").await;
    }
    for refs in [&["a1", "b2"][..], &["c3"], &["d4", "e5", "f6"]] {
        let items: Vec<Value> = refs.iter().map(|r| json!({"zed@corp.fr": r})).collect();
        let url = format!("{}/s/items", app.root);
        let request = app.client.post(url).json(&json!({"items": items}));
        assert!(request.send().await.unwrap().status().is_success());
    }
    app.state.observation.automatic.settled().await;
    app.state.store.flush().await;
    let written = String::from_utf8_lossy(&all_bytes(&app.data_dir)).into_owned();
    assert!(written.contains("/start"), "{written}");
    for value in ["0612345678", "zed@corp.fr", "Dupontel"] {
        assert!(!written.contains(value), "{value} is written:\n{written}");
    }
}

/// Paths that become one route keep the rules that ask for different things.
#[tokio::test]
async fn paths_that_become_one_route_keep_their_rules() {
    let (target, backend) = backend(echoes()).await;
    let app = App::proxying(&target).await;
    observe(&app, "automatic").await;
    let calls = [
        "a%40corp.fr?akey=one",
        "a%40corp.fr?akey=two",
        "b%40corp.fr?bkey=one",
        "b%40corp.fr?bkey=two",
    ];
    for call in calls.iter().chain(&calls) {
        assert_eq!(app.get(&format!("/p/{call}")).await.0, 200);
    }
    app.state.observation.automatic.settled().await;
    backend.abort();
    let mocked = app.state.store.try_update(|config| {
        config.services[0].is_mocked = true;
        Ok::<_, ()>(())
    });
    mocked.await.unwrap().unwrap();
    for call in calls {
        let answer = if call.ends_with("one") { "X" } else { "Y" };
        assert_eq!(
            app.get(&format!("/p/{call}")).await,
            (200, answer.to_string()),
            "{call}"
        );
    }
}

/// Automatic mode reads the latest calls: which of two answers a personal value told apart is kept follows neither their
/// order nor their number.
#[tokio::test]
async fn the_answer_kept_does_not_change_with_the_calls() {
    let (target, _backend) = backend(echoes()).await;
    let app = App::proxying(&target).await;
    observe(&app, "automatic").await;
    let mut written = std::collections::BTreeSet::new();
    for i in 0..60 {
        let who = if (i % 7) < 4 { "a" } else { "b" };
        app.get(&format!("/lookup?email={who}%40corp.fr")).await;
        app.state.observation.automatic.settled().await;
        let rules = app.state.store.snapshot().await.services[0].rules.clone();
        if i >= 7 {
            written.insert(serde_json::to_string(&rules).unwrap());
        }
    }
    assert_eq!(written.len(), 1, "{written:?}");
}

/// The general answer first, then those of a parameter: the rules that ask for more are read before.
#[tokio::test]
async fn paths_that_become_one_route_answer_as_the_backend_did() {
    let (target, backend) = backend(answering(|parts, _| {
        match parts.uri.query() {
            Some("plan=one") => "X",
            Some("plan=two") => "Y",
            _ if parts.uri.path().ends_with("/list") => "list",
            _ if parts.uri.path().starts_with("/q/b") => "mail",
            _ if parts.uri.path() == "/r/1" => "one",
            _ if parts.uri.path() == "/r/2" => "two",
            _ if parts.uri.path().starts_with("/r/b") => "mail",
            _ => "default",
        }
        .into_response()
    }))
    .await;
    let app = App::proxying(&target).await;
    observe(&app, "automatic").await;
    let calls = [
        "/p/a%40corp.fr",
        "/p/b%40corp.fr?plan=one",
        "/p/b%40corp.fr?plan=two",
        "/p/Dupontel/open?lastName=Dupontel",
        "/p/list/open",
        "/p/Dupontel/list",
        "/q/Dupontel",
        "/q/b%40corp.fr",
        "/r/Dupontel",
        "/r/1",
        "/r/2",
        "/r/b%40corp.fr",
    ];
    let mut before = Vec::new();
    for path in calls {
        for _ in 0..2 {
            app.get(path).await;
        }
        before.push(app.get(path).await);
        app.state.observation.automatic.settled().await;
    }
    backend.abort();
    let mocked = app.state.store.try_update(|config| {
        config.services[0].is_mocked = true;
        Ok::<_, ()>(())
    });
    mocked.await.unwrap().unwrap();
    for (path, answer) in calls.into_iter().zip(before) {
        assert_eq!(app.get(path).await, answer, "{path}");
    }
}

/// A name or a number recognised elsewhere is not written as the name of a field nor of a header.
#[tokio::test]
async fn automatic_mode_writes_nobody_in_a_name() {
    let (target, _running) = backend(answering(|parts, _| match parts.uri.path() {
        "/me" => (
            [
                ("content-type", "application/json"),
                ("x-next", "/go?lastName=Dupontel"),
                ("0671829314", "abc"),
                ("zk8qw77xtq01", "abc"),
            ],
            "{\"page\":{\"lastName\":\"Page\"},\"token\":\"zk8qw77xtq01\"}",
        )
            .into_response(),
        _ if parts.uri.query().unwrap_or_default().ends_with("one") => "X".into_response(),
        _ => "Y".into_response(),
    }))
    .await;
    let app = App::proxying(&target).await;
    observe(&app, "automatic").await;
    for _ in 0..3 {
        for path in [
            "/me",
            "/search?Dupontel=one",
            "/search?Dupontel=two",
            "/list?page=one",
            "/list?page=two",
        ] {
            assert_eq!(app.get(path).await.0, 200);
        }
        let url = format!("{}/s/soap", app.root);
        let body = "<Envelope><Body><zk8qw77xtq01><id>1</id></zk8qw77xtq01></Body></Envelope>";
        let request = app
            .client
            .post(url)
            .header("content-type", "text/xml")
            .body(body);
        assert_eq!(request.send().await.unwrap().status(), 200);
    }
    app.state.observation.automatic.settled().await;
    app.state.store.flush().await;
    let written = String::from_utf8_lossy(&all_bytes(&app.data_dir)).to_lowercase();
    assert!(!written.contains("zk8qw77xtq01"), "{written}");
    assert_hidden(&String::from_utf8_lossy(&all_bytes(&app.data_dir)));
    // Whoever Mr Page is, the page asked for tells the answers apart.
    let rules = app.state.store.snapshot().await.services[0].rules.clone();
    assert_eq!(
        rules
            .iter()
            .filter(|r| r.sub_path.as_deref() == Some("/list"))
            .count(),
        2
    );
}

/// Between two answers to the same thing, the longest body, whatever the headers.
#[tokio::test]
async fn the_answer_kept_is_the_longest_not_the_one_with_most_headers() {
    let (target, _running) = backend(answering(|parts, _| match parts.uri.query() {
        Some("email=a%40corp.fr") => ([("x-extra", "a-very-long-header")], "X").into_response(),
        _ => "long body".into_response(),
    }))
    .await;
    let app = App::proxying(&target).await;
    observe(&app, "automatic").await;
    for _ in 0..4 {
        app.get("/lookup?email=a%40corp.fr").await;
        app.get("/lookup?email=b%40corp.fr").await;
    }
    app.state.observation.automatic.settled().await;
    let rules = app.state.store.snapshot().await.services[0].rules.clone();
    let [rule] = rules.as_slice() else {
        panic!("{rules:?}")
    };
    assert!(json!(rule.response.body).to_string().contains("long body"));
}

/// Every set of conditions on three fields, in both orders: no rule stands before one whose requests it takes.
#[test]
fn a_rule_never_hides_one_that_asks_for_more() {
    const ASKED: [Option<fn() -> Operator>; 5] = [
        None,
        Some(|| Operator::Eq("a@b.fr".into())),
        Some(|| Operator::Eq("c@d.fr".into())),
        Some(|| Operator::Regex(personal::Kind::Email.pattern().unwrap().into())),
        Some(|| Operator::Exists),
    ];
    let rule = |number: usize| {
        let mut left = number;
        let mut all_of = Vec::new();
        for field in ["a", "b", "c"] {
            if let Some(operator) = ASKED[left % 5] {
                all_of.push(Condition {
                    source: ConditionSource::QueryParam(field.into()),
                    operator: operator(),
                });
            }
            left /= 5;
        }
        SuggestedRule {
            method: "GET".into(),
            sub_path: "/".into(),
            conditions: ConditionGroup {
                all_of,
                any_of: Vec::new(),
            },
            condition: None,
            echo: None,
            repeats: Vec::new(),
            list: None,
            script: None,
            script_texts: Vec::new(),
            sample_count: 1,
            response: crate::models::MockResponse {
                status: 200,
                headers: Vec::new(),
                body: Vec::new(),
                chaos: None,
                events: None,
                file: None,
                callbacks: Vec::new(),
            },
            redirected_to: Vec::new(),
        }
    };
    let takes = |one: &Operator, other: &Operator| match (one, other) {
        (Operator::Exists, _) | (Operator::Regex(_), Operator::Eq(_)) => true,
        _ => one == other,
    };
    let hides = |one: &SuggestedRule, other: &SuggestedRule| {
        one.conditions.all_of.iter().all(|c| {
            let same = |o: &&Condition| o.source == c.source;
            let asked = other.conditions.all_of.iter().find(same);
            asked.is_some_and(|o| takes(&c.operator, &o.operator))
        })
    };
    for backwards in [false, true] {
        let mut rules: Vec<SuggestedRule> = (0..125).map(rule).collect();
        if backwards {
            rules.reverse();
        }
        assert_eq!(merge(&mut rules), 0);
        assert_eq!(rules.len(), 125);
        for (at, first) in rules.iter().enumerate() {
            for later in &rules[at + 1..] {
                assert!(
                    !hides(first, later),
                    "{:?} hides {:?}",
                    first.conditions,
                    later.conditions
                );
            }
        }
    }
}

/// A call to a service, the answer it got, and how many times it was made.
#[derive(Clone, Debug)]
struct Call {
    method: &'static str,
    path: String,
    query: Option<&'static str>,
    body: String,
    content_type: Option<&'static str>,
    operation: Option<&'static str>,
    answer: &'static str,
    times: usize,
}

/// What tells the calls of a drawn service apart, beside their path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Beside {
    Nothing,
    Query,
    Json,
    Operation,
    Method,
}

impl Call {
    fn new(told: Beside, path: &str, said: &'static str, answer: &'static str) -> Self {
        let mut call = Self {
            method: "GET",
            path: path.into(),
            query: None,
            body: String::new(),
            content_type: None,
            operation: None,
            answer,
            times: 3,
        };
        match told {
            Beside::Nothing => {}
            Beside::Query => call.query = Some(said),
            Beside::Json => {
                call.method = "POST";
                call.content_type = Some("application/json");
                call.body = json!({ "kind": said }).to_string();
            }
            Beside::Operation if said.is_empty() => call.method = "POST",
            Beside::Operation => {
                call.method = "POST";
                call.content_type = Some("text/xml");
                call.operation = Some(said);
                call.body =
                    format!("<Envelope><Body><{said}><id>7</id></{said}></Body></Envelope>");
            }
            Beside::Method => call.method = said,
        }
        call
    }

    /// Mr Dupontel is known by a parameter of every call.
    fn query(&self) -> HashMap<String, String> {
        let asked = [("lastName", Some("Dupontel")), ("view", self.query)];
        let asked = asked
            .into_iter()
            .filter_map(|(name, v)| Some((name.into(), v?.into())));
        asked.collect()
    }

    fn observed(&self) -> (ObservationKey, Vec<ObservedExchange>) {
        let key = ObservationKey {
            group_name: None,
            service_name: "s".into(),
            method: self.method.into(),
            sub_path: self.path.clone(),
            operation: self.operation.map(str::to_string),
        };
        let exchange = ObservedExchange::new(
            self.query(),
            HashMap::new(),
            self.body.as_bytes(),
            self.content_type.map(str::to_string),
            200,
            HashMap::new(),
            self.answer.as_bytes(),
            Some("text/plain".into()),
        );
        (key, vec![exchange; self.times])
    }

    fn is_answered_right(&self, rules: &[crate::models::Rule]) -> bool {
        let request = crate::engine::RequestData {
            tables: Default::default(),
            state: None,
            query_params: self.query(),
            headers: HashMap::new(),
            body: self.body.clone().into_bytes(),
            content_type: self.content_type.map(str::to_string),
            path_params: HashMap::new(),
            method: self.method.into(),
            remaining_path: self.path.clone(),
        };
        let first = crate::engine::MatchEngine::first_match(rules, &request);
        first.is_some_and(|(rule, _)| {
            matches!(rule.response.body.as_slice(), [BodyFragment::Literal { value }] if *value == self.answer)
        })
    }
}

/// The calls, by the endpoint they were made to.
fn observed(calls: &[Call]) -> Vec<(ObservationKey, Vec<ObservedExchange>)> {
    let mut endpoints: Vec<(ObservationKey, Vec<ObservedExchange>)> = Vec::new();
    for (key, exchanges) in calls.iter().map(Call::observed) {
        match endpoints.iter_mut().find(|(known, _)| *known == key) {
            Some((_, all)) => all.extend(exchanges),
            None => endpoints.push((key, exchanges)),
        }
    }
    endpoints
}

/// The routes suggested, in the order they are given.
fn suggested(calls: &[Call], seeds: &Seeds) -> Vec<EndpointSuggestion> {
    suggestions_of(calls, calls, seeds)
}

/// The routes suggested by some calls, put in order by others.
fn suggestions_of(calls: &[Call], ordered_by: &[Call], seeds: &Seeds) -> Vec<EndpointSuggestion> {
    let endpoints = observed(calls);
    let cleaner = Cleaner::new(&endpoints, seeds);
    let mut suggestions = crate::server::suggestion::suggest_to_clean(&endpoints, &cleaner);
    clean_all(&cleaner, &mut suggestions, &observed(ordered_by));
    suggestions
}

fn answered_right(suggestions: &[&EndpointSuggestion], calls: &[Call]) -> usize {
    let rules = suggestions.iter().flat_map(|s| rules_of(&s.outcome));
    let rules: Vec<_> = rules.map(crate::server::automatic::to_rule).collect();
    let right = calls.iter().filter(|call| call.is_answered_right(&rules));
    right.map(|call| call.times).sum()
}

#[test]
fn a_route_of_anybody_leaves_the_others_their_calls() {
    use Beside::{Json, Operation, Query};
    let seeds = Seeds::drawn();
    let services = [
        vec![
            Call::new(Operation, "/ws/Dupontel", "", "client"),
            Call::new(Operation, "/ws/orders", "GetOrder", "order"),
            Call::new(Operation, "/ws/orders", "SetOrder", "set"),
        ],
        vec![
            Call::new(Json, "/customers/Dupontel", "full", "card"),
            Call::new(Json, "/customers/Dupontel", "short", "line"),
            Call::new(Json, "/customers/search", "full", "found"),
        ],
        vec![
            Call::new(Query, "/customers/Dupontel", "full", "card"),
            Call::new(Query, "/customers/Dupontel", "short", "line"),
            Call::new(Query, "/customers/search", "full", "found"),
        ],
    ];
    for calls in services {
        let suggestions = suggested(&calls, &seeds);
        let routes: Vec<_> = suggestions.iter().collect();
        assert_eq!(answered_right(&routes, &calls), 9, "{calls:?}");
    }
}

/// The operations of a path never take each other's calls: however many there are, each is answered as if it were alone.
#[test]
fn the_operations_of_a_path_are_no_rivals() {
    crate::test_seed::draw_from(0x726f_7574_6573_0003);
    let seeds = Seeds::drawn();
    for count in [2_u8, 40, 40, 40] {
        let by_operation: Vec<Vec<Call>> = (0..count)
            .map(|i| {
                let [tens, units] = [i / 26, i % 26].map(|d| char::from(b'a' + d));
                let operation: &'static str = format!("Op{tens}{units}").leak();
                let calls = ["/31", "/Dupontel", "/zeta"].map(|path| {
                    let answer = ["A", "B", "C", "D", "E"][fastrand::usize(..5)];
                    let mut call = Call::new(Beside::Operation, path, operation, answer);
                    call.times = fastrand::usize(1..9);
                    call
                });
                calls.to_vec()
            })
            .collect();
        let right = |calls: &[Call]| {
            let suggestions = suggested(calls, &seeds);
            answered_right(&suggestions.iter().collect::<Vec<_>>(), calls)
        };
        let alone: usize = by_operation.iter().map(|calls| right(calls)).sum();
        assert_eq!(right(&by_operation.concat()), alone, "{count}");
    }
}

/// The routes of drawn calls, put in every order there is: the one they are given has as many of these calls
/// answered by their own route, or nearly. When three routes or more take calls of each other, another order may answer more: in at most
/// 2 % of the services. It never answers fewer than the order that reads the conditions alone (a literal segment, a
/// value, a shape, anything).
///
/// What this does not see: more than six routes, calls that were not observed, and the answers lost when
/// two paths became one route (`EndpointSuggestion::merged`).
#[test]
fn no_other_order_of_the_routes_answers_more_of_the_calls() {
    const SEGMENTS: [&str; 10] = [
        "1",
        "2",
        "31",
        "0671829314",
        "list",
        "open",
        "zeta",
        "Dupontel",
        "a@corp.fr",
        "b@corp.fr",
    ];
    const ANSWERS: [&str; 5] = ["A", "B", "C", "D", "E"];
    const KINDS: [(Beside, [&str; 4]); 5] = [
        (Beside::Nothing, [""; 4]),
        (Beside::Query, ["a", "b", "c", "x@corp.fr"]),
        (Beside::Json, ["a", "b", "c", "x@corp.fr"]),
        (Beside::Operation, ["GetOrder", "SetOrder", "", ""]),
        (Beside::Method, ["GET", "PUT", "DELETE", "GET"]),
    ];
    crate::test_seed::draw_from(0x726f_7574_6573_0002);
    let seeds = Seeds::drawn();
    let (mut services, mut helped_in_all, mut worse_in_all) = (0, 0, Vec::new());
    for (kind, said) in KINDS {
        let (mut judged, mut contested, mut helped, mut worse) = (0, 0, 0, Vec::new());
        for case in 0..160 {
            let depth = fastrand::usize(1..=3);
            let told_by = fastrand::usize(0..=depth + 1);
            let salt = fastrand::usize(..97);
            let mut calls: Vec<Call> = Vec::new();
            for _ in 0..fastrand::usize(3..14) {
                let drawn: Vec<usize> = (0..depth)
                    .map(|_| fastrand::usize(..SEGMENTS.len()))
                    .collect();
                let path: String = drawn.iter().map(|s| format!("/{}", SEGMENTS[*s])).collect();
                let one = fastrand::usize(..said.len());
                // By one segment, by what is said beside the path, or by the words of them all.
                let told = match told_by {
                    by if by < depth => drawn[by],
                    by if by == depth => one,
                    _ => drawn.iter().map(|s| s.saturating_sub(3)).sum::<usize>() + one,
                };
                let mut call = Call::new(kind, &path, said[one], ANSWERS[(told * 31 + salt) % 5]);
                call.times = fastrand::usize(3..6);
                let same = |known: &Call| {
                    (known.method, &known.path, known.query, &known.body)
                        == (call.method, &call.path, call.query, &call.body)
                };
                if !calls.iter().any(same) {
                    calls.push(call);
                }
            }
            let suggestions = suggested(&calls, &seeds);
            if !(2..=6).contains(&suggestions.len()) {
                continue;
            }
            judged += 1;
            // The answer of its own route: two people on one route leave one, and another route would only give the lost
            // one by luck.
            let every_call = calls.clone();
            calls.retain_mut(|call| {
                let own = suggestions.iter().find(|s| {
                    s.method == call.method
                        && s.every_path.contains(&call.path)
                        && (s.operation.is_none() || s.operation.as_deref() == call.operation)
                });
                let answers = ANSWERS.iter().filter(|answer| {
                    let call = Call {
                        answer,
                        ..call.clone()
                    };
                    own.is_some_and(|own| answered_right(&[own], &[call]) > 0)
                });
                let answers: Vec<_> = answers.copied().collect();
                answers
                    .first()
                    .inspect(|answer| call.answer = answer)
                    .is_some()
            });
            let given: Vec<&EndpointSuggestion> = suggestions.iter().collect();
            let right = answered_right(&given, &calls);
            // Without the calls, what the conditions say is all there is.
            let by_conditions = suggestions_of(&every_call, &[], &seeds);
            let by_conditions = answered_right(&by_conditions.iter().collect::<Vec<_>>(), &calls);
            assert!(
                right >= by_conditions,
                "{kind:?} {case}: {right} of {by_conditions} in {calls:?}"
            );
            helped += usize::from(right > by_conditions);
            // Every order of them (Heap).
            let (mut order, mut turns, mut at) = (given.clone(), vec![0; given.len()], 1);
            let (mut best, mut least, mut found) = (right, right, given.clone());
            while at < order.len() {
                if turns[at] == at {
                    turns[at] = 0;
                    at += 1;
                    continue;
                }
                order.swap(if at % 2 == 0 { 0 } else { turns[at] }, at);
                turns[at] += 1;
                at = 1;
                let there = answered_right(&order, &calls);
                least = least.min(there);
                if there > best {
                    (best, found) = (there, order.clone());
                }
            }
            contested += usize::from(least < best);
            if right < best {
                let paths = |routes: &[&EndpointSuggestion]| -> Vec<String> {
                    let written = |s: &&EndpointSuggestion| match &s.operation {
                        Some(operation) => format!("{} {operation}", s.sub_path),
                        None => s.sub_path.clone(),
                    };
                    routes.iter().map(written).collect()
                };
                let (given, found) = (paths(&given), paths(&found));
                worse.push(format!(
                    "{case}: {right} of {best} of {calls:?}\n  {given:?}\n  {found:?}"
                ));
            }
        }
        assert!(
            judged > 60 && contested > 25,
            "{kind:?} {judged} {contested}"
        );
        services += judged;
        helped_in_all += helped;
        worse_in_all.extend(worse);
    }
    assert!(helped_in_all > 20, "{helped_in_all}");
    assert!(
        worse_in_all.len() * 100 <= services * 2,
        "{} of {services}\n{}",
        worse_in_all.len(),
        worse_in_all.join("\n")
    );
}

/// Of a route with many rules, a part of the calls is asked: each stands for as many as there are, or the order would be
/// changed for the calls of a route that has fewer.
#[test]
fn a_call_asked_stands_for_those_that_are_not() {
    // One path, and a rule for each of its calls, then one for any call when `any`.
    let route = |sub_path: &str, path: &str, kinds: std::ops::Range<usize>, any: bool| {
        let call = Call::new(Beside::Nothing, path, "", "");
        let mut found = suggested(std::slice::from_ref(&call), &Seeds::drawn()).remove(0);
        let Suggestion::Unconditional { rule } = found.outcome else {
            panic!("{found:?}");
        };
        let of_kind = |kind: Option<usize>| {
            let mut rule = (*rule).clone();
            rule.sub_path = sub_path.into();
            let condition = kind.map(|kind| Condition {
                source: ConditionSource::QueryParam("view".into()),
                operator: Operator::Eq(format!("k{kind}")),
            });
            rule.conditions.all_of = condition.into_iter().collect();
            rule.response.body = vec![BodyFragment::Literal {
                value: sub_path.into(),
            }];
            rule
        };
        let rules = kinds.clone().map(Some).chain(any.then_some(None));
        found.outcome = Suggestion::Rules {
            rules: rules.map(of_kind).collect(),
        };
        found.sub_path = sub_path.into();
        found.every_path = vec![path.into()];
        let (key, exchanges) = call.observed();
        let calls = kinds.map(|kind| {
            let mut exchange = exchanges[0].clone();
            exchange.request_query_params = HashMap::from([("view".into(), format!("k{kind}"))]);
            exchange
        });
        (found, (key, calls.collect::<Vec<_>>()))
    };
    let (mut routes, endpoints): (Vec<_>, Vec<_>) = [
        route("/list/{b}/{y}", "/list/open/1", 0..199, true),
        route("/{a}/open/{x}", "/list/open/2", 1000..1120, true),
        // Asked of the calls of the first one, which it never answers.
        route("/{p}/{q}/1", "/other/thing/1", 2000..2285, false),
    ]
    .into_iter()
    .unzip();
    order::put_in_order(&mut routes, &endpoints);
    assert_eq!(routes[0].sub_path, "/list/{b}/{y}");
}
