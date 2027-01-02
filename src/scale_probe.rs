//! Workloads of the scale test (scripts/scale-test.mjs), compiled with the "scale-probe" feature only, never in the
//! shipped binary. Each family builds an input of size n, then runs the work production does on it inside `measured`,
//! the one function whose instructions Callgrind counts (`--toggle-collect`). The driver runs every family at n, 2n
//! and 4n and is red when the count grows faster than the growth written next to the family.
//!
//! Requests go through the production router, middleware included, without a socket: a step that grows with the
//! configuration anywhere on a request's way (finding the service, cloning it, matching, rendering, logging) counts.
use crate::engine::matcher::{OtherRuleConflictInput, RuleConflictDraft};
use crate::engine::{MatchEngine, RequestData};
use crate::models::{ConditionGroup, MockConfig, Rule};
use crate::server::observation::{ObservationKey, ObservedExchange};
use crate::server::{AppState, browser_guard, limits, ui_files};
use crate::store::MockStore;
use axum::body::Body;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use tower::ServiceExt;

/// How the count of a family may grow with n. The driver allows the growth from n to 4n that the class gives, times
/// the tolerance it states once.
#[derive(Debug, Clone, Copy)]
pub enum Growth {
    Linear,
    /// n log n: a sort, or an ordered map, when a measure shows it. A family whose count grows linearly stays linear, so
    /// that its limit stays tight.
    LinearLog,
}

impl Growth {
    pub fn name(self) -> &'static str {
        match self {
            Growth::Linear => "linear",
            Growth::LinearLog => "n log n",
        }
    }
}

pub struct Family {
    pub name: &'static str,
    /// The smallest size; the driver also runs 2n and 4n.
    pub n: usize,
    pub growth: Growth,
    pub about: &'static str,
    /// Settings the driver puts in the probe's environment, read by production code as at startup (`crate::settings`).
    pub env: &'static [(&'static str, &'static str)],
    run: fn(usize),
}

pub const FAMILIES: &[Family] = &[
    Family {
        name: "rules",
        n: 800,
        growth: Growth::Linear,
        about: "one request through the router, matched by the last of n rules of its service",
        env: &[],
        run: rules,
    },
    Family {
        name: "services",
        n: 400,
        growth: Growth::Linear,
        about: "one request through the router, for the last of n services, each in a group of its own",
        env: &[],
        run: services,
    },
    Family {
        name: "requests",
        n: 50,
        growth: Growth::Linear,
        about: "n requests through the router against the same 20 rules, each one logged (4n stays within the log's 200 entries)",
        env: &[],
        run: requests,
    },
    Family {
        name: "conflicts",
        n: 200,
        growth: Growth::Linear,
        about: "conflict search for a draft rule among n rules of its service",
        env: &[],
        run: conflicts,
    },
    // 4n stays within MAX_RULES_PER_SERVICE.
    Family {
        name: "automatic-rules",
        n: 24,
        growth: Growth::Linear,
        about: "n rules of automatic mode saved in a service that has every other one, each with a path of its own",
        env: &[],
        run: automatic_rules,
    },
    Family {
        name: "explanations",
        n: 200,
        growth: Growth::Linear,
        about: "the nearest rule to a request of the log, of ten fields, among n rules of its service",
        env: &[],
        run: explanations,
    },
    Family {
        name: "load",
        n: 50,
        growth: Growth::Linear,
        about: "loading a configuration file of n services of 4 rules",
        env: &[],
        run: load,
    },
    Family {
        name: "save",
        n: 50,
        growth: Growth::Linear,
        about: "saving one change to a configuration of n services of 4 rules, backup and disk write included",
        env: &[],
        run: save,
    },
    Family {
        name: "save-shared",
        n: 100,
        growth: Growth::Linear,
        about: "saving one change to a configuration of n services, where each of 2n long bodies is the one of two rules",
        env: &[],
        run: save_shared,
    },
    Family {
        name: "save-differing",
        n: 100,
        growth: Growth::Linear,
        about: "saving a change to every other one of the n rules of a service, whose lines the audit log compares",
        env: &[],
        run: save_differing,
    },
    Family {
        name: "suggestions",
        n: 200,
        growth: Growth::Linear,
        about: "suggestions from n observed endpoints of one route, 3 exchanges each",
        env: &[],
        run: suggestions,
    },
    // Customers told apart by the address of who asks: every rule becomes the same one, and each customer is replaced.
    Family {
        name: "suggested-people",
        n: 50,
        growth: Growth::Linear,
        about: "cleaned suggestions from n customers looked up by e-mail address, 3 calls each",
        env: &[],
        run: suggested_people,
    },
    // Every service with a state of its own: each is found among them, and a change of one keeps the others.
    Family {
        name: "service-states",
        n: 500,
        growth: Growth::Linear,
        about: "n services moved to a state by one call each, then the configuration changed once",
        env: &[],
        run: service_states,
    },
    // Hostile paths: a route for each way to put an address among words, all of the same length.
    Family {
        name: "suggested-shapes",
        n: 250,
        growth: Growth::Linear,
        about: "cleaned suggestions of n paths of 12 segments, each a word or an e-mail address",
        env: &[],
        run: suggested_shapes,
    },
    Family {
        name: "collection-items",
        n: 500,
        growth: Growth::Linear,
        about: "n items created in a collection, read, changed, and the list of them all",
        env: &[],
        run: collection_items,
    },
    // The table is read once for the first of them, then each request finds its row.
    Family {
        name: "table-rows",
        n: 1000,
        growth: Growth::Linear,
        about: "n requests to a rule that answers with their row of a table of n rows, among 5 rules that read it",
        env: &[],
        run: table_rows,
    },
    // Routes with a segment that a person's value left: each may take the calls of others.
    Family {
        name: "suggested-routes",
        n: 100,
        growth: Growth::Linear,
        about: "cleaned suggestions of n kinds of items, each read by number, by name and by e-mail address",
        env: &[],
        run: suggested_routes,
    },
    // One route with a rule for each of its calls, which another route may take: past the rules asked in all, whatever n.
    Family {
        name: "suggested-rules",
        n: 200,
        growth: Growth::Linear,
        about: "cleaned suggestions of n customers with 8 answers each, beside a route that would answer them",
        env: &[],
        run: suggested_rules,
    },
    // Past the 64 fields read from a body: the count follows the reading of each body, not the choice of a field. The
    // limit of an observed body is raised so that 4n is not cut, which would read no field at all.
    // Twenty addresses per origin, all ending in the same segment: each is offered a service named after it, set apart
    // by a number. 4n stays within the 50 origins and the 30 addresses per origin listed.
    Family {
        name: "linked-backends",
        n: 100,
        growth: Growth::LinearLog,
        about: "the backends named by n addresses of one observed response, 20 per origin, all ending in the same segment",
        env: &[],
        run: linked_backends,
    },
    Family {
        name: "suggestion-bodies",
        n: 2000,
        growth: Growth::Linear,
        about: "suggestions from 6 calls of a SOAP operation and 6 of a JSON route, each request body holding n fields",
        env: &[("TRAFFIC_OBSERVATION_MAX_BODY_SIZE", "1048576")],
        run: suggestion_bodies,
    },
    // A list read side by side in sixteen responses, then checked by running its script on each call. 4n + 2 items stay
    // within what a script may read (500 fields, 250 items of two), and the one run that measures the most items a
    // script writes (at 250 items, whatever n) stays small beside the runs on the calls.
    Family {
        name: "suggestion-lists",
        n: 60,
        growth: Growth::Linear,
        about: "suggestions from 16 calls of a SOAP operation whose response holds a block per item of the request, each request holding n to n + 2 items",
        env: &[("TRAFFIC_OBSERVATION_MAX_BODY_SIZE", "1048576")],
        run: suggestion_lists,
    },
    // Values of items far longer than a value followed: reading them side by side cost their length squared, on the
    // thread that answered the request. They are read once, found too long, and left.
    Family {
        name: "suggestion-long-items",
        n: 32768,
        growth: Growth::Linear,
        about: "suggestions from 6 calls of a SOAP operation whose response holds a block per item, each item value n bytes long",
        env: &[("TRAFFIC_OBSERVATION_MAX_BODY_SIZE", "1048576")],
        run: suggestion_long_items,
    },
    // 4n stays under 256 values, where Rhai's string interner starts to evict (`throttle_cache`): a step at a threshold,
    // bounded per value, that the ratio would read as growth. Rhai refuses maps of more than 500 keys anyway.
    Family {
        name: "script",
        n: 60,
        growth: Growth::Linear,
        about: "one request whose rule script returns n values, all of them used by the response template",
        env: &[],
        run: script,
    },
    // The bound on followed endpoints stays above 4n, so that every exchange opens or moves an endpoint and none is
    // evicted: the family measures the eviction order kept up to date, not the eviction itself.
    Family {
        name: "observations",
        n: 200,
        growth: Growth::Linear,
        about: "n observed exchanges on n new endpoints, then one more on each of them, the last created first",
        env: &[("TRAFFIC_OBSERVATION_MAX_KEYS", "1000")],
        run: observations,
    },
    Family {
        name: "evictions",
        n: 200,
        growth: Growth::Linear,
        about: "2n observed exchanges on 2n new endpoints, with room for n: each of the last n evicts one",
        env: &[],
        run: evictions,
    },
    // 4n stays under the requests and the bytes one recording keeps, in this family and the next five.
    Family {
        name: "recordings",
        n: 150,
        growth: Growth::Linear,
        about: "a service recorded while n requests of one path, of ten fields each, get n answers, then the rules they become",
        env: &[],
        run: recordings,
    },
    Family {
        name: "recorded-fields",
        n: 14,
        growth: Growth::Linear,
        about: "the rules of 60 recorded requests of one path, whose n fields all differ from one to the next",
        env: &[],
        run: recorded_fields,
    },
    Family {
        name: "recorded-form",
        n: 200,
        growth: Growth::Linear,
        about: "the rules of n recorded forms of one path, one of which has 5n fields of its own",
        env: &[],
        run: recorded_form,
    },
    Family {
        name: "recorded-text",
        n: 1_000,
        growth: Growth::Linear,
        about: "the rules of recorded bodies made of n times each sign that a credential is looked for by",
        env: &[],
        run: recorded_text,
    },
    Family {
        name: "recorded-people",
        n: 150,
        growth: Growth::Linear,
        about: "the rule of a recorded answer that lists n customers, each value of theirs replaced",
        env: &[],
        run: recorded_people,
    },
    Family {
        name: "recorded-answers",
        n: 500,
        growth: Growth::Linear,
        about: "the rules of recorded answers made of n times each sign that a personal value is looked for by",
        env: &[],
        run: recorded_answers,
    },
    Family {
        name: "recorded-long-names",
        n: 2000,
        growth: Growth::Linear,
        about: "the rules of recorded answers whose n values are all under one name of n letters",
        env: &[],
        run: recorded_long_names,
    },
    Family {
        name: "recorded-chosen",
        n: 2000,
        growth: Growth::Linear,
        about: "the rules of recorded answers with a field the user chose: a number of n digits, n lists one in another, n fields",
        env: &[],
        run: recorded_chosen,
    },
    Family {
        name: "rate-limited-clients",
        n: 500,
        growth: Growth::Linear,
        about: "one call each from 4n clients, by a rate limit that remembers n of them: the least limited are forgotten",
        env: &[],
        run: rate_limited_clients,
    },
    Family {
        name: "observed-calls",
        n: 200,
        growth: Growth::Linear,
        about: "n exchanges and n failed relays of one service recorded (20 failures kept), its calls listed, the oldest read",
        env: &[],
        run: observed_calls_listed,
    },
    Family {
        name: "failed-relays",
        n: 200,
        growth: Growth::Linear,
        about: "n failed relays of n services recorded, under a global bound above n",
        env: &[],
        run: failed_relays,
    },
    // The relay of automatic mode: each address is searched among the services. 4n stays within the 1,000 addresses
    // a body may hold before it is relayed as it came (`relay::MAX_RELAY_ADDRESSES`).
    Family {
        name: "relay-addresses",
        n: 200,
        growth: Growth::Linear,
        about: "a relayed response of n addresses, each reached by one of 20 services, rewritten in automatic mode",
        env: &[],
        run: relay_addresses,
    },
    // Each address is decoded once for the routing, whatever the number of services: the count follows its length.
    // 4n segments of two bytes stay within the 2,048 bytes of an address read (`relay::MAX_RELAY_ADDRESS_LEN`), and are
    // long enough for their cost to outweigh the reading of the 50 services, done once per response.
    Family {
        name: "relay-address-length",
        n: 200,
        growth: Growth::Linear,
        about: "a relayed response of 50 addresses of n segments each, rewritten in automatic mode, reached by the last of 50 services",
        env: &[],
        run: relay_address_length,
    },
    // The services are read once per response, and each address searched among them: at n = 100 the fixed cost of the
    // 50 addresses outweighed that growth too much to show it.
    Family {
        name: "relay-services",
        n: 300,
        growth: Growth::Linear,
        about: "a relayed response of 50 addresses rewritten in automatic mode, among n services that the last ones reach",
        env: &[],
        run: relay_services,
    },
    // 4n stays within the 1,000 rules a document may give.
    Family {
        name: "openapi-operations",
        n: 200,
        growth: Growth::Linear,
        about: "an OpenAPI document of n operations read, whose answers share one schema",
        env: &[],
        run: openapi_operations,
    },
    // 4n stays under the 1,000 schemas past which a body is written with its required fields only.
    Family {
        name: "openapi-fields",
        n: 100,
        growth: Growth::Linear,
        about: "an OpenAPI document of one answer read, whose schema has n fields, all required",
        env: &[],
        run: openapi_fields,
    },
    // The faults of 4n operations stay under MAX_FAULTS_SIZE, past which an import leaves the next ones out.
    Family {
        name: "wsdl-operations",
        n: 35,
        growth: Growth::Linear,
        about: "a WSDL of n operations and their faults read, whose answers share one type",
        env: &[],
        run: wsdl_operations,
    },
    // 4n stays under the 1,000 elements past which an envelope is written with its required ones only.
    Family {
        name: "wsdl-fields",
        n: 100,
        growth: Growth::Linear,
        about: "a WSDL of one operation read, whose answer has n elements, each of a type of its own",
        env: &[],
        run: wsdl_fields,
    },
    Family {
        name: "wsdl-refused",
        n: 100,
        growth: Growth::Linear,
        about: "a WSDL whose port type has n operations no binding takes, for n bindings, and whose answer has ten fields of a type that lists n values, none of which fits",
        env: &[],
        run: wsdl_refused,
    },
];

