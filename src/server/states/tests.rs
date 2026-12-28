// The states of a service, judged three ways: by a model that reads the table of the module from the whole history of
// the calls, on drawn rules and calls; by requests that come together; and through the real router, with the cases a
// tester meets: a build polled until it is finished, a "last build" that changes after a replay, a stream cut once.
//
// What this does not see: the rules of a Kafka message, which know no state (`messaging::matcher`), and the time between
// the choice of a rule and the end of its answer: the state moves when the rule is taken.
use super::*;
use crate::models::{MockConfig, RuleState};
use crate::server::test_support::{auth_disabled, mock_service, serve, temp_data_dir, test_state};
use proptest::prelude::*;
use serde_json::{Value, json};

fn rule(name: &str, path: &str, state: Value) -> Rule {
    serde_json::from_value(json!({
        "name": name, "method": "GET", "sub_path": path, "action": "mock", "script": null, "state": state,
        "conditions": {"all_of": [], "any_of": []},
        "response": {"status": 200, "headers": [], "body": [{"type": "Literal", "value": name}]}
    }))
    .unwrap()
}

fn service(rules: Vec<Rule>) -> Service {
    Service {
        rules,
        ..mock_service("builds", "")
    }
}

fn call(path: &str) -> RequestData {
    RequestData {
        tables: Default::default(),
        query_params: HashMap::new(),
        headers: HashMap::new(),
        body: Vec::new(),
        content_type: None,
        path_params: HashMap::new(),
        method: "GET".into(),
        remaining_path: path.into(),
        state: None,
    }
}

fn take<'a>(
    states: &ServiceStates,
    service: &'a Service,
    request: &RequestData,
) -> (String, Option<&'a Rule>) {
    let may_answer = may_answer(&service.rules, request);
    let (state, chosen) = states.choose(service, may_answer, |_| true);
    (state, chosen.map(|(rule, _)| rule))
}

#[derive(Debug, Clone)]
enum Step {
    Call(&'static str),
    Set(&'static str),
}

const STATES: [&str; 3] = [START, "a", "b"];

/// What the table says, from the whole history: the state is the last one entered, and a rule counts its answers from
/// there.
struct Model<'a> {
    rules: &'a [Rule],
    entered: Vec<String>,
    since: Vec<Vec<String>>,
}

impl Model<'_> {
    fn enter(&mut self, name: &str) {
        self.entered.push(name.to_string());
        self.since.push(Vec::new());
    }

    /// The state the call finds, and the rule that answers it.
    fn call(&mut self, path: &str) -> (String, Option<String>) {
        let state = self.entered.last().unwrap().clone();
        let answers = |rule: &&Rule| {
            let said = rule.state.clone().unwrap_or_default();
            rule.sub_path.as_deref() == Some(path)
                && said.only_in.is_none_or(|only_in| only_in == state)
        };
        let Some(rule) = self.rules.iter().find(answers) else {
            return (state, None);
        };
        let since = self.since.last_mut().unwrap();
        since.push(rule.name.clone());
        let given = since.iter().filter(|name| **name == rule.name).count();
        if let Some(RuleState {
            go_to: Some(to),
            after,
            ..
        }) = &rule.state
            && given == after.unwrap_or(1) as usize
        {
            self.enter(to);
        }
        (state, Some(rule.name.clone()))
    }
}

fn arb_rules() -> impl Strategy<Value = Vec<Rule>> {
    let state = || prop::option::of(prop::sample::select(STATES.to_vec()));
    let one = (
        prop::sample::select(vec!["/x", "/y"]),
        state(),
        state(),
        prop::option::of(1_u32..4),
    );
    prop::collection::vec(one, 1..7).prop_map(|drawn| {
        let rules = drawn.into_iter().enumerate();
        rules
            .map(|(i, (path, only_in, go_to, after))| {
                let after = go_to.and(after);
                let mut state = json!({});
                for (key, value) in [
                    ("only_in", json!(only_in)),
                    ("go_to", json!(go_to)),
                    ("after", json!(after)),
                ] {
                    if !value.is_null() {
                        state[key] = value;
                    }
                }
                rule(&format!("r{i}"), path, state)
            })
            .collect()
    })
}

fn arb_steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        9 => prop::sample::select(vec!["/x", "/y"]).prop_map(Step::Call),
        1 => prop::sample::select(STATES.to_vec()).prop_map(Step::Set),
    ];
    prop::collection::vec(step, 1..30)
}

