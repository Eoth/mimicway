// What automatic observation creates and saves, judged from outside: a real directory and a real SOAP backend on this
// machine, Mimicway's real router in front, and an application that follows the addresses it is given. The verdict
// comes from the backends: each counts the requests it gets, and the rules saved are replayed, the chain mocked, against
// what the backends answered through Mimicway in the run that was observed.
//
// What it does not see: TLS, HTTP/2, a backend slower than the application (the services are created before the
// response goes, whatever the backend's pace), a configuration changed by a user while a relay creates its services
// (the checks under the store's lock are read in the code, and `follow` is judged in `observation.rs`).
use super::*;
use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};
use axum::extract::{Path, Query};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A directory that answers `GET /lookup?name=X` with the address of the service `X` on `soap`, for the names it knows,
/// and counts what it is asked.
fn directory(
    soap: String,
    names: &'static [&'static str],
    asked: Arc<AtomicUsize>,
) -> axum::Router {
    axum::Router::new().route(
        "/lookup",
        axum::routing::get(move |Query(query): Query<HashMap<String, String>>| {
            let soap = soap.clone();
            asked.fetch_add(1, Ordering::SeqCst);
            async move {
                let name = query.get("name").cloned().unwrap_or_default();
                if names.contains(&name.as_str()) {
                    (
                        StatusCode::OK,
                        [("content-type", "text/xml")],
                        format!("<lookup><url>{soap}/ws/{name}</url></lookup>"),
                    )
                } else {
                    (
                        StatusCode::NOT_FOUND,
                        [("content-type", "text/xml")],
                        "<error>unknown</error>".to_string(),
                    )
                }
            }
        }),
    )
}

/// The value of the first element `tag` of `xml`, `""` without one.
fn element<'a>(xml: &'a str, tag: &str) -> &'a str {
    let open = format!("<{tag}>");
    let Some(start) = xml.find(&open).map(|i| i + open.len()) else {
        return "";
    };
    xml[start..]
        .find(&format!("</{tag}>"))
        .map_or("", |end| &xml[start..start + end])
}

/// A SOAP backend with two services, `/ws/Orders` (`GetOrder` by id, `ListOrders`) and `/ws/Stock` (`GetStock` by
/// item), which counts what it is asked.
fn soap(asked: Arc<AtomicUsize>) -> axum::Router {
    axum::Router::new().route(
        "/ws/{service}",
        axum::routing::post(move |Path(service): Path<String>, body: String| {
            asked.fetch_add(1, Ordering::SeqCst);
            async move {
                let answer = match (service.as_str(), element(&body, "Body")) {
                    ("Orders", b) if b.contains("<GetOrder>") => {
                        let status = match element(b, "id") {
                            "1" => "shipped",
                            "2" => "pending",
                            _ => "unknown",
                        };
                        format!("<GetOrderResponse><status>{status}</status></GetOrderResponse>")
                    }
                    ("Orders", b) if b.contains("<ListOrders") => {
                        "<ListOrdersResponse><id>1</id><id>2</id></ListOrdersResponse>".to_string()
                    }
                    ("Stock", b) if b.contains("<GetStock>") => {
                        let count = if element(b, "item") == "A" { 5 } else { 0 };
                        format!("<GetStockResponse><count>{count}</count></GetStockResponse>")
                    }
                    _ => return (StatusCode::INTERNAL_SERVER_ERROR, String::new()),
                };
                (
                    StatusCode::OK,
                    format!("<Envelope><Body>{answer}</Body></Envelope>"),
                )
            }
        }),
    )
}

fn envelope(operation: &str, inner: &str) -> String {
    format!("<Envelope><Body><{operation}>{inner}</{operation}></Body></Envelope>")
}

struct Chain {
    root: String,
    client: reqwest::Client,
    state: AppState,
    soap: String,
    directory_asked: Arc<AtomicUsize>,
    soap_asked: Arc<AtomicUsize>,
}

impl Chain {
    async fn start(names: &'static [&'static str]) -> Self {
        let soap_asked = Arc::new(AtomicUsize::new(0));
        let directory_asked = Arc::new(AtomicUsize::new(0));
        let soap = serve(super::tests::soap(soap_asked.clone())).await;
        let directory = serve(directory(soap.clone(), names, directory_asked.clone())).await;
        let config = serde_json::from_value(json!({
            "services": [{
                "name": "directory", "listen_path": "", "real_target_url": directory, "is_mocked": false,
                "rewrite_directory_urls": false, "group_name": "Team", "wsdl_mode": "auto", "rules": []
            }],
            "groups": [{"name": "Team", "code": "team1"}]
        }))
        .unwrap();
        let data_dir = temp_data_dir("automatic");
        let state = test_state(&data_dir, config, auth_disabled()).await;
        let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
        Self {
            root,
            client: reqwest::Client::new(),
            state,
            soap,
            directory_asked,
            soap_asked,
        }
    }

    async fn api(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Value {
        let mut request = self
            .client
            .request(method, format!("{}/api{path}", self.root));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let resp = request.send().await.unwrap();
        assert!(resp.status().is_success(), "{path}: {}", resp.status());
        resp.json().await.unwrap_or(Value::Null)
    }

    async fn observe_automatic(&self) {
        self.api(
            reqwest::Method::POST,
            "/groups/Team/services/directory/observe",
            Some(json!({"mode": "automatic"})),
        )
        .await;
    }

    async fn config(&self) -> Arc<MockConfig> {
        self.state.store.snapshot().await
    }

    /// One run of the application: for each name, the directory's answer, then the operations of the service it names,
    /// called at the address the directory gave. Returns every answer, in order (status and body), and the addresses.
    async fn run(&self, names: &[&str]) -> (Vec<(u16, String)>, Vec<String>) {
        let mut answers = Vec::new();
        let mut addresses = Vec::new();
        for name in names {
            let resp = self
                .client
                .get(format!("{}/team1/directory/lookup?name={name}", self.root))
                .send()
                .await
                .unwrap();
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap();
            let address = element(&body, "url").to_string();
            answers.push((status, body));
            let calls: Vec<String> = match *name {
                "Orders" => vec![
                    envelope("GetOrder", "<id>1</id>"),
                    envelope("GetOrder", "<id>2</id>"),
                    envelope("ListOrders", ""),
                ],
                _ => vec![
                    envelope("GetStock", "<item>A</item>"),
                    envelope("GetStock", "<item>B</item>"),
                ],
            };
            for call in calls {
                let resp = self
                    .client
                    .post(&address)
                    .header("content-type", "text/xml")
                    .body(call)
                    .send()
                    .await
                    .unwrap();
                answers.push((resp.status().as_u16(), resp.text().await.unwrap()));
            }
            addresses.push(address);
        }
        (answers, addresses)
    }

    async fn status(&self) -> Vec<Value> {
        let status = self
            .api(reqwest::Method::GET, "/observation/status", None)
            .await;
        status.as_array().unwrap().clone()
    }
}