/// Runs one family at size `n`: `cargo test --features scale-probe --test scale -- probe <family> <n>`.
pub fn run(family: &str, n: usize) -> Result<(), String> {
    let family = FAMILIES
        .iter()
        .find(|f| f.name == family)
        .ok_or_else(|| format!("unknown family {family}"))?;
    (family.run)(n);
    Ok(())
}

/// The only function whose instructions are counted. Never inlined, so that Callgrind sees it by name.
#[inline(never)]
fn measured(work: &mut dyn FnMut()) {
    work();
}

/// Runs `work` once uncounted, then once counted: the first run pays what a process does once (lazy statics, the heap
/// growing to its working size), which is not the growth of the work and made the counts jump from one size to the next.
fn warm_then_measure(work: &mut dyn FnMut()) {
    work();
    measured(work);
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
}

/// A fresh directory for one run, removed when the value is dropped.
struct DataDir(PathBuf);

impl DataDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "mimicway-scale-{}-{}",
            std::process::id(),
            fastrand::u64(..)
        ));
        std::fs::create_dir_all(&dir).expect("data directory");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for DataDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rule(name: &str, method: &str, sub_path: Option<&str>, conditions: Value, body: Value) -> Value {
    json!({
        "name": name, "method": method, "sub_path": sub_path, "action": "mock", "script": null,
        "conditions": conditions,
        "response": {"status": 200, "headers": [], "body": body}
    })
}

/// The rule `i` of a service: its own sub-path and a header condition. The rules before the one a request matches fail
/// on their sub-path; the matching rule reads its condition too.
fn numbered_rule(i: usize) -> Value {
    rule(
        &format!("rule-{i}"),
        "GET",
        Some(&format!("/items/{i}")),
        json!({"all_of": [{"source": {"type": "Header", "key": "x-tenant"},
                           "operator": {"type": "Eq", "value": format!("tenant-{i}")}}]}),
        json!([{"type": "Literal", "value": format!("item {i}")}]),
    )
}