proptest! {
    #![proptest_config(crate::test_seed::config(1024, 0x7374_6174_6573_0001))]

    #[test]
    fn each_call_is_answered_as_the_table_says(rules in arb_rules(), steps in arb_steps()) {
        let service = service(rules);
        let states = ServiceStates::default();
        let mut model = Model { rules: &service.rules, entered: vec![START.into()], since: vec![vec![]] };
        for (at, step) in steps.iter().enumerate() {
            match step {
                Step::Set(name) => {
                    states.set(&service, name);
                    model.enter(name);
                }
                Step::Call(path) => {
                    let mut request = call(path);
                    let (state, rule) = take(&states, &service, &request);
                    // The rule tester and the log ask the engine for the rule, with the state found.
                    request.state = Some(state.clone());
                    let of_the_engine = MatchEngine::first_match(&service.rules, &request);
                    prop_assert_eq!(rule, of_the_engine.map(|(rule, _)| rule));
                    let found = (state, rule.map(|rule| rule.name.clone()));
                    prop_assert_eq!(found, model.call(path), "step {} of {:?}", at, steps);
                }
            }
            prop_assert_eq!(&states.current(&service), model.entered.last().unwrap());
        }
    }
}

/// A rule that leaves a state after n answers gives n of them, whoever asks at the same time.
#[test]
fn requests_that_come_together_get_no_answer_too_many() {
    let service = service(vec![
        rule(
            "running",
            "/",
            json!({"only_in": "start", "go_to": "done", "after": 5}),
        ),
        rule("done", "/", json!({"only_in": "done"})),
    ]);
    for _ in 0..50 {
        let states = ServiceStates::default();
        let start = std::sync::Barrier::new(8);
        let running: usize = std::thread::scope(|scope| {
            let asks = || {
                start.wait();
                let answered = (0..4).map(|_| {
                    let taken = take(&states, &service, &call("/")).1.unwrap();
                    usize::from(taken.name == "running")
                });
                answered.sum::<usize>()
            };
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(asks)).collect();
            threads.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert_eq!(running, 5);
    }
}

struct App {
    client: reqwest::Client,
    base: String,
}

impl App {
    async fn with(rules: Vec<Rule>) -> Self {
        let data = temp_data_dir("states");
        let config = MockConfig {
            services: vec![service(rules), mock_service("other", "")],
            groups: vec![],
        };
        let state = test_state(&data, config, auth_disabled()).await;
        Self {
            base: serve(crate::server::build_router(state, &data)).await,
            client: reqwest::Client::new(),
        }
    }

    async fn get(&self, path: &str) -> String {
        let url = format!("{}/builds{path}", self.base);
        let response = self.client.get(url).send().await.unwrap();
        // A stream that is cut fails to be read to its end.
        response.text().await.unwrap_or_else(|_| "cut".into())
    }

    async fn api(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let url = format!("{}/api{path}", self.base);
        let mut request = self.client.request(method.parse().unwrap(), url);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        (status, response.json().await.unwrap_or(Value::Null))
    }

    async fn state(&self) -> String {
        let (_, said) = self.api("GET", "/services/builds/state", None).await;
        said["state"].as_str().unwrap().to_string()
    }
}

/// Everything a pipeline of builds does, with no call to the management API between the calls.
#[tokio::test]
async fn a_build_runs_then_ends_and_a_stream_is_cut_once() {
    let mut cut = rule(
        "cut",
        "/log",
        json!({"only_in": "finished", "go_to": "read"}),
    );
    let mut whole = rule("whole", "/log", json!({"only_in": "read"}));
    for (rule, cut_at) in [(&mut cut, Some(1)), (&mut whole, None)] {
        rule.response.events = Some(
            serde_json::from_value(json!({
                "events": [{"data": "one"}, {"data": "two"}], "cut_at": cut_at
            }))
            .unwrap(),
        );
    }
    let mut last = rule("last", "/last", json!({}));
    last.state = None;
    last.response.body = serde_json::from_value(json!([
        {"type": "Template", "template": "{{state}}"}
    ]))
    .unwrap();
    let app = App::with(vec![
        rule(
            "in progress",
            "/build",
            json!({"only_in": "start", "go_to": "finished", "after": 2}),
        ),
        rule("finished", "/build", json!({"only_in": "finished"})),
        rule("replayed", "/replay", json!({"go_to": "replayed"})),
        cut,
        whole,
        last,
    ])
    .await;
    for _ in 0..2 {
        assert_eq!(app.get("/last").await, "start");
        assert_eq!(app.get("/build").await, "in progress");
        assert_eq!(app.get("/build").await, "in progress");
        assert_eq!(app.get("/build").await, "finished");
        assert_eq!(app.get("/last").await, "finished");
        let first = app.get("/log").await;
        assert!(!first.contains("two"), "{first}");
        let second = app.get("/log").await;
        assert!(second.contains("one") && second.contains("two"), "{second}");
        assert_eq!(app.get("/replay").await, "replayed");
        assert_eq!(app.get("/last").await, "replayed");
        let (status, said) = app
            .api(
                "PUT",
                "/services/builds/state",
                Some(json!({"state": "start"})),
            )
            .await;
        assert_eq!(status, 200);
        assert_eq!(
            said["known"],
            json!(["start", "finished", "replayed", "read"])
        );
    }
    // The log says the state each call found.
    let (_, entries) = app.api("GET", "/logs?limit=3", None).await;
    let found: Vec<&Value> = entries
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["captured"]["state"])
        .collect();
    assert_eq!(found, [&json!("replayed"), &json!("read"), &json!("read")]);
}