const NAMES: &[&str] = &["Orders", "Stock", "Orders", "Stock", "Orders", "Stock"];

#[tokio::test]
async fn one_run_through_a_directory_in_automatic_mode_leaves_a_chain_that_answers_mocked_with_the_network_cut()
 {
    let chain = Chain::start(&["Orders", "Stock"]).await;
    chain.observe_automatic().await;
    let (first, addresses) = chain.run(NAMES).await;
    chain.state.observation.automatic.settled().await;

    // The application came through Mimicway for every step, the directory still the real one.
    for address in &addresses {
        assert!(
            address.starts_with(&format!("{}/team1/", chain.root)),
            "{address}"
        );
    }
    assert_eq!(chain.directory_asked.load(Ordering::SeqCst), NAMES.len());
    assert_eq!(chain.soap_asked.load(Ordering::SeqCst), 15);

    // One proxy service per address, in the directory's group, marked, unchanged, and observed in automatic mode.
    let config = chain.config().await;
    let root = ObservationRef {
        name: "directory".into(),
        group_name: Some("Team".into()),
    };
    let mut created: Vec<(&str, &str)> = created_by(&config, &root)
        .map(|s| (s.name.as_str(), s.real_target_url.as_str()))
        .collect();
    created.sort();
    let orders = format!("{}/ws/Orders", chain.soap);
    let stock = format!("{}/ws/Stock", chain.soap);
    assert_eq!(
        created,
        vec![("Orders", orders.as_str()), ("Stock", stock.as_str())]
    );
    for service in created_by(&config, &root) {
        assert!(intact_service(service), "{}", service.name);
        assert!(!service.is_mocked);
        assert_eq!(service.group_name.as_deref(), Some("Team"));
    }
    let status = chain.status().await;
    for name in ["directory", "Orders", "Stock"] {
        let entry = status
            .iter()
            .find(|e| e["service_name"] == name)
            .unwrap_or_else(|| panic!("{name} is observed"));
        assert_eq!(entry["mode"], "automatic", "{name}");
        assert_eq!(
            entry["automatic"]["root"],
            json!({"name": "directory", "group_name": "Team"})
        );
        assert_eq!(entry["automatic"]["services_created"], 2);
    }
    // The directory repeats the name inside the address: its rules answer each name seen, said in the status.
    let directory = status
        .iter()
        .find(|e| e["service_name"] == "directory")
        .unwrap();
    assert_eq!(
        directory["automatic"]["per_value_routes"],
        json!(["GET /lookup"])
    );

    // Rules for the directory and for every operation called, every one marked and unchanged.
    let rules_of = |name: &str| -> Vec<Rule> {
        config
            .services
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .rules
            .clone()
    };
    let counts: Vec<usize> = ["directory", "Orders", "Stock"]
        .iter()
        .map(|n| rules_of(n).len())
        .collect();
    assert_eq!(counts, vec![2, 3, 2]);
    for name in ["directory", "Orders", "Stock"] {
        for rule in rules_of(name) {
            assert!(intact_rule(&rule), "{name}: {}", rule.name);
        }
    }

    // One click per service mocks the chain; the backends are asked nothing more, and the application gets the very
    // answers it got from them.
    for name in ["directory", "Orders", "Stock"] {
        chain
            .api(
                reqwest::Method::PUT,
                &format!("/groups/Team/services/{name}/toggle"),
                Some(json!({"is_mocked": true})),
            )
            .await;
    }
    let (replayed, _) = chain.run(NAMES).await;
    assert_eq!(chain.directory_asked.load(Ordering::SeqCst), NAMES.len());
    assert_eq!(chain.soap_asked.load(Ordering::SeqCst), 15);
    assert_eq!(replayed, first);
    // Switching the chain between mock and proxy is not a change of what automatic mode wrote.
    let config = chain.config().await;
    assert!(created_by(&config, &root).all(intact_service));
}

#[tokio::test]
async fn a_rule_a_user_changed_survives_the_next_save_and_keeps_its_place() {
    let chain = Chain::start(&["Orders", "Stock"]).await;
    chain.observe_automatic().await;
    chain.run(NAMES).await;
    chain.state.observation.automatic.settled().await;

    // A user changes the rule that answers order 1.
    let mut orders = chain
        .api(reqwest::Method::GET, "/groups/Team/services/Orders", None)
        .await;
    let rules = orders["rules"].as_array_mut().unwrap();
    let changed = rules
        .iter_mut()
        .find(|r| {
            r["conditions"]["all_of"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["operator"]["value"] == "1")
        })
        .unwrap();
    changed["response"]["status"] = json!(500);
    let changed = changed.clone();
    chain
        .api(
            reqwest::Method::PUT,
            "/groups/Team/services/Orders",
            Some(orders.clone()),
        )
        .await;

    // More calls of the same operation: automatic mode saves again, and leaves that place to the user.
    chain.run(NAMES).await;
    chain.state.observation.automatic.settled().await;
    let after = chain
        .api(reqwest::Method::GET, "/groups/Team/services/Orders", None)
        .await;
    assert!(
        after["rules"].as_array().unwrap().contains(&changed),
        "the changed rule stays as the user left it"
    );
    assert_eq!(
        after["rules"].as_array().unwrap().len(),
        3,
        "nothing added where the user changed a rule, nothing removed either"
    );
    assert_eq!(after["rules"], orders["rules"]);
}