fn service(name: &str, group: Option<&str>, rules: Vec<Value>) -> Value {
    json!({
        "name": name, "listen_path": "", "real_target_url": "", "is_mocked": true,
        "rewrite_directory_urls": false, "group_name": group, "wsdl_mode": "auto",
        "rules": rules
    })
}

fn config(services: Vec<Value>, groups: Vec<Value>) -> MockConfig {
    serde_json::from_value(json!({"services": services, "groups": groups})).expect("configuration")
}

/// `n` services of 4 rules each, ungrouped.
fn config_of_services(n: usize) -> MockConfig {
    let services = (0..n)
        .map(|s| {
            service(
                &format!("svc-{s}"),
                None,
                (0..4).map(numbered_rule).collect(),
            )
        })
        .collect();
    config(services, Vec::new())
}

/// The production router over `config`, with the default limits and browser guard.
fn router(rt: &tokio::runtime::Runtime, dir: &Path, config: MockConfig) -> axum::Router {
    rt.block_on(async {
        let store = MockStore::new(dir.join("mock-config.yaml")).expect("store");
        store.replace(config).await.expect("configuration saved");
        store.flush().await;
        let state = AppState {
            store,
            proxy: crate::engine::ProxyClient::new(),
            sequences: Default::default(),
            request_log: crate::server::request_log::RequestLog::new(),
            states: Default::default(),
            collections: Default::default(),
            situations: Default::default(),
            call_limits: Default::default(),
            callbacks: Default::default(),
            auth_config: Default::default(),
            sign_in: None,
            api_tokens: Default::default(),
            script_engine: crate::engine::script::ScriptEngine::new(),
            ping_cache: crate::server::ping::PingCache::new(),
            observation: crate::server::observation::ObservationState::new(),
            #[cfg(feature = "messaging-kafka")]
            messaging: crate::messaging::MessagingState {
                message_log: crate::messaging::message_log::MessageLog::new(),
                reply_topic: None,
                publisher: crate::messaging::consumer::Publisher::None,
            },
            #[cfg(feature = "tcp-mock")]
            tcp_runtime: crate::tcp::TcpRuntime::load_and_spawn(
                dir,
                std::net::Ipv4Addr::LOCALHOST.into(),
            )
            .await,
        };
        crate::server::build_router_with(
            state,
            ui_files::UiSource::Directory(dir.join("ui")),
            browser_guard::BrowserGuard::new(""),
            limits::Limits::default(),
        )
    })
}

fn get(path: &str, headers: &[(&str, &str)]) -> axum::http::Request<Body> {
    let mut request = axum::http::Request::get(path).header("host", "127.0.0.1:7342");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.body(Body::empty()).expect("request")
}

/// Sends `request` and reads the whole response; panics unless it is a 200, so that a family never measures an error
/// page.
async fn send(app: &axum::Router, request: axum::http::Request<Body>) -> Vec<u8> {
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    assert_eq!(
        status,
        200,
        "the probe expects a mocked answer: {}",
        String::from_utf8_lossy(&body)
    );
    body.to_vec()
}

fn rules(n: usize) {
    let dir = DataDir::new();
    let rt = runtime();
    let app = router(
        &rt,
        dir.path(),
        config(
            vec![service("svc", None, (0..n).map(numbered_rule).collect())],
            Vec::new(),
        ),
    );
    let last = n - 1;
    let tenant = format!("tenant-{last}");
    let path = format!("/svc/items/{last}");
    warm_then_measure(&mut || {
        let body = rt.block_on(send(&app, get(&path, &[("x-tenant", &tenant)])));
        black_box(body);
    });
}

fn services(n: usize) {
    let dir = DataDir::new();
    let rt = runtime();
    let groups = (0..n)
        .map(|g| json!({"name": format!("group-{g}"), "code": format!("g{g}")}))
        .collect();
    let services = (0..n)
        .map(|s| {
            service(
                &format!("svc-{s}"),
                Some(&format!("group-{s}")),
                vec![numbered_rule(0)],
            )
        })
        .collect();
    let app = router(&rt, dir.path(), config(services, groups));
    let last = n - 1;
    let path = format!("/g{last}/svc-{last}/items/0");
    warm_then_measure(&mut || {
        let body = rt.block_on(send(&app, get(&path, &[("x-tenant", "tenant-0")])));
        black_box(body);
    });
}

fn requests(n: usize) {
    let dir = DataDir::new();
    let rt = runtime();
    let app = router(
        &rt,
        dir.path(),
        config(
            vec![service("svc", None, (0..20).map(numbered_rule).collect())],
            Vec::new(),
        ),
    );
    let calls: Vec<(String, String)> = (0..n)
        .map(|i| {
            (
                format!("/svc/items/{}", i % 20),
                format!("tenant-{}", i % 20),
            )
        })
        .collect();
    warm_then_measure(&mut || {
        rt.block_on(async {
            for (path, tenant) in &calls {
                black_box(send(&app, get(path, &[("x-tenant", tenant)])).await);
            }
        });
    });
}

fn conflicts(n: usize) {
    let rules: Vec<crate::models::Rule> = (0..n)
        .map(|i| serde_json::from_value(numbered_rule(i)).expect("rule"))
        .collect();
    let others: Vec<OtherRuleConflictInput> = rules
        .iter()
        .map(|r| OtherRuleConflictInput {
            only_in: None,
            name: &r.name,
            method: &r.method,
            sub_path: &r.sub_path,
            conditions: &r.conditions,
        })
        .collect();
    // A draft with a parameter in its sub-path, that every rule's path could overlap: each pair is really compared.
    let sub_path = Some("/items/:id".to_string());
    let conditions = ConditionGroup::default();
    let draft = RuleConflictDraft {
        only_in: None,
        method: "GET",
        sub_path: &sub_path,
        conditions: &conditions,
    };
    warm_then_measure(&mut || {
        black_box(MatchEngine::find_rule_conflicts(
            &draft,
            &others,
            others.len() / 2,
        ));
    });
}

fn automatic_rules(n: usize) {
    let root = crate::models::ObservationRef {
        name: "svc".into(),
        group_name: None,
    };
    let wanted: Vec<crate::server::automatic::WantedRule> = (0..n)
        .map(|i| {
            let mut rule: crate::models::Rule =
                serde_json::from_value(numbered_rule(i)).expect("rule");
            let path = format!("/items/{i:03}/lines/of/a/path");
            rule.sub_path = Some(path.clone());
            (("GET".into(), path, None), format!("rule {i:03}"), rule)
        })
        .collect();
    let mut service: crate::models::Service =
        serde_json::from_value(service("svc", None, Vec::new())).expect("service");
    let half: Vec<_> = wanted.iter().skip(1).step_by(2).cloned().collect();
    service.rules = crate::server::automatic::merged(&service, &half, &root).0;
    warm_then_measure(&mut || {
        let (rules, _) = crate::server::automatic::merged(&service, &wanted, &root);
        assert_eq!(rules.len(), n);
        black_box(rules);
    });
}

fn explanations(n: usize) {
    let rules: Vec<crate::models::Rule> = (0..n)
        .map(|i| serde_json::from_value(numbered_rule(i)).expect("rule"))
        .collect();
    let pairs = || (0..10).map(|i| (format!("f{i}"), format!("v{i}")));
    let req = crate::engine::RequestData {
        tables: Default::default(),
        state: None,
        query_params: pairs().collect(),
        headers: pairs().collect(),
        body: b"{}".to_vec(),
        content_type: Some("application/json".into()),
        path_params: Default::default(),
        method: "GET".into(),
        remaining_path: "/items/none".into(),
    };
    warm_then_measure(&mut || {
        black_box(crate::engine::explanation::explain(
            &rules, None, &req, true,
        ));
    });
}

fn load(n: usize) {
    let dir = DataDir::new();
    let yaml = yaml_serde::to_string(&config_of_services(n)).expect("yaml");
    std::fs::write(MockStore::config_file(dir.path()), yaml).expect("configuration file");
    let rt = runtime();
    warm_then_measure(&mut || {
        let store = rt
            .block_on(MockStore::load_or_init(dir.path()))
            .expect("load");
        black_box(store);
    });
}

fn save(n: usize) {
    save_one_change(&config_of_services(n), |c| {
        c.services[0].rules[0].name = "renamed".into()
    });
}

fn save_shared(n: usize) {
    let mut config = config_of_services(n);
    for (at, service) in config.services.iter_mut().enumerate() {
        for (place, rule) in service.rules.iter_mut().enumerate() {
            let body = format!("body {at} {} ", place / 2).repeat(20);
            rule.response.body =
                serde_json::from_value(json!([{"type": "Literal", "value": body}]))
                    .expect("a body");
        }
    }
    save_one_change(&config, |c| c.services[0].rules[0].name = "renamed".into());
}