/// A change of the service puts it back to its start, a change of another one does not.
#[tokio::test]
async fn a_changed_service_starts_again() {
    let app = App::with(vec![rule("r", "/", json!({"go_to": "moved"}))]).await;
    let (_, service) = app.api("GET", "/services/builds", None).await;
    let (_, other) = app.api("GET", "/services/other", None).await;
    let change = |mut service: Value, field: &str, value: Value| {
        service[field] = value;
        service
    };
    for (path, body, state) in [
        (
            "/services/other",
            change(other, "fake_data_locale", json!("fr-FR")),
            "moved",
        ),
        ("/services/builds", service.clone(), "moved"),
        (
            "/services/builds",
            change(service, "fake_data_locale", json!("fr-FR")),
            "start",
        ),
    ] {
        app.get("/").await;
        assert_eq!(app.state().await, "moved");
        assert!(app.api("PUT", path, Some(body)).await.0 < 300, "{path}");
        assert_eq!(app.state().await, state, "{path}");
    }
    // Gone, then created again under the same name.
    app.get("/").await;
    let (_, service) = app.api("GET", "/services/builds", None).await;
    assert!(app.api("DELETE", "/services/builds", None).await.0 < 300);
    assert!(app.api("POST", "/services", Some(service)).await.0 < 300);
    assert_eq!(app.state().await, "start");
}

#[tokio::test]
async fn a_name_that_is_no_state_is_refused() {
    let app = App::with(vec![rule("r", "/", json!({"go_to": "moved"}))]).await;
    let long = "x".repeat(65);
    for name in ["", " ", " a", "a ", "a\nb", &long] {
        let body = json!({"state": name});
        let (status, _) = app.api("PUT", "/services/builds/state", Some(body)).await;
        assert_eq!(status, 400, "{name:?}");
        for said in [json!({"only_in": name}), json!({"go_to": name})] {
            let mut service = serde_json::to_value(service(vec![rule("r", "/", said)])).unwrap();
            service["name"] = json!("new");
            let (status, _) = app.api("POST", "/services", Some(service)).await;
            assert_eq!(status, 400, "{name:?}");
        }
    }
    for after in [json!({"after": 2}), json!({"go_to": "a", "after": 0})] {
        let mut service = serde_json::to_value(service(vec![rule("r", "/", after)])).unwrap();
        service["name"] = json!("new");
        assert_eq!(app.api("POST", "/services", Some(service)).await.0, 400);
    }
    assert_eq!(app.state().await, "start");
}

/// The body of a call comes while its service is changed: the rules it is answered by are no longer those of the service.
#[tokio::test]
async fn a_call_read_before_a_change_moves_nothing_after_it() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut old = rule("old", "/", json!({"go_to": "gone"}));
    old.method = "POST".into();
    let app = App::with(vec![old]).await;
    let host = app.base.trim_start_matches("http://").to_string();
    let mut socket = tokio::net::TcpStream::connect(&host).await.unwrap();
    let head = format!(
        "POST /builds/ HTTP/1.1\r\nhost: {host}\r\nexpect: 100-continue\r\ncontent-length: 2\r\n\
        connection: close\r\n\r\n"
    );
    socket.write_all(head.as_bytes()).await.unwrap();
    // The server asks for the body once the service of the call is known.
    let mut asked = [0; 25];
    socket.read_exact(&mut asked).await.unwrap();
    assert!(asked.starts_with(b"HTTP/1.1 100 Continue"));
    let (_, mut service) = app.api("GET", "/services/builds", None).await;
    service["rules"] = json!([rule("new", "/", json!({"only_in": "start"}))]);
    let (status, _) = app.api("PUT", "/services/builds", Some(service)).await;
    assert!(status < 300);
    socket.write_all(b"ab").await.unwrap();
    let mut said = String::new();
    socket.read_to_string(&mut said).await.unwrap();
    assert!(said.ends_with("old"), "{said}");
    assert_eq!(app.state().await, "start");
    assert_eq!(app.get("/").await, "new");
}

/// The tester renders the state the request found, not the one a service starts in.
#[tokio::test]
async fn the_rule_tester_writes_the_state_of_the_request() {
    let app = App::with(vec![]).await;
    let draft = json!({
        "method": "GET", "sub_path": null, "conditions": {"all_of": [], "any_of": []},
        "state": {"only_in": "finished"},
        "response_headers": [{"name": "X-State", "value": "{{state}}"}],
        "request": {"method": "GET", "remaining_path": "/", "state": "finished"}
    });
    let (status, said) = app.api("POST", "/rule-test", Some(draft)).await;
    assert_eq!((status, &said["overall_matched"]), (200, &json!(true)));
    assert_eq!(said["response_headers"][0]["value"], "finished", "{said}");
}