#[tokio::test]
async fn an_echo_rule_replaces_the_rules_per_name_once_a_service_stands_in_front_of_the_origin() {
    let chain = Chain::start(&["Orders", "Stock"]).await;
    chain.observe_automatic().await;
    chain.run(NAMES).await;
    chain.state.observation.automatic.settled().await;
    let per_name: Vec<Rule> = chain
        .config()
        .await
        .services
        .iter()
        .find(|s| s.name == "directory")
        .unwrap()
        .rules
        .clone();
    assert_eq!(per_name.len(), 2);

    // A user creates a service in front of the backend's whole origin: the address the echo rule writes is reached.
    chain
        .api(
            reqwest::Method::POST,
            "/services",
            Some(json!({
                "name": "backend", "listen_path": "", "real_target_url": chain.soap, "is_mocked": false,
                "group_name": "Team", "wsdl_mode": "auto", "rules": []
            })),
        )
        .await;
    chain.run(&["Orders"]).await;
    chain.state.observation.automatic.settled().await;
    let config = chain.config().await;
    let rules = &config
        .services
        .iter()
        .find(|s| s.name == "directory")
        .unwrap()
        .rules;
    assert_eq!(rules.len(), 1, "{rules:#?}");
    assert!(intact_rule(&rules[0]));
    assert!(
        rules[0]
            .response
            .body
            .iter()
            .any(|f| matches!(f, crate::models::BodyFragment::Template { template } if template.contains("query.name"))),
        "the rule repeats the name: {:?}",
        rules[0].response.body
    );
    let status = chain.status().await;
    let directory = status
        .iter()
        .find(|e| e["service_name"] == "directory")
        .unwrap();
    assert_eq!(directory["automatic"]["per_value_routes"], json!([]));
}