fn save_differing(n: usize) {
    let rules = (0..n).map(numbered_rule).collect();
    let config = config(vec![service("svc", None, rules)], Vec::new());
    save_one_change(&config, |c| {
        for rule in c.services[0].rules.iter_mut().step_by(2) {
            rule.name.push_str(" renamed");
        }
    });
}

fn save_one_change(config: &MockConfig, change: impl Fn(&mut MockConfig)) {
    let dir = DataDir::new();
    let rt = runtime();
    let store = rt.block_on(async {
        std::fs::write(
            MockStore::config_file(dir.path()),
            yaml_serde::to_string(config).expect("yaml"),
        )
        .expect("configuration file");
        MockStore::load_or_init(dir.path()).await.expect("load")
    });
    // Counted cold: a second change in the same burst would skip the backup, which saving pays.
    measured(&mut || {
        rt.block_on(async {
            let saved = store.update(&change).await.expect("save");
            black_box(saved);
            store.flush().await;
        });
    });
}

fn suggestions(n: usize) {
    let key = |i: usize| ObservationKey {
        group_name: None,
        service_name: "svc".into(),
        method: "GET".into(),
        sub_path: format!("/orders/{i}"),
        operation: None,
    };
    let exchange = |i: usize| {
        ObservedExchange::new(
            HashMap::new(),
            HashMap::from([("accept".to_string(), "application/json".to_string())]),
            b"",
            None,
            200,
            HashMap::from([("content-type".to_string(), "application/json".to_string())]),
            json!({"id": i, "status": "open"}).to_string().as_bytes(),
            Some("application/json".into()),
        )
    };
    let endpoints: Vec<(ObservationKey, Vec<ObservedExchange>)> = (0..n)
        .map(|i| (key(i), (0..3).map(|_| exchange(i)).collect()))
        .collect();
    warm_then_measure(&mut || {
        black_box(crate::server::suggestion::suggest_for_service(&endpoints));
    });
}

fn suggested_people(n: usize) {
    use crate::server::recording::{personal::Seeds, suggested};
    let word = |i: usize| -> String {
        let letter = |d: usize| char::from(b'a' + (i / d % 26) as u8);
        [letter(676), letter(26), letter(1)].iter().collect()
    };
    let exchange = |i: usize| {
        ObservedExchange::new(
            HashMap::from([("email".to_string(), format!("{}@corp.fr", word(i)))]),
            HashMap::new(),
            b"",
            None,
            200,
            HashMap::from([("content-type".to_string(), "application/json".to_string())]),
            json!({"lastName": format!("Du{}", word(i)), "orders": i})
                .to_string()
                .as_bytes(),
            Some("application/json".into()),
        )
    };
    let key = ObservationKey {
        group_name: None,
        service_name: "svc".into(),
        method: "GET".into(),
        sub_path: "/customers".into(),
        operation: None,
    };
    let endpoints = vec![(key, (0..3 * n).map(|i| exchange(i / 3)).collect::<Vec<_>>())];
    let seeds = Seeds::drawn();
    warm_then_measure(&mut || {
        let cleaner = suggested::Cleaner::new(&endpoints, &seeds);
        let mut found = crate::server::suggestion::suggest_to_clean(&endpoints, &cleaner);
        suggested::clean_all(&cleaner, &mut found, &endpoints);
        assert_eq!(found[0].merged, n - 1);
        black_box(found);
    });
}

fn service_states(n: usize) {
    use crate::engine::RequestData;
    use crate::models::{MockConfig, Service};
    use crate::server::states::{self, ServiceStates};
    use crate::store::ConfigChange;
    let service = |i: usize| -> Service {
        serde_json::from_value(json!({
            "name": format!("s{i}"), "listen_path": "", "real_target_url": "", "is_mocked": true,
            "group_name": null, "wsdl_mode": "auto",
            "rules": [{
                "name": "r", "method": "GET", "sub_path": "/", "action": "mock", "script": null,
                "state": {"only_in": "start", "go_to": "done"},
                "conditions": {"all_of": [], "any_of": []},
                "response": {"status": 200, "headers": [], "body": []}
            }]
        }))
        .unwrap()
    };
    let before = MockConfig {
        services: (0..n).map(service).collect(),
        groups: vec![],
    };
    let mut after = before.clone();
    after.services[0].fake_data_locale = Some("fr-FR".into());
    let request = RequestData {
        tables: Default::default(),
        query_params: HashMap::new(),
        headers: HashMap::new(),
        body: Vec::new(),
        content_type: None,
        path_params: HashMap::new(),
        method: "GET".into(),
        remaining_path: "/".into(),
        state: None,
    };
    warm_then_measure(&mut || {
        let states = ServiceStates::default();
        for service in &before.services {
            let may_answer = states::may_answer(&service.rules, &request);
            assert!(states.choose(service, may_answer, |_| true).1.is_some());
        }
        states.follow(&ConfigChange::Edited {
            before: &before,
            after: &after,
        });
        assert_eq!(states.current(&after.services[0]), "start");
        assert_eq!(states.current(&after.services[n - 1]), "done");
    });
}

fn collection_items(n: usize) {
    use crate::models::Service;
    use crate::server::collections::{Call, Collections};
    let service: Service = serde_json::from_value(json!({
        "name": "s", "listen_path": "", "real_target_url": "", "is_mocked": true, "group_name": null,
        "wsdl_mode": "auto", "rules": [], "collections": [{"path": "/orders/{id}"}]
    }))
    .unwrap();
    warm_then_measure(&mut || {
        let collections = Collections::default();
        let ask = |method, path: &str| {
            let call = Call::of(&service, method, path, b"{\"status\": \"new\"}").unwrap();
            collections.answer(&service, &Default::default(), call, true)
        };
        for i in 1..=n {
            assert_eq!(ask("POST", "/orders").status, 201);
            let item = format!("/orders/{i}");
            assert_eq!(ask("GET", &item).status, 200);
            assert_eq!(ask("PATCH", &item).status, 200);
        }
        black_box(ask("GET", "/orders"));
    });
}

fn table_rows(n: usize) {
    let rows = (0..n).map(|i| vec![format!("c{i}"), format!("name {i}")]);
    let columns = vec!["id".to_string(), "name".to_string()];
    let rows: Vec<_> = rows.collect();
    let rules: Vec<Rule> = ["x", "y", "z", "none", "id"]
        .iter()
        .map(|parameter| {
            let conditions = json!({"all_of": [{
                "source": {"type": "QueryParam", "key": parameter},
                "operator": {"type": "InTable", "value": {"table": "t", "column": "id"}}
            }], "any_of": []});
            serde_json::from_value(json!({
                "name": parameter, "method": "GET", "sub_path": null, "action": "mock", "script": null,
                "conditions": conditions, "response": {"status": 200, "headers": [], "body": []}
            }))
            .unwrap()
        })
        .collect();
    warm_then_measure(&mut || {
        // Never read before.
        let table = crate::models::Table::new("t", columns.clone(), rows.clone());
        let tables = crate::models::TablesInReach::from(crate::models::Tables::from(vec![table]));
        for (i, own) in rows.iter().enumerate() {
            let request = RequestData {
                tables: tables.clone(),
                state: None,
                query_params: ["x", "id"]
                    .map(|k| (k.into(), format!("{}{i}", if k == "x" { "" } else { "c" })))
                    .into(),
                headers: HashMap::new(),
                body: Vec::new(),
                content_type: None,
                path_params: HashMap::new(),
                method: "GET".into(),
                remaining_path: String::new(),
            };
            let (rule, params) = MatchEngine::first_match(&rules, &request).unwrap();
            let row = MatchEngine::row_of(&rule.conditions, &request, &params).unwrap();
            assert_eq!(row.get("name").len(), own[1].len());
        }
    });
}

fn suggested_shapes(n: usize) {
    use crate::server::recording::{personal::Seeds, suggested};
    let endpoints: Vec<_> = (0..n)
        .map(|i| {
            let segment = |bit: usize| match i >> bit & 1 {
                0 => "/zeph@corp.fr",
                _ => "/w",
            };
            let key = ObservationKey {
                group_name: None,
                service_name: "svc".into(),
                method: "GET".into(),
                sub_path: (0..12).map(segment).collect(),
                operation: None,
            };
            let exchange = ObservedExchange::new(
                HashMap::new(),
                HashMap::new(),
                b"",
                None,
                200,
                HashMap::new(),
                format!("A{i}").as_bytes(),
                Some("text/plain".into()),
            );
            (key, vec![exchange; 3])
        })
        .collect();
    let seeds = Seeds::drawn();
    warm_then_measure(&mut || {
        let cleaner = suggested::Cleaner::new(&endpoints, &seeds);
        let mut found = crate::server::suggestion::suggest_to_clean(&endpoints, &cleaner);
        suggested::clean_all(&cleaner, &mut found, &endpoints);
        assert!(found.len() >= n / 2, "{}", found.len());
        black_box(found);
    });
}

fn suggested_routes(n: usize) {
    use crate::server::recording::{personal::Seeds, suggested};
    let word = |i: usize| -> String {
        let letter = |d: usize| char::from(b'a' + (i / d % 26) as u8);
        [letter(676), letter(26), letter(1)].iter().collect()
    };
    // Each kind has fields of its own, or they would be one route.
    let observed = |sub_path: String, kind: &str, answer: &str| {
        let key = ObservationKey {
            group_name: None,
            service_name: "svc".into(),
            method: "GET".into(),
            sub_path,
            operation: None,
        };
        let exchange = ObservedExchange::new(
            HashMap::from([("lastName".to_string(), "Dupontel".to_string())]),
            HashMap::new(),
            b"",
            None,
            200,
            HashMap::new(),
            json!({kind: answer}).to_string().as_bytes(),
            Some("application/json".into()),
        );
        (key, vec![exchange; 3])
    };
    let endpoints: Vec<_> = (0..n)
        .flat_map(|i| {
            let kind = word(i);
            [
                observed(format!("/{kind}/Dupontel"), &kind, "name"),
                observed(format!("/{kind}/zeph@corp.fr"), &kind, "mail"),
                observed(format!("/{kind}/1"), &kind, "one"),
                observed(format!("/{kind}/2"), &kind, "two"),
            ]
        })
        .collect();
    let seeds = Seeds::drawn();
    warm_then_measure(&mut || {
        let cleaner = suggested::Cleaner::new(&endpoints, &seeds);
        let mut found = crate::server::suggestion::suggest_to_clean(&endpoints, &cleaner);
        suggested::clean_all(&cleaner, &mut found, &endpoints);
        assert_eq!(found.len(), 3 * n);
        black_box(found);
    });
}

fn suggested_rules(n: usize) {
    use crate::server::recording::{personal::Seeds, suggested};
    let observed = |sub_path: String, kinds: std::ops::Range<usize>| {
        let key = ObservationKey {
            group_name: None,
            service_name: "svc".into(),
            method: "POST".into(),
            sub_path,
            operation: None,
        };
        let exchange = |kind| {
            ObservedExchange::new(
                HashMap::from([("lastName".to_string(), "Dupontel".to_string())]),
                HashMap::new(),
                json!({"kind": format!("k{kind}")}).to_string().as_bytes(),
                Some("application/json".into()),
                200,
                HashMap::new(),
                format!("answer {kind}").as_bytes(),
                Some("text/plain".into()),
            )
        };
        (key, kinds.map(exchange).collect::<Vec<_>>())
    };
    let mut endpoints: Vec<_> = (0..n)
        .map(|i| observed(format!("/customers/p{i}@corp.fr"), 8 * i..8 * i + 8))
        .collect();
    let (person, mut calls) = observed("/Dupontel/q@corp.fr".into(), 8 * n..8 * n + 1);
    calls.extend([calls[0].clone(), calls[0].clone()]);
    endpoints.push((person, calls));
    let seeds = Seeds::drawn();
    warm_then_measure(&mut || {
        let cleaner = suggested::Cleaner::new(&endpoints, &seeds);
        let mut found = crate::server::suggestion::suggest_to_clean(&endpoints, &cleaner);
        suggested::clean_all(&cleaner, &mut found, &endpoints);
        let routes: Vec<_> = found.iter().map(|s| &s.sub_path).collect();
        assert_eq!(found.len(), 2, "{routes:?}");
        black_box(found);
    });
}

fn linked_backends(n: usize) {
    use crate::server::suggestion::links;
    let body: String = (0..n)
        .map(|i| format!("<url>http://h{}.test/p{i}/x</url>", i / 20))
        .collect();
    let endpoints = vec![(
        ObservationKey {
            group_name: None,
            service_name: "svc".into(),
            method: "GET".into(),
            sub_path: "/lookup".into(),
            operation: None,
        },
        vec![ObservedExchange::new(
            HashMap::new(),
            HashMap::new(),
            b"",
            None,
            200,
            HashMap::from([("content-type".to_string(), "text/xml".to_string())]),
            body.as_bytes(),
            Some("text/xml".into()),
        )],
    )];
    let covers = links::Covers::from_config(&MockConfig::empty());
    let taken = std::collections::BTreeSet::new();
    warm_then_measure(&mut || {
        black_box(links::linked_backends(&endpoints, &covers, None, &taken));
    });
}

/// A configuration of `count` proxy services, `h{i}.test` the host of the target of service `i`.
fn relay_config(count: usize) -> MockConfig {
    let services: Vec<Value> = (0..count)
        .map(|i| {
            json!({
                "name": format!("s{i}"), "listen_path": "", "real_target_url": format!("http://h{i}.test/ws"),
                "is_mocked": false, "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto",
                "rules": []
            })
        })
        .collect();
    serde_json::from_value(json!({ "services": services, "groups": [] })).expect("configuration")
}

/// What the relay of automatic mode does for one response, the services read from the configuration as it does: the
/// addresses no service reaches looked for (`server::automatic::cover_response`; here every one is reached), then the
/// rewriting.
fn relay_rewrite(config: &MockConfig, body: &str) {
    use crate::server::suggestion::links;
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        "host",
        axum::http::HeaderValue::from_static("mimic.test:7342"),
    );
    let own = links::relay::OwnBase::of_request(&headers);
    let mut response_headers = axum::http::HeaderMap::from_iter([(
        axum::http::header::CONTENT_TYPE,
        "text/xml".parse().unwrap(),
    )]);
    // One reading of the services for both steps (the relay reads them twice, a cost that does not grow with the
    // addresses and would only hide their growth).
    let covers = links::Covers::from_config(config);
    if let Some(own) = &own {
        black_box(links::relay::uncovered_targets(
            axum::http::StatusCode::OK,
            &response_headers,
            Some(body.as_bytes()),
            &covers,
            own,
            crate::server::automatic::MAX_SERVICES_PER_OBSERVATION,
        ));
    }
    black_box(links::relay::rewrite_response(
        axum::http::StatusCode::OK,
        &mut response_headers,
        Some(body.as_bytes()),
        &covers,
        own.as_ref(),
        usize::MAX,
    ));
}

fn relay_addresses(n: usize) {
    let config = relay_config(20);
    let body: String = (0..n)
        .map(|i| format!("<url>http://h{}.test/ws/op{i}</url>", i % 20))
        .collect();
    warm_then_measure(&mut || relay_rewrite(&config, &body));
}

fn relay_address_length(n: usize) {
    let config = relay_config(50);
    let tail = "/a".repeat(n);
    let body: String = (0..50)
        .map(|i| format!("<url>http://h49.test/ws/op{i}{tail}</url>"))
        .collect();
    warm_then_measure(&mut || relay_rewrite(&config, &body));
}

fn relay_services(n: usize) {
    let config = relay_config(n);
    let body: String = (0..50)
        .map(|i| format!("<url>http://h{}.test/ws/op{i}</url>", n - 1 - i % 5))
        .collect();
    warm_then_measure(&mut || relay_rewrite(&config, &body));
}