#[tokio::test]
async fn one_observation_creates_thirty_services_at_most_and_says_it_reached_the_bound() {
    // A directory that names 35 services in one answer.
    let soap_asked = Arc::new(AtomicUsize::new(0));
    let soap = serve(super::tests::soap(soap_asked)).await;
    let listing: String = (0..35)
        .map(|i| format!("<url>{soap}/ws/S{i}</url>"))
        .collect();
    let directory = serve(axum::Router::new().route(
        "/all",
        axum::routing::get(move || {
            let listing = listing.clone();
            async move {
                (
                    [("content-type", "text/xml")],
                    format!("<all>{listing}</all>"),
                )
            }
        }),
    ))
    .await;
    let config = serde_json::from_value(json!({
        "services": [{
            "name": "directory", "listen_path": "", "real_target_url": directory, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
        }],
        "groups": []
    }))
    .unwrap();
    let data_dir = temp_data_dir("automatic-bound");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{root}/api/services/directory/observe"))
        .json(&json!({"mode": "automatic"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::NO_CONTENT);
    let body = client
        .get(format!("{root}/directory/all"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let through = body.matches(&format!("<url>{root}/")).count();
    let left = body.matches(&format!("<url>{soap}/")).count();
    assert_eq!((through, left), (MAX_SERVICES_PER_OBSERVATION, 5));
    let config = state.store.snapshot().await;
    let owner = ObservationRef {
        name: "directory".into(),
        group_name: None,
    };
    assert_eq!(
        created_by(&config, &owner).count(),
        MAX_SERVICES_PER_OBSERVATION
    );
    let status: Vec<Value> = client
        .get(format!("{root}/api/observation/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let directory = status
        .iter()
        .find(|e| e["service_name"] == "directory")
        .unwrap();
    assert_eq!(directory["automatic"]["services_bound_reached"], true);
    assert_eq!(directory["automatic"]["services_created"], 30);
    assert_eq!(directory["automatic"]["max_services"], 30);
}

#[tokio::test]
async fn a_target_outside_the_allowed_targets_gets_no_service_and_the_status_says_why() {
    let soap_asked = Arc::new(AtomicUsize::new(0));
    let soap = serve(super::tests::soap(soap_asked)).await;
    let outside = "http://192.0.2.1/ws/Elsewhere";
    let body = format!("<all><url>{soap}/ws/Orders</url><url>{outside}</url></all>");
    let directory = serve(axum::Router::new().route(
        "/all",
        axum::routing::get(move || {
            let body = body.clone();
            async move { ([("content-type", "text/xml")], body) }
        }),
    ))
    .await;
    let config = serde_json::from_value(json!({
        "services": [{
            "name": "directory", "listen_path": "", "real_target_url": directory, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
        }],
        "groups": []
    }))
    .unwrap();
    let data_dir = temp_data_dir("automatic-targets");
    let mut state = test_state(&data_dir, config, auth_disabled()).await;
    state.proxy = crate::engine::ProxyClient::restricted(
        crate::engine::AllowedTargets::parse("127.0.0.1").unwrap(),
    );
    let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
    let client = reqwest::Client::new();
    client
        .post(format!("{root}/api/services/directory/observe"))
        .json(&json!({"mode": "automatic"}))
        .send()
        .await
        .unwrap();
    for _ in 0..2 {
        let body = client
            .get(format!("{root}/directory/all"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(
            body.contains(&format!("<url>{root}/Orders</url>")),
            "{body}"
        );
        assert!(body.contains(&format!("<url>{outside}</url>")), "{body}");
    }
    let config = state.store.snapshot().await;
    assert_eq!(config.services.len(), 2);
    let status: Vec<Value> = client
        .get(format!("{root}/api/observation/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let directory = status
        .iter()
        .find(|e| e["service_name"] == "directory")
        .unwrap();
    assert_eq!(
        directory["automatic"]["not_created"],
        json!([{"target": outside, "reason": "target"}])
    );
}

#[tokio::test]
async fn switching_the_directory_to_manual_mode_stops_what_its_observation_creates_down_the_chain()
{
    let chain = Chain::start(&["Orders", "Stock"]).await;
    chain.observe_automatic().await;
    chain.run(&["Orders"]).await;
    chain
        .api(
            reqwest::Method::POST,
            "/groups/Team/services/directory/observe",
            Some(json!({"mode": "manual"})),
        )
        .await;
    for entry in chain.status().await {
        assert_eq!(entry["mode"], "manual", "{entry}");
        assert!(entry.get("automatic").is_none(), "{entry}");
    }
    let (answers, addresses) = chain.run(&["Stock"]).await;
    assert_eq!(addresses, vec![format!("{}/ws/Stock", chain.soap)]);
    assert!(answers.iter().all(|(status, _)| *status == 200));
    let config = chain.config().await;
    assert_eq!(config.services.len(), 2, "no service for Stock");
}

fn rule(name: &str, method: &str, value: &str) -> Rule {
    serde_json::from_value(json!({
        "name": name, "method": method, "sub_path": null, "action": "mock", "script": null,
        "conditions": {"all_of": [{"source": {"type": "QueryParam", "key": "name"},
            "operator": {"type": "Eq", "value": value}}], "any_of": []},
        "response": {"status": 200, "headers": [], "body": [{"type": "Literal", "value": value}]}
    }))
    .unwrap()
}

#[test]
fn the_fingerprint_tells_a_change_and_leaves_out_the_mark_the_rules_and_the_mock_mode() {
    let mut service: Service = serde_json::from_value(json!({
        "name": "Orders", "listen_path": "", "real_target_url": "http://h/ws/Orders", "is_mocked": false,
        "rewrite_directory_urls": false, "group_name": "Team", "wsdl_mode": "auto", "rules": []
    }))
    .unwrap();
    assert!(
        !intact_service(&service),
        "no mark, not written by automatic mode"
    );
    service.automatic = Some(AutomaticMark {
        observation: ObservationRef {
            name: "directory".into(),
            group_name: Some("Team".into()),
        },
        fingerprint: service_fingerprint(&service),
    });
    assert!(intact_service(&service));
    assert_eq!(service_fingerprint(&service).len(), 64);
    let mut mocked = service.clone();
    mocked.is_mocked = true;
    mocked.rules.push(rule("r", "GET", "x"));
    assert!(intact_service(&mocked));
    let mut renamed = service.clone();
    renamed.name = "Orders2".into();
    assert!(!intact_service(&renamed));
    let mut retargeted = service.clone();
    retargeted.real_target_url = "http://h/ws/Other".into();
    assert!(!intact_service(&retargeted));

    let mut written = rule("GET /lookup", "GET", "a");
    written.automatic = Some(AutomaticMark {
        observation: service.automatic.clone().unwrap().observation,
        fingerprint: rule_fingerprint(&written),
    });
    assert!(intact_rule(&written));
    for change in [
        |r: &mut Rule| r.name = "renamed".into(),
        |r: &mut Rule| r.response.status = 500,
        |r: &mut Rule| r.method = "POST".into(),
        |r: &mut Rule| r.conditions.all_of.clear(),
    ] {
        let mut changed = written.clone();
        change(&mut changed);
        assert!(!intact_rule(&changed));
    }
    // Read back from the YAML of the configuration file, a rule keeps its mark and its fingerprint.
    let yaml = yaml_serde::to_string(&written).unwrap();
    let read: Rule = yaml_serde::from_str(&yaml).unwrap();
    assert!(intact_rule(&read));
}

/// A rule saved for the root before suggestions wrote `/` has no sub-path: automatic mode still knows its own, which the
/// new one replaces, and leaves the place to a user's.
#[test]
fn a_rule_saved_for_the_root_without_a_sub_path_keeps_its_place() {
    let root = ObservationRef {
        name: "svc".into(),
        group_name: None,
    };
    let mut service: Service = serde_json::from_value(json!({
        "name": "svc", "listen_path": "", "real_target_url": "http://h/", "is_mocked": false,
        "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
    }))
    .unwrap();
    let mut at_the_root = rule("", "GET", "new");
    at_the_root.sub_path = Some("/".into());
    let wanted = [(
        rule_place(&at_the_root),
        "GET /".to_string(),
        at_the_root.clone(),
    )];
    for sub_path in [None, Some(String::new())] {
        let mut old = rule("GET /", "GET", "old");
        old.sub_path = sub_path;
        service.rules = vec![old.clone()];
        assert_eq!(merged(&service, &wanted, &root).0, vec![old.clone()]);
        old.automatic = Some(AutomaticMark {
            observation: root.clone(),
            fingerprint: rule_fingerprint(&old),
        });
        service.rules = vec![old];
        let (rules, _) = merged(&service, &wanted, &root);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].sub_path.as_deref(), Some("/"));
    }
}

/// A new rule goes before one of automatic mode that would hide it, but not before a user's that answers its requests,
/// unless that one was already silent.
#[test]
fn a_new_rule_takes_no_request_from_a_rule_of_the_user() {
    let root = ObservationRef {
        name: "svc".into(),
        group_name: None,
    };
    let mut service: Service = serde_json::from_value(json!({
        "name": "svc", "listen_path": "", "real_target_url": "http://h/", "is_mocked": false,
        "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
    }))
    .unwrap();
    let at = |sub_path: &str, answer: &str| -> WantedRule {
        let mut rule = rule("", "GET", answer);
        rule.sub_path = Some(sub_path.into());
        (rule_place(&rule), format!("GET {sub_path}"), rule)
    };
    let mail = at("/q/{email}", "mail");
    for asks in [false, true] {
        let mut any = at("/q/{value}", "any");
        if !asks {
            any.2.conditions = ConditionGroup::default();
        }
        service.rules.clear();
        service.rules = merged(&service, std::slice::from_ref(&any), &root).0;
        let names = |service: &Service| -> Vec<String> {
            let (rules, _) = merged(service, &[mail.clone(), any.clone()], &root);
            rules.into_iter().map(|r| r.name).collect()
        };
        assert_eq!(names(&service), ["GET /q/{email}", "GET /q/{value}"]);
        // Where the rule of the user is, and whether the new rule comes last, after it.
        for (sub_path, is_last) in [("/q/{id}", asks), ("/other", false)] {
            let mut mine = rule("mine", "GET", "mine");
            mine.sub_path = Some(sub_path.into());
            let mut service = service.clone();
            service.rules.push(mine);
            let last = if is_last { "GET /q/{email}" } else { "mine" };
            assert_eq!(names(&service).last().unwrap(), last, "{sub_path} {asks}");
        }
    }
}

#[test]
fn the_rules_automatic_mode_writes_in_one_service_stop_at_their_bound() {
    let root = ObservationRef {
        name: "svc".into(),
        group_name: None,
    };
    let service: Service = serde_json::from_value(json!({
        "name": "svc", "listen_path": "", "real_target_url": "http://h/", "is_mocked": false,
        "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
    }))
    .unwrap();
    let wanted: Vec<WantedRule> = (0..MAX_RULES_PER_SERVICE + 20)
        .map(|i| {
            let r = rule("", "GET", &format!("v{i}"));
            (rule_place(&r), "GET /".to_string(), r)
        })
        .collect();
    let (rules, reached) = merged(&service, &wanted, &root);
    assert!(reached);
    assert_eq!(rules.len(), MAX_RULES_PER_SERVICE);
    let names: BTreeSet<String> = rules.iter().map(|r| r.name.to_lowercase()).collect();
    assert_eq!(names.len(), rules.len(), "every name differs");
    assert!(rules.iter().all(intact_rule));

    // Saved again with the same rules: nothing changes, and the bound is not said reached for rules already there.
    let mut saved = service.clone();
    saved.rules = rules.clone();
    let (again, reached) = merged(&saved, &wanted[..MAX_RULES_PER_SERVICE], &root);
    assert_eq!(again, rules);
    assert!(!reached);
}

#[tokio::test]
async fn undoing_removes_what_automatic_mode_wrote_and_keeps_what_a_user_changed() {
    let chain = Chain::start(&["Orders", "Stock"]).await;
    chain.observe_automatic().await;
    chain.run(NAMES).await;
    chain.state.observation.automatic.settled().await;

    // A user changes one rule of `Orders`, and writes a rule of their own in the directory.
    let mut orders = chain
        .api(reqwest::Method::GET, "/groups/Team/services/Orders", None)
        .await;
    orders["rules"][0]["response"]["status"] = json!(503);
    let changed = orders["rules"][0].clone();
    chain
        .api(
            reqwest::Method::PUT,
            "/groups/Team/services/Orders",
            Some(orders),
        )
        .await;
    let mut directory = chain
        .api(
            reqwest::Method::GET,
            "/groups/Team/services/directory",
            None,
        )
        .await;
    let own = json!({
        "name": "mine", "method": "DELETE", "sub_path": null, "action": "mock", "script": null,
        "conditions": {"all_of": [], "any_of": []},
        "response": {"status": 204, "headers": [], "body": []}
    });
    directory["rules"].as_array_mut().unwrap().push(own.clone());
    chain
        .api(
            reqwest::Method::PUT,
            "/groups/Team/services/directory",
            Some(directory),
        )
        .await;

    let undone = chain
        .api(
            reqwest::Method::POST,
            "/groups/Team/services/directory/observe/undo",
            None,
        )
        .await;
    assert_eq!(undone["services_removed"], json!(["Stock"]));
    assert_eq!(undone["services_kept"], json!(["Orders"]));
    assert_eq!(undone["rules_kept"], 1);
    // The directory's two rules, the two rules of `Orders` nobody changed, the two of `Stock`.
    assert_eq!(undone["rules_removed"], 6);

    let config = chain.config().await;
    let names: Vec<&str> = config.services.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["directory", "Orders"]);
    let read = |value: &Value| vec![serde_json::from_value::<Rule>(value.clone()).unwrap()];
    assert_eq!(
        config.services[0].rules,
        read(&own),
        "the user's own rule stays, alone"
    );
    assert_eq!(config.services[1].rules, read(&changed));
    // The observation is in manual mode: the next run creates nothing and saves nothing.
    for entry in chain.status().await {
        assert_eq!(entry["mode"], "manual", "{entry}");
    }
    chain.run(&["Stock"]).await;
    chain.state.observation.automatic.settled().await;
    assert_eq!(chain.config().await.services.len(), 2);
}

#[test]
fn undoing_keeps_a_created_service_a_user_changed_and_what_another_observation_wrote() {
    let root = ObservationRef {
        name: "directory".into(),
        group_name: None,
    };
    let other = ObservationRef {
        name: "elsewhere".into(),
        group_name: None,
    };
    let created = |name: &str, by: &ObservationRef| {
        let mut service: Service = serde_json::from_value(json!({
            "name": name, "listen_path": "", "real_target_url": format!("http://h/ws/{name}"),
            "is_mocked": false, "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto",
            "rules": []
        }))
        .unwrap();
        service.automatic = Some(AutomaticMark {
            observation: by.clone(),
            fingerprint: service_fingerprint(&service),
        });
        service
    };
    let mut retargeted = created("Retargeted", &root);
    retargeted.real_target_url = "http://h/ws/Moved".into();
    let mut config = MockConfig {
        services: vec![
            created("Kept", &root),
            retargeted,
            created("Theirs", &other),
        ],
        groups: vec![],
    };
    let undone = undo(&mut config, &root);
    assert_eq!(undone.services_removed, vec!["Kept"]);
    assert_eq!(undone.services_kept, vec!["Retargeted"]);
    let names: Vec<&str> = config.services.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["Retargeted", "Theirs"]);
}

#[tokio::test]
async fn deleting_the_directory_returns_the_services_it_created_to_manual_mode() {
    let chain = Chain::start(&["Orders", "Stock"]).await;
    chain.observe_automatic().await;
    chain.run(&["Orders"]).await;
    let resp = chain
        .client
        .delete(format!("{}/api/groups/Team/services/directory", chain.root))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    let status = chain.status().await;
    assert_eq!(status.len(), 1, "{status:?}");
    assert_eq!(status[0]["service_name"], "Orders");
    assert_eq!(status[0]["mode"], "manual");
}

#[tokio::test]
async fn a_rule_of_a_user_that_validation_now_refuses_does_not_stop_the_rules_from_being_saved() {
    let chain = Chain::start(&["Orders", "Stock"]).await;
    // A rule of the user's whose pattern does not compile, as a file written by hand may hold one.
    chain
        .state
        .store
        .update(|cfg| {
            cfg.services[0].rules.push(
                serde_json::from_value(json!({
                    "name": "old", "method": "DELETE", "sub_path": null, "action": "mock", "script": null,
                    "conditions": {"all_of": [{"source": {"type": "QueryParam", "key": "q"},
                        "operator": {"type": "Regex", "value": "("}}], "any_of": []},
                    "response": {"status": 204, "headers": [], "body": []}
                }))
                .unwrap(),
            )
        })
        .await
        .unwrap();
    chain.observe_automatic().await;
    chain.run(NAMES).await;
    chain.state.observation.automatic.settled().await;
    let config = chain.config().await;
    let names: Vec<&str> = config.services[0]
        .rules
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert_eq!(names[0], "old");
}

#[tokio::test]
async fn no_service_is_created_in_front_of_mimicway_itself_or_of_a_link_local_address() {
    // The backend names Mimicway under another spelling than the application used, and the cloud metadata endpoint.
    let mimicway_port = Arc::new(std::sync::OnceLock::<u16>::new());
    let port = mimicway_port.clone();
    let directory = serve(axum::Router::new().route(
        "/all",
        axum::routing::get(move || {
            let port = *port.get().unwrap();
            async move {
                (
                    [("content-type", "text/xml")],
                    format!(
                        "<all><url>http://localhost:{port}/loop</url>\
                         <url>http://169.254.169.254/latest/meta-data/iam</url>\
                         <url>http://[::ffff:127.0.0.1]:{port}/loop6</url></all>"
                    ),
                )
            }
        }),
    ))
    .await;
    let config = serde_json::from_value(json!({
        "services": [{
            "name": "directory", "listen_path": "", "real_target_url": directory, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
        }],
        "groups": []
    }))
    .unwrap();
    let data_dir = temp_data_dir("automatic-local");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
    mimicway_port
        .set(root.rsplit(':').next().unwrap().parse().unwrap())
        .unwrap();
    let client = reqwest::Client::new();
    client
        .post(format!("{root}/api/services/directory/observe"))
        .json(&json!({"mode": "automatic"}))
        .send()
        .await
        .unwrap();
    client
        .get(format!("{root}/directory/all"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        state.store.snapshot().await.services.len(),
        1,
        "nothing created"
    );
    let status: Vec<Value> = client
        .get(format!("{root}/api/observation/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let reasons: Vec<&str> = status[0]["automatic"]["not_created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["reason"].as_str().unwrap())
        .collect();
    assert_eq!(reasons, vec!["local", "local", "local"]);
}

#[test]
fn a_loopback_target_is_refused_once_mimicway_listens_beyond_its_machine() {
    let own = OwnBase::of_request(&HeaderMap::from_iter([(
        axum::http::header::HOST,
        "mimic.test:8080".parse().unwrap(),
    )]))
    .unwrap();
    for (target, on_this_machine_only, refused) in [
        ("http://127.0.0.1:9000/ws/Orders", true, false),
        ("http://127.0.0.1:9000/ws/Orders", false, true),
        ("http://localhost:9000/ws/Orders", false, true),
        ("http://api.localhost:9000/ws/Orders", false, true),
        ("http://[::1]:9000/ws/Orders", false, true),
        ("http://127.0.0.1:8080/ws/Orders", true, true),
        ("http://127.0.0.1:7342/ws/Orders", true, true),
        ("http://0.0.0.0:9000/ws/Orders", true, true),
        ("http://[fe80::1]/ws/Orders", true, true),
        ("http://100.100.100.200/latest", true, true),
        ("http://10.0.0.5:9000/ws/Orders", false, false),
        ("http://soap.internal/ws/Orders", false, false),
    ] {
        assert_eq!(
            local_target(target, &own, 7342, on_this_machine_only),
            refused,
            "{target}, on this machine only: {on_this_machine_only}"
        );
    }
}

#[tokio::test]
async fn once_its_bound_is_reached_an_observation_tries_no_more_target() {
    let soap_asked = Arc::new(AtomicUsize::new(0));
    let soap = serve(super::tests::soap(soap_asked)).await;
    let listing: String = (0..MAX_SERVICES_PER_OBSERVATION)
        .map(|i| format!("<url>{soap}/ws/S{i}</url>"))
        .collect();
    let directory = serve(
        axum::Router::new()
            .route(
                "/all",
                axum::routing::get(move || {
                    let listing = listing.clone();
                    async move {
                        (
                            [("content-type", "text/xml")],
                            format!("<all>{listing}</all>"),
                        )
                    }
                }),
            )
            .route(
                "/more",
                axum::routing::get(|| async {
                    (
                        [("content-type", "text/xml")],
                        "<all><url>http://outside.invalid/ws/More</url></all>",
                    )
                }),
            ),
    )
    .await;
    let config = serde_json::from_value(json!({
        "services": [{
            "name": "directory", "listen_path": "", "real_target_url": directory, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
        }],
        "groups": []
    }))
    .unwrap();
    let data_dir = temp_data_dir("automatic-bound-tries");
    let mut state = test_state(&data_dir, config, auth_disabled()).await;
    state.proxy = crate::engine::ProxyClient::restricted(
        crate::engine::AllowedTargets::parse("127.0.0.1").unwrap(),
    );
    let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
    let client = reqwest::Client::new();
    client
        .post(format!("{root}/api/services/directory/observe"))
        .json(&json!({"mode": "automatic"}))
        .send()
        .await
        .unwrap();
    for path in ["/directory/all", "/directory/more"] {
        client.get(format!("{root}{path}")).send().await.unwrap();
    }
    let status: Vec<Value> = client
        .get(format!("{root}/api/observation/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let directory = status
        .iter()
        .find(|e| e["service_name"] == "directory")
        .unwrap();
    assert_eq!(directory["automatic"]["services_created"], 30);
    assert_eq!(directory["automatic"]["services_bound_reached"], true);
    assert_eq!(
        directory["automatic"]["not_created"],
        json!([]),
        "the address past the bound was not judged against PROXY_ALLOWED_TARGETS"
    );
}

#[test]
fn a_mark_written_in_another_group_neither_counts_against_an_observation_nor_is_undone_by_it() {
    let root = ObservationRef {
        name: "directory".into(),
        group_name: Some("Team".into()),
    };
    let marked = |name: &str, group: &str| {
        let mut service: Service = serde_json::from_value(json!({
            "name": name, "listen_path": "", "real_target_url": format!("http://h/ws/{name}"),
            "is_mocked": false, "rewrite_directory_urls": false, "group_name": group, "wsdl_mode": "auto",
            "rules": []
        }))
        .unwrap();
        service.automatic = Some(AutomaticMark {
            observation: root.clone(),
            fingerprint: service_fingerprint(&service),
        });
        service
    };
    // Someone of the group `Other` writes services marked as created by Team's observation.
    let mut config = MockConfig {
        services: vec![marked("Orders", "Team"), marked("Forged", "Other")],
        groups: vec![],
    };
    let counted: Vec<&str> = created_by(&config, &root)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(counted, vec!["Orders"]);
    let undone = undo(&mut config, &root);
    assert_eq!(undone.services_removed, vec!["Orders"]);
    assert_eq!(config.services.len(), 1);
    assert_eq!(config.services[0].name, "Forged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relays_at_once_that_name_the_same_address_create_one_service() {
    let soap_asked = Arc::new(AtomicUsize::new(0));
    let soap = serve(super::tests::soap(soap_asked)).await;
    let body = format!("<all><url>{soap}/ws/Same</url></all>");
    // The directory answers the 16 calls together, so that their relays read the configuration before any of them
    // creates the service.
    let together = Arc::new(tokio::sync::Barrier::new(16));
    let directory = serve(axum::Router::new().route(
        "/one",
        axum::routing::get(move || {
            let body = body.clone();
            let together = together.clone();
            async move {
                together.wait().await;
                ([("content-type", "text/xml")], body)
            }
        }),
    ))
    .await;
    let config = serde_json::from_value(json!({
        "services": [{
            "name": "directory", "listen_path": "", "real_target_url": directory, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
        }],
        "groups": []
    }))
    .unwrap();
    let data_dir = temp_data_dir("automatic-at-once");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
    let client = reqwest::Client::new();
    client
        .post(format!("{root}/api/services/directory/observe"))
        .json(&json!({"mode": "automatic"}))
        .send()
        .await
        .unwrap();
    let calls: Vec<_> = (0..16)
        .map(|_| {
            let client = client.clone();
            let url = format!("{root}/directory/one");
            tokio::spawn(async move { client.get(url).send().await.unwrap().text().await.unwrap() })
        })
        .collect();
    let mut bodies = Vec::new();
    for call in calls {
        bodies.push(call.await.unwrap());
    }
    let config = state.store.snapshot().await;
    let targets: Vec<&str> = config
        .services
        .iter()
        .filter(|s| s.automatic.is_some())
        .map(|s| s.real_target_url.as_str())
        .collect();
    let same = format!("{soap}/ws/Same");
    assert_eq!(targets, vec![same.as_str()]);
    for body in bodies {
        assert_eq!(body, format!("<all><url>{root}/Same</url></all>"));
    }
}

#[tokio::test]
async fn a_mark_sent_by_a_client_is_never_stored_only_the_one_automatic_mode_wrote_is_kept() {
    let chain = Chain::start(&["Orders", "Stock"]).await;
    chain.observe_automatic().await;
    chain.run(&["Orders"]).await;
    chain.state.observation.automatic.settled().await;
    let root = ObservationRef {
        name: "directory".into(),
        group_name: Some("Team".into()),
    };
    // A service of the user's, sent with a mark that names the observation and a fingerprint that matches it, so that
    // the undo of that observation would remove it.
    let mut mine: Service = serde_json::from_value(json!({
        "name": "mine", "listen_path": "", "real_target_url": "http://127.0.0.1:1/x", "is_mocked": false,
        "rewrite_directory_urls": false, "group_name": "Team", "wsdl_mode": "auto", "rules": []
    }))
    .unwrap();
    mine.automatic = Some(AutomaticMark {
        observation: root.clone(),
        fingerprint: service_fingerprint(&mine),
    });
    chain
        .api(
            reqwest::Method::POST,
            "/services",
            Some(serde_json::to_value(&mine).unwrap()),
        )
        .await;
    chain
        .api(
            reqwest::Method::PUT,
            "/groups/Team/services/mine",
            Some(serde_json::to_value(&mine).unwrap()),
        )
        .await;
    // A rule of the directory's, written by the user, sent with a forged mark too.
    let mut directory: Service = serde_json::from_value(
        chain
            .api(
                reqwest::Method::GET,
                "/groups/Team/services/directory",
                None,
            )
            .await,
    )
    .unwrap();
    let mut forged = rule("own", "DELETE", "x");
    forged.automatic = Some(AutomaticMark {
        observation: root.clone(),
        fingerprint: rule_fingerprint(&forged),
    });
    directory.rules.push(forged);
    // And the mark of a created service, changed by the client.
    let mut orders: Service = serde_json::from_value(
        chain
            .api(reqwest::Method::GET, "/groups/Team/services/Orders", None)
            .await,
    )
    .unwrap();
    let written = orders.automatic.clone();
    orders.automatic.as_mut().unwrap().fingerprint = "0".repeat(64);
    for (name, service) in [("directory", &directory), ("Orders", &orders)] {
        chain
            .api(
                reqwest::Method::PUT,
                &format!("/groups/Team/services/{name}"),
                Some(serde_json::to_value(service).unwrap()),
            )
            .await;
    }

    let config = chain.config().await;
    let find = |name: &str| config.services.iter().find(|s| s.name == name).unwrap();
    assert_eq!(find("mine").automatic, None);
    let own = find("directory")
        .rules
        .iter()
        .find(|r| r.name == "own")
        .unwrap();
    assert_eq!(own.automatic, None);
    assert_eq!(find("Orders").automatic, written);
    let undone = undo(&mut (*config).clone(), &root);
    assert!(!undone.services_removed.contains(&"mine".to_string()));
}

#[tokio::test]
async fn a_name_that_resolves_to_mimicway_itself_gets_no_service_either() {
    // `ip6-localhost` names `::1` in the hosts file of Debian and Ubuntu, the runners' system: a public name that
    // resolves to a loopback address (`localtest.me`) would do the same through the network.
    let resolved: Vec<std::net::SocketAddr> = tokio::net::lookup_host(("ip6-localhost", 80))
        .await
        .expect("this machine resolves ip6-localhost")
        .collect();
    assert!(
        resolved.iter().all(|a| a.ip().is_loopback()),
        "{resolved:?}"
    );
    let mimicway_port = Arc::new(std::sync::OnceLock::<u16>::new());
    let port = mimicway_port.clone();
    let directory = serve(axum::Router::new().route(
        "/all",
        axum::routing::get(move || {
            let port = *port.get().unwrap();
            async move {
                (
                    [("content-type", "text/xml")],
                    format!("<all><url>http://ip6-localhost:{port}/loop</url><url>http://localhost.:{port}/dot</url></all>"),
                )
            }
        }),
    ))
    .await;
    let config = serde_json::from_value(json!({
        "services": [{
            "name": "directory", "listen_path": "", "real_target_url": directory, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
        }],
        "groups": []
    }))
    .unwrap();
    let data_dir = temp_data_dir("automatic-resolved");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
    mimicway_port
        .set(root.rsplit(':').next().unwrap().parse().unwrap())
        .unwrap();
    let client = reqwest::Client::new();
    client
        .post(format!("{root}/api/services/directory/observe"))
        .json(&json!({"mode": "automatic"}))
        .send()
        .await
        .unwrap();
    client
        .get(format!("{root}/directory/all"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        state.store.snapshot().await.services.len(),
        1,
        "nothing created"
    );
}

#[test]
fn the_addresses_a_name_resolves_to_are_judged_like_written_addresses() {
    let loopback: std::net::IpAddr = "127.0.0.1".parse().unwrap();
    let metadata: std::net::IpAddr = "169.254.169.254".parse().unwrap();
    let elsewhere: std::net::IpAddr = "10.0.0.5".parse().unwrap();
    for (addresses, to_mimicway, on_this_machine_only, refused) in [
        (vec![elsewhere], false, false, false),
        (vec![elsewhere, metadata], false, true, true),
        (vec![loopback], true, true, true),
        (vec![loopback], false, true, false),
        (vec![loopback], false, false, true),
    ] {
        assert_eq!(
            addresses
                .iter()
                .any(|ip| local_address(*ip, to_mimicway, on_this_machine_only)),
            refused,
            "{addresses:?} {to_mimicway} {on_this_machine_only}"
        );
    }
}

#[tokio::test]
async fn what_an_observation_created_can_be_undone_after_its_first_service_is_gone() {
    let chain = Chain::start(&["Orders", "Stock"]).await;
    chain.observe_automatic().await;
    chain.run(&["Orders"]).await;
    chain.state.observation.automatic.settled().await;
    let resp = chain
        .client
        .delete(format!("{}/api/groups/Team/services/directory", chain.root))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    // The observation is still named by the marks of what it created.
    let undone = chain
        .api(
            reqwest::Method::POST,
            "/groups/Team/services/directory/observe/undo",
            None,
        )
        .await;
    assert_eq!(undone["services_removed"], json!(["Orders"]));
    assert!(chain.config().await.services.is_empty());
}

#[tokio::test]
async fn a_creation_reads_the_owners_right_again_under_the_stores_lock() {
    // The owner is set on the switch directly, without the API's check and without a change of the configuration that
    // `follow` would see: only the check of the creation, under the store's lock, stands between bob and the group.
    let soap_asked = Arc::new(AtomicUsize::new(0));
    let soap = serve(super::tests::soap(soap_asked)).await;
    let body = format!("<all><url>{soap}/ws/Orders</url></all>");
    let directory = serve(axum::Router::new().route(
        "/all",
        axum::routing::get(move || {
            let body = body.clone();
            async move { ([("content-type", "text/xml")], body) }
        }),
    ))
    .await;
    let config = serde_json::from_value(json!({
        "services": [{
            "name": "directory", "listen_path": "", "real_target_url": directory, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": "Team", "wsdl_mode": "auto", "rules": []
        }],
        "groups": [{"name": "Team", "code": "team1", "admins": ["alice"], "members": ["bob"]}]
    }))
    .unwrap();
    let data_dir = temp_data_dir("automatic-owner");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
    let client = reqwest::Client::new();
    for (who, created) in [("bob", 1), ("alice", 2)] {
        state.observation.toggle.enable_by(
            Some("Team"),
            "directory",
            ObservationMode::Automatic,
            Some(crate::server::observation::Owner {
                username: who.into(),
                who: crate::store::audit::Who::User(who.into()),
                super_admin: false,
            }),
        );
        client
            .get(format!("{root}/team1/directory/all"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            state.store.snapshot().await.services.len(),
            created,
            "{who}"
        );
    }
    // The change is that of the owner, as read under the lock: bob, who made none, has no entry. The first one is the
    // server's, for the configuration this test starts from.
    let read = |one: &serde_json::value::RawValue| serde_json::from_str(one.get()).unwrap();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut told: Vec<Value> = loop {
        let page = state.store.audit_page(None, 200).await.unwrap();
        let told: Vec<Value> = page.entries.iter().map(|one| read(one)).collect();
        let did = |what: &str| told.iter().any(|one| one["changes"][0]["did"] == what);
        // The service created, and the rules saved after the answer.
        if did("created") && did("changed") {
            break told;
        }
        assert!(tokio::time::Instant::now() < deadline, "{told:?}");
        let again = client.get(format!("{root}/team1/directory/all")).send();
        again.await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!(told.pop().unwrap()["via"], "server");
    assert!(!told.is_empty());
    for entry in told {
        assert_eq!(entry["who"], json!({"kind": "user", "name": "alice"}));
        assert_eq!(entry["via"], "automatic observation");
    }
}

#[tokio::test]
async fn a_name_mimicway_cannot_resolve_gets_no_service() {
    // Mimicway could not relay to it: the application, which may resolve it on its own network, keeps calling it
    // directly.
    let body = "<all><url>http://nowhere.invalid/ws/Orders</url></all>";
    let directory = serve(axum::Router::new().route(
        "/all",
        axum::routing::get(move || async move { ([("content-type", "text/xml")], body) }),
    ))
    .await;
    let config = serde_json::from_value(json!({
        "services": [{
            "name": "directory", "listen_path": "", "real_target_url": directory, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
        }],
        "groups": []
    }))
    .unwrap();
    let data_dir = temp_data_dir("automatic-unresolved");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
    let client = reqwest::Client::new();
    client
        .post(format!("{root}/api/services/directory/observe"))
        .json(&json!({"mode": "automatic"}))
        .send()
        .await
        .unwrap();
    let got = client
        .get(format!("{root}/directory/all"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(got, body);
    assert_eq!(state.store.snapshot().await.services.len(), 1);
    let status: Vec<Value> = client
        .get(format!("{root}/api/observation/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        status[0]["automatic"]["not_created"],
        json!([{"target": "http://nowhere.invalid/ws/Orders", "reason": "unresolved"}])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relays_at_once_look_each_name_up_once_for_their_observation() {
    let body: String = (0..5)
        .map(|i| format!("<url>http://n{i}.nowhere.invalid/ws/S{i}</url>"))
        .collect();
    let body = format!("<all>{body}</all>");
    let together = Arc::new(tokio::sync::Barrier::new(16));
    let directory = serve(axum::Router::new().route(
        "/all",
        axum::routing::get(move || {
            let body = body.clone();
            let together = together.clone();
            async move {
                together.wait().await;
                ([("content-type", "text/xml")], body)
            }
        }),
    ))
    .await;
    let config = serde_json::from_value(json!({
        "services": [{
            "name": "directory", "listen_path": "", "real_target_url": directory, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
        }],
        "groups": []
    }))
    .unwrap();
    let data_dir = temp_data_dir("automatic-lookups");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
    let client = reqwest::Client::new();
    client
        .post(format!("{root}/api/services/directory/observe"))
        .json(&json!({"mode": "automatic"}))
        .send()
        .await
        .unwrap();
    let calls: Vec<_> = (0..16)
        .map(|_| {
            let client = client.clone();
            let url = format!("{root}/directory/all");
            tokio::spawn(async move { client.get(url).send().await.unwrap().status() })
        })
        .collect();
    for call in calls {
        assert!(call.await.unwrap().is_success());
    }
    assert_eq!(state.observation.automatic.lookups(), 5);
}

#[test]
fn a_name_that_does_not_resolve_is_refused_unless_the_relay_goes_through_an_http_proxy() {
    let elsewhere: std::net::IpAddr = "10.0.0.5".parse().unwrap();
    let loopback: std::net::IpAddr = "127.0.0.1".parse().unwrap();
    assert_eq!(
        lookup_verdict(&[], false, true, false),
        Err(NotCreated::Unresolved)
    );
    assert_eq!(lookup_verdict(&[], false, true, true), Ok(()));
    assert_eq!(lookup_verdict(&[elsewhere], false, true, false), Ok(()));
    assert_eq!(
        lookup_verdict(&[loopback], true, true, true),
        Err(NotCreated::Local)
    );
}