fn suggestion_bodies(n: usize) {
    let kinds = ["a", "b", "c"];
    let xml = |kind: &str| {
        let mut body = String::from(
            "<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap:Body>\
             <o:Book xmlns:o=\"urn:o\">",
        );
        body.push_str(&format!("<o:kind>{kind}</o:kind>"));
        for j in 0..n {
            let group = j % 10;
            body.push_str(&format!("<o:g{group}><o:f{j}>v{j}</o:f{j}></o:g{group}>"));
        }
        body.push_str("</o:Book></soap:Body></soap:Envelope>");
        body
    };
    let json = |kind: &str| {
        let lines: Vec<Value> = (0..n).map(|j| json!({ format!("f{j}"): j })).collect();
        json!({ "kind": kind, "lines": lines }).to_string()
    };
    let call = |request: String, kind: &str| {
        ObservedExchange::new(
            HashMap::new(),
            HashMap::new(),
            request.as_bytes(),
            None,
            200,
            HashMap::new(),
            // The answer depends on the kind without repeating it: one rule per kind.
            format!(
                "<booked>{}</booked>",
                kind.len() + kind.as_bytes()[0] as usize
            )
            .as_bytes(),
            Some("text/xml".into()),
        )
    };
    let key = |path: &str| ObservationKey {
        group_name: None,
        service_name: "svc".into(),
        method: "POST".into(),
        sub_path: path.into(),
        operation: None,
    };
    let endpoints = vec![
        (
            key("/ws/booking"),
            (0..6)
                .map(|i| call(xml(kinds[i % 3]), kinds[i % 3]))
                .collect(),
        ),
        (
            key("/api/v1/orders"),
            (0..6)
                .map(|i| call(json(kinds[i % 3]), kinds[i % 3]))
                .collect(),
        ),
    ];
    warm_then_measure(&mut || {
        let suggestions = crate::server::suggestion::suggest_for_service(&endpoints);
        // The SOAP operation's rules are `Rules` (an operation is beyond what 0.5.0 said), the JSON route's
        // `Conditional`.
        let decided = suggestions.iter().all(|s| {
            matches!(
                s.outcome,
                crate::server::suggestion::Suggestion::Conditional { .. }
                    | crate::server::suggestion::Suggestion::Rules { .. }
            )
        });
        assert!(
            suggestions.len() == 2 && decided,
            "one rule per kind on each route: {:?}",
            suggestions
                .iter()
                .map(|s| (&s.sub_path, &s.operation, s.sample_count))
                .collect::<Vec<_>>()
        );
        black_box(suggestions);
    });
}

fn suggestion_lists(n: usize) {
    let call = |c: usize| {
        let items = n + c % 3;
        let slots: String = (0..items)
            .map(|j| {
                format!(
                    "<o:slot><o:date>2026-{c:02}-{j:04}</o:date><o:type>T{}</o:type></o:slot>",
                    j % 7
                )
            })
            .collect();
        let blocks: String = (0..items)
            .map(|j| {
                format!(
                    "<booked><date>2026-{c:02}-{j:04}</date><type>T{}</type></booked>",
                    j % 7
                )
            })
            .collect();
        ObservedExchange::new(
            HashMap::new(),
            HashMap::new(),
            format!(
                "<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap:Body>\
                 <o:Book xmlns:o=\"urn:o\"><o:ref>R{c}</o:ref>{slots}</o:Book></soap:Body></soap:Envelope>"
            )
            .as_bytes(),
            None,
            200,
            HashMap::new(),
            format!("<BookResponse><ref>R{c}</ref>{blocks}</BookResponse>").as_bytes(),
            Some("text/xml".into()),
        )
    };
    let endpoints = vec![(
        ObservationKey {
            group_name: None,
            service_name: "svc".into(),
            method: "POST".into(),
            sub_path: "/ws/booking".into(),
            operation: None,
        },
        (0..16).map(call).collect::<Vec<_>>(),
    )];
    warm_then_measure(&mut || {
        let suggestions = crate::server::suggestion::suggest_for_service(&endpoints);
        let listed = matches!(
            suggestions.as_slice(),
            [crate::server::suggestion::EndpointSuggestion {
                outcome: crate::server::suggestion::Suggestion::Rules { rules },
                ..
            }] if rules.len() == 1 && rules[0].list.is_some()
        );
        assert!(listed, "one rule with a script: {suggestions:?}");
        black_box(suggestions);
    });
}

fn suggestion_long_items(n: usize) {
    let call = |c: usize| {
        let items = 1 + c % 3;
        // An item value as long as a run of text that every response holds before they differ: where they differ,
        // every offset of that run is a place the value may start at.
        let run = "a".repeat(n);
        let slots: String = (0..items)
            .map(|j| format!("<o:slot><o:date>{run}</o:date><o:type>T{c}{j}</o:type></o:slot>"))
            .collect();
        let blocks: String = (0..items)
            .map(|j| format!("<booked><date>{run}</date><type>T{c}{j}</type></booked>"))
            .collect();
        ObservedExchange::new(
            HashMap::new(),
            HashMap::new(),
            format!(
                "<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap:Body>\
                 <o:Book xmlns:o=\"urn:o\"><o:ref>R{c}</o:ref>{slots}</o:Book></soap:Body></soap:Envelope>"
            )
            .as_bytes(),
            None,
            200,
            HashMap::new(),
            format!("<BookResponse><note>{run}</note><ref>R{c}</ref>{blocks}</BookResponse>").as_bytes(),
            Some("text/xml".into()),
        )
    };
    let endpoints = vec![(
        ObservationKey {
            group_name: None,
            service_name: "svc".into(),
            method: "POST".into(),
            sub_path: "/ws/booking".into(),
            operation: None,
        },
        (0..6).map(call).collect::<Vec<_>>(),
    )];
    warm_then_measure(&mut || {
        black_box(crate::server::suggestion::suggest_for_service(&endpoints));
    });
}

fn observations(n: usize) {
    assert!(
        crate::server::observation::max_keys() >= n,
        "TRAFFIC_OBSERVATION_MAX_KEYS must stay above the family's sizes"
    );
    // The second pass goes backwards: each endpoint it updates is then as far from the front of the eviction order as
    // from its back, so that a scan from either end costs its length.
    let order: Vec<usize> = (0..n).chain((0..n).rev()).collect();
    let mut batches = vec![observed_calls(&order), observed_calls(&order)];
    warm_then_measure(&mut || {
        let store = crate::server::observation::ObservationStore::new();
        for (key, exchange) in batches.pop().expect("a batch per run") {
            store.record(key, exchange);
        }
        assert_eq!(store.key_count(), n, "no endpoint evicted");
        black_box(store);
    });
}

/// The JSON bodies of `requests` calls, each with `fields` fields of its own values.
fn json_bodies(requests: usize, fields: usize) -> Vec<String> {
    let body = |i: usize| {
        let values: Vec<String> = (0..fields)
            .map(|f| format!(r#""field{f}":"value {i} {f}""#))
            .collect();
        format!("{{{}}}", values.join(","))
    };
    (0..requests).map(body).collect()
}

/// Records one call of one path per body, each with an answer of its own, as the relay does, then plans their rules.
fn record_and_plan(rt: &tokio::runtime::Runtime, content_type: &str, bodies: &[String]) {
    let answers = (0..bodies.len()).map(|i| ("text/plain", format!("answer {i}")));
    record_answers(rt, content_type, bodies, &answers.collect::<Vec<_>>());
}

/// Records each request with its answer, a content type and a body, then plans the rules.
fn record_answers(
    rt: &tokio::runtime::Runtime,
    content_type: &str,
    bodies: &[String],
    answers: &[(&str, String)],
) {
    let state = crate::server::recording::RecordingState::default();
    state.start(None, "recorded");
    // Every name is looked up among those the user chose, once there is one.
    let phone = Some(Some(crate::server::recording::personal::Kind::Phone));
    for chosen in ["rate", "holder.a"] {
        state.choose(None, "recorded", |choices| choices.set(chosen, phone));
    }
    rt.block_on(async {
        for (body, (media, answer)) in bodies.iter().zip(answers) {
            let request = axum::http::Request::post("/recorded/ws")
                .header("content-type", content_type)
                .body(Body::from(body.clone()))
                .expect("a request");
            let mut recorder = state
                .recorder(
                    None,
                    "recorded",
                    "http://backend.example",
                    "/ws",
                    &Default::default(),
                )
                .expect("a recording in progress");
            let sent = recorder.prepare(request);
            axum::body::to_bytes(sent.into_body(), usize::MAX)
                .await
                .expect("the request relayed");
            let mut answer = axum::response::Response::builder()
                .header("content-type", *media)
                .body(Body::from(answer.clone()))
                .expect("an answer");
            answer
                .extensions_mut()
                .insert(crate::engine::RelayedResponse);
            axum::body::to_bytes(recorder.record(answer).into_body(), usize::MAX)
                .await
                .expect("the answer relayed");
        }
    });
    let held = state.snapshot(None, "recorded").expect("the recording");
    assert_eq!(held.entries.len(), bodies.len(), "every request recorded");
    let covers =
        crate::server::suggestion::links::Covers::from_config(&config(Vec::new(), Vec::new()));
    let planned = crate::server::recording::rules::plan(
        &held.entries,
        &held.calls_of,
        &covers,
        &held.seeds,
        &held.choices,
    );
    assert_eq!(planned.rules.len(), bodies.len(), "a rule per request");
    black_box(planned);
}

fn recorded_chosen(n: usize) {
    let rt = runtime();
    let answers = [
        (
            "application/json",
            format!("{{\"rate\":-1.{}}}", "5".repeat(n)),
        ),
        (
            "application/json",
            format!("{{\"a\":{}\"x\"{}}}", "[\"x\",".repeat(n), "]".repeat(n)),
        ),
        (
            "application/json",
            format!(
                "[{}1]",
                "{\"holder\":{\"a\":\"0612345678\"}},".repeat(n / 10)
            ),
        ),
        // Names without a letter nor a digit, which bring nothing to the name of a field.
        (
            "application/json",
            format!(
                "{}1{}",
                "{\"a\":\"x\",\"_\":".repeat(n / 2),
                "}".repeat(n / 2)
            ),
        ),
    ];
    let bodies = json_bodies(answers.len(), 1);
    warm_then_measure(&mut || record_answers(&rt, "application/json", &bodies, &answers));
}

fn recorded_long_names(n: usize) {
    let rt = runtime();
    let name = "n".repeat(n);
    let escaped = format!("\\u006e{name}");
    let answers = [
        (
            "application/json",
            format!("{{\"{name}\":[{}1]}}", "1,".repeat(n)),
        ),
        (
            "application/json",
            format!("{{\"{escaped}\":[{}\"\"]}}", "\"a\",".repeat(n)),
        ),
        (
            "application/json",
            format!("{{\"{name}\":[{}\"\"]}}", "\"a@b.fr\",".repeat(n / 10)),
        ),
        (
            "application/json",
            format!("{{\"{name}\":[{}\"\"]}}", "\"To a@b.fr\",".repeat(n / 10)),
        ),
        (
            "text/xml",
            format!("<{name}>{}</{name}>", "x<b/>".repeat(n)),
        ),
        ("text/plain", format!("/{}?{name}=1", "a/".repeat(n))),
    ];
    let bodies = json_bodies(answers.len(), 1);
    warm_then_measure(&mut || record_answers(&rt, "application/json", &bodies, &answers));
}

fn recordings(n: usize) {
    let rt = runtime();
    let bodies = json_bodies(n, 10);
    warm_then_measure(&mut || record_and_plan(&rt, "application/json", &bodies));
}

/// Each size stays under the fields one body gives (`body_fields::MAX_BODY_FIELDS`).
fn recorded_fields(n: usize) {
    let rt = runtime();
    let bodies = json_bodies(60, n);
    warm_then_measure(&mut || record_and_plan(&rt, "application/json", &bodies));
}

fn recorded_form(n: usize) {
    let rt = runtime();
    let wide: String = (0..5 * n).map(|f| format!("&f{f}=")).collect();
    let bodies: Vec<String> = (0..n)
        .map(|i| format!("a={i}{}", if i == 0 { wide.as_str() } else { "" }))
        .collect();
    let form = "application/x-www-form-urlencoded";
    warm_then_measure(&mut || record_and_plan(&rt, form, &bodies));
}

/// Each answer stays under the size read apart from the relay (`recording::MAX_READ_AT_ONCE`), here and below.
fn recorded_people(n: usize) {
    let rt = runtime();
    let people: Vec<String> = (0..n)
        .map(|i| {
            format!(
                r#"{{"id":{i},"firstName":"Jean{}","lastName":"Dupont","email":"j{i}@corp.fr","phone":"06{i:08}"}}"#,
                "x".repeat(i % 7)
            )
        })
        .collect();
    let answers = [("application/json", format!("[{}]", people.join(",")))];
    let asked = ["{}".to_string()];
    warm_then_measure(&mut || record_answers(&rt, "application/json", &asked, &answers));
}

/// Answers of a hostile backend: whatever the readers of `recording::personal` look for, repeated and never closed.
fn recorded_answers(n: usize) {
    let rt = runtime();
    let pieces = [
        ("application/json", r#"{"a":1,"b":"#),
        ("application/json", "["),
        ("application/json", r#"{"token":""#),
        ("application/json", r#""\u00e9":"#),
        ("text/xml", "<a>"),
        ("text/xml", "<a b='"),
        ("text/xml", "</b>"),
        ("text/xml", "<![CDATA[<a>"),
        ("text/html", "<input name=a value=b>"),
        ("application/x-www-form-urlencoded", "a[b][c]=%40&"),
        ("text/plain", "a@b."),
        ("text/plain", "://a:b@"),
        ("text/plain", "+1 "),
        ("text/plain", "06 "),
        ("text/plain", "FR76 "),
        ("text/plain", "Bearer a1."),
        ("text/plain", "PRIVATE KEY-----"),
    ];
    let answers: Vec<_> = pieces
        .iter()
        .map(|(media, piece)| (*media, piece.repeat(n)))
        .collect();
    let asked: Vec<String> = (0..pieces.len())
        .map(|i| format!("{{\"n\":{i}}}"))
        .collect();
    warm_then_measure(&mut || record_answers(&rt, "application/json", &asked, &answers));
}

fn recorded_text(n: usize) {
    let rt = runtime();
    let pieces = [
        "&",
        "%",
        "\\",
        "<",
        "<a b='c",
        "://",
        "a:",
        "password ",
        "password[",
        "$password:a",
        "bearer ",
        "basic a",
        "eyJ.",
        "&amp;",
        "\u{e9}&",
    ];
    let bodies: Vec<String> = pieces.iter().map(|piece| piece.repeat(n)).collect();
    warm_then_measure(&mut || record_and_plan(&rt, "text/plain", &bodies));
}

/// The bound is given to the store directly rather than through the environment: it has to follow n, at half the
/// endpoints, so that a step that searches the endpoints to evict one grows with n.
fn evictions(n: usize) {
    let order: Vec<usize> = (0..2 * n).collect();
    let mut batches = vec![observed_calls(&order), observed_calls(&order)];
    warm_then_measure(&mut || {
        let store = crate::server::observation::ObservationStore::new();
        for (key, exchange) in batches.pop().expect("a batch per run") {
            store.record_within(key, exchange, n, 8);
        }
        assert_eq!(store.key_count(), n, "the first n endpoints evicted");
        black_box(store);
    });
}

/// The bound follows n, as for `evictions`: a pass over the clients for each newcomer grows with n squared.
fn rate_limited_clients(n: usize) {
    use crate::server::rate_limits::{Client, Rate};
    let clients: Vec<Client> = (0..4 * n)
        .map(|i| Client::Address(std::net::Ipv4Addr::from_bits(i as u32).into()))
        .collect();
    let start = std::time::Instant::now();
    warm_then_measure(&mut || {
        let rate = Rate::remembering(10, n).expect("a limit");
        for (i, client) in clients.iter().enumerate() {
            let now = start + std::time::Duration::from_nanos(i as u64);
            rate.take(client, now).expect("a first call");
        }
        assert!(rate.clients() <= n, "bounded");
        black_box(rate);
    });
}

/// n failed relays, one per service, under a global bound above n: recording one never scans the failures of the
/// others, whatever their number (`TRAFFIC_OBSERVATION_MAX_FAILED_CALLS` may be raised that high).
fn failed_relays(n: usize) {
    let failure = |i: usize| crate::server::observation::FailedCall {
        group_name: None,
        service_name: format!("svc{i}"),
        method: "POST".into(),
        operation: None,
        request: observed_calls(&[0]).remove(0).1,
        cause: crate::engine::FailureCause::Unreachable,
        detail: None,
        status: 502,
        target: "http://backend.test/".into(),
    };
    let mut batches: Vec<Vec<_>> = (0..2).map(|_| (0..n).map(failure).collect()).collect();
    warm_then_measure(&mut || {
        let store = crate::server::observation::ObservationStore::new();
        for call in batches.pop().expect("a batch per run") {
            store.record_failure_within(call, usize::MAX);
        }
        assert_eq!(store.calls(None, "svc0").len(), 1, "every failure kept");
        black_box(store);
    });
}

/// The bounds are given to the store directly, above 2n, so that every call is kept and listed.
fn observed_calls_listed(n: usize) {
    let order: Vec<usize> = (0..n).collect();
    let failure = crate::server::observation::FailedCall {
        group_name: None,
        service_name: "svc".into(),
        method: "POST".into(),
        operation: None,
        request: observed_calls(&[0]).remove(0).1,
        cause: crate::engine::FailureCause::Unreachable,
        detail: None,
        status: 502,
        target: "http://backend.test/".into(),
    };
    let mut batches: Vec<_> = (0..2)
        .map(|_| (observed_calls(&order), vec![failure.clone(); n]))
        .collect();
    warm_then_measure(&mut || {
        let store = crate::server::observation::ObservationStore::new();
        let (exchanges, failures) = batches.pop().expect("a batch per run");
        for ((key, exchange), failure) in exchanges.into_iter().zip(failures) {
            store.record_within(key, exchange, usize::MAX, 8);
            store.record_failure_within(failure, usize::MAX);
        }
        let calls = store.calls(None, "svc");
        let failures = crate::server::observation::MAX_FAILED_CALLS_PER_SERVICE.min(n);
        assert_eq!(
            calls.len(),
            n + failures,
            "every exchange and the failures of the service's share listed"
        );
        let oldest = calls.last().expect("calls").id;
        black_box(store.call(None, "svc", oldest).expect("the oldest call"));
        black_box(calls);
    });
}

/// One small exchange per endpoint number of `order`, built before the count. One batch serves the warm-up run and
/// another the counted run, each into a store of its own.
fn observed_calls(order: &[usize]) -> Vec<(ObservationKey, ObservedExchange)> {
    let exchange = ObservedExchange::new(
        HashMap::new(),
        HashMap::new(),
        b"",
        None,
        200,
        HashMap::new(),
        b"{}",
        Some("application/json".into()),
    );
    order
        .iter()
        .map(|i| {
            let key = ObservationKey {
                group_name: None,
                service_name: "svc".into(),
                method: "GET".into(),
                sub_path: format!("/orders/{i}"),
                operation: None,
            };
            (key, exchange.clone())
        })
        .collect()
}

fn script(n: usize) {
    let dir = DataDir::new();
    let rt = runtime();
    let source = format!("let m = #{{}}; for i in 0..{n} {{ m[`v${{i}}`] = i * 2; }} m");
    let template: String = (0..n).map(|i| format!("{{{{script.v{i}}}}},")).collect();
    let mut scripted = rule(
        "scripted",
        "GET",
        None,
        json!({}),
        json!([{"type": "Template", "template": template}]),
    );
    scripted["script"] = json!(source);
    let app = router(
        &rt,
        dir.path(),
        config(vec![service("svc", None, vec![scripted])], Vec::new()),
    );
    warm_then_measure(&mut || {
        let body = rt.block_on(send(&app, get("/svc/values", &[])));
        let last = format!(",{},", 2 * (n - 1));
        assert!(
            String::from_utf8_lossy(&body).contains(&last),
            "every value rendered"
        );
        black_box(body);
    });
}

fn openapi_document(operations: usize, fields: usize) -> String {
    let names: Vec<String> = (0..fields).map(|i| format!("field{i}")).collect();
    let properties: serde_json::Map<String, Value> = names
        .iter()
        .map(|name| (name.clone(), json!({"type": "integer"})))
        .collect();
    let paths: serde_json::Map<String, Value> = (0..operations)
        .map(|i| {
            let schema = json!({"$ref": "#/components/schemas/Order"});
            let answer = json!({"content": {"application/json": {"schema": schema}}});
            (
                format!("/orders/{i}"),
                json!({"get": {"responses": {"200": answer}}}),
            )
        })
        .collect();
    let order = json!({"type": "object", "required": names, "properties": properties});
    json!({"openapi": "3.0.0", "paths": paths, "components": {"schemas": {"Order": order}}})
        .to_string()
}

fn read_document(document: &str, operations: usize) {
    warm_then_measure(&mut || {
        let draft = crate::server::openapi::read(document).expect("a document within the bounds");
        assert_eq!(draft.service.rules.len(), operations);
        assert_eq!(draft.skipped.len(), 0, "{:?}", draft.skipped.first());
    });
}

fn openapi_operations(n: usize) {
    read_document(&openapi_document(n, 4), n);
}

fn openapi_fields(n: usize) {
    read_document(&openapi_document(1, n), 1);
}

fn wsdl_document(operations: usize, fields: usize) -> String {
    let each =
        |count: usize, made: &dyn Fn(usize) -> String| (0..count).map(made).collect::<String>();
    let elements = each(operations, &|i| {
        format!(r#"<x:element name="ask{i}"/><x:element name="answer{i}" type="t:Order"/>"#)
    });
    let types = each(fields, &|i| {
        format!(r#"<x:simpleType name="T{i}"><x:restriction base="x:int"/></x:simpleType>"#)
    });
    let inside = each(fields, &|i| {
        format!(r#"<x:element name="field{i}" type="t:T{i}"/>"#)
    });
    let messages = each(operations, &|i| {
        format!(
            r#"<message name="in{i}"><part name="p" element="t:ask{i}"/></message><message name="out{i}"><part name="p" element="t:answer{i}"/></message>"#
        )
    });
    let described = each(operations, &|i| {
        format!(
            r#"<operation name="op{i}"><input message="t:in{i}"/><output message="t:out{i}"/><fault name="Gone" message="t:out{i}"/></operation>"#
        )
    });
    let bound = each(operations, &|i| {
        format!(
            r#"<operation name="op{i}"><s:operation soapAction="urn:op{i}"/><input><s:body/></input><output><s:body/></output></operation>"#
        )
    });
    format!(
        r#"<definitions xmlns="http://schemas.xmlsoap.org/wsdl/" xmlns:s="http://schemas.xmlsoap.org/wsdl/soap/" xmlns:x="http://www.w3.org/2001/XMLSchema" xmlns:t="urn:t" targetNamespace="urn:t"><types><x:schema targetNamespace="urn:t">{elements}{types}<x:complexType name="Order"><x:sequence>{inside}</x:sequence></x:complexType></x:schema></types>{messages}<portType name="port">{described}</portType><binding name="bound" type="t:port"><s:binding/>{bound}</binding></definitions>"#
    )
}

fn read_wsdl(text: String, operations: usize) {
    let files = [crate::server::wsdl::File {
        name: "service.wsdl".into(),
        text,
    }];
    warm_then_measure(&mut || {
        let draft = crate::server::wsdl::read(&files).expect("files within the bounds");
        // Each operation with its fault, and the file itself.
        assert_eq!(draft.service.rules.len(), 2 * operations + 1);
        assert_eq!(draft.skipped.len(), 0, "{:?}", draft.skipped.first());
    });
}

fn wsdl_operations(n: usize) {
    read_wsdl(wsdl_document(n, 4), n);
}

fn wsdl_fields(n: usize) {
    read_wsdl(wsdl_document(1, n), 1);
}

fn wsdl_refused(n: usize) {
    let each =
        |count: usize, made: &dyn Fn(usize) -> String| (0..count).map(made).collect::<String>();
    let values = each(n, &|i| format!(r#"<x:enumeration value="v{i}"/>"#));
    let listed = format!(
        r#"<x:simpleType name="Listed"><x:restriction base="x:string"><x:pattern value="none"/>{values}</x:restriction></x:simpleType><x:complexType name="Order">"#
    );
    let fields = each(10, &|i| {
        format!(r#"<x:element name="listed{i}" type="t:Listed" minOccurs="0"/>"#)
    });
    let unused = each(n, &|i| format!(r#"<operation name="unused{i}"/>"#));
    let bindings = each(n, &|i| {
        format!(r#"<binding name="empty{i}" type="t:port"><s:binding/></binding>"#)
    });
    let text = wsdl_document(1, 1)
        .replace(r#"<x:complexType name="Order">"#, &listed)
        .replace("</x:sequence>", &format!("{fields}</x:sequence>"))
        .replace("</portType>", &format!("{unused}</portType>{bindings}"));
    let files = [crate::server::wsdl::File {
        name: "service.wsdl".into(),
        text,
    }];
    warm_then_measure(&mut || {
        let draft = crate::server::wsdl::read(&files).expect("files within the bounds");
        assert_eq!(draft.service.rules.len(), 3);
        assert_eq!(draft.skipped.len(), 20, "{:?}", draft.skipped.first());
    });
}
