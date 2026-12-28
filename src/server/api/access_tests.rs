//! Who may call each route of the management API with authentication on: every route of `routes()`, read from its
//! source, is called by each role through the real router with a real token, on a server of its own, and what comes out
//! is the table of the security reviewer's page, in both languages. A route added tomorrow fails here until the page
//! says who may call it. The same calls are then made with each kind of API token, which must be allowed what a person
//! with the same rights is, but for the calls of the second table of that page.
//!
//! A call is refused when it answers 401, 403 or 404 (a service of others is not found, so that its existence is not
//! told). What this does not see: what an allowed call then shows (lists are filtered per user) or accepts (moving a
//! service, automatic observation), judged in `authz_tests.rs`; TCP and Kafka routes in a build without them.
use crate::auth::keycloak::KeycloakClient;
use crate::auth::test_realm::FakeRealm;
use crate::auth::tokens::{ApiToken, Scope};
use crate::models::{Group, MockConfig, Service};
use crate::server::test_support::{serve, temp_data_dir, test_state};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Every (method, path) of `routes()`, read from its source.
pub(super) fn every_route() -> BTreeSet<(String, String)> {
    let source = include_str!("../api.rs");
    let start = source
        .find("pub fn routes() -> Router<AppState> {")
        .expect("routes()");
    let end = start
        + source[start..]
            .find("\n    router\n}")
            .expect("the end of routes()");
    let mut routes = BTreeSet::new();
    for part in source[start..end].split(".route(").skip(1) {
        let path = part.split('"').nth(1).expect("a path");
        // The methods of this route: up to the next route, or the end.
        for (word, method) in [
            ("get(", "GET"),
            ("post(", "POST"),
            ("put(", "PUT"),
            ("delete(", "DELETE"),
            ("delete_route(", "DELETE"),
        ] {
            let found = part
                .match_indices(word)
                .any(|(i, _)| !part[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_'));
            if found {
                routes.insert((method.to_string(), path.to_string()));
            }
        }
    }
    routes
}

/// The roles, each allowed at least what the one before it is, with the name each page gives to "this role and those
/// after it".
const ROLES: [(Caller, &str, &str); 5] = [
    (
        Caller::Nobody,
        "Anyone, without a token",
        "N'importe qui, sans jeton",
    ),
    (
        Caller::Person("dave"),
        "Any signed-in user",
        "Tout utilisateur connecté",
    ),
    (
        Caller::Person("bob"),
        "Members and admins of the group, super-admins",
        "Membres et admins du groupe, super-admins",
    ),
    (
        Caller::Person("alice"),
        "Admins of the group, super-admins",
        "Admins du groupe, super-admins",
    ),
    (Caller::Person("root"), "Super-admins", "Super-admins"),
];

fn service(name: &str, group: Option<&str>) -> Value {
    json!({
        "name": name, "listen_path": "", "real_target_url": "http://127.0.0.1:1", "is_mocked": false,
        "rewrite_directory_urls": false, "group_name": group, "wsdl_mode": "auto", "rules": []
    })
}

fn raw_tcp() -> Value {
    json!({
        "name": "raw", "listen_port": 0,
        "rules": [{"name": "ping", "matcher": {"type": "Any"}, "response_hex": "706f6e67"}]
    })
}

const MINIMAL_OPENAPI: &str =
    r#"{"openapi": "3.0.0", "paths": {"/pets": {"get": {"responses": {"200": {}}}}}}"#;

/// The body a route is called with, one that whoever may call it sees answered by something else than a refusal.
fn body_of(method: &str, path: &str) -> Option<Value> {
    let name = |ungrouped: &str, grouped: &str| {
        if path.starts_with("/groups/") {
            service(grouped, Some("team-a"))
        } else {
            service(ungrouped, None)
        }
    };
    Some(match (method, path.rsplit('/').next().unwrap()) {
        ("GET" | "DELETE", _) | (_, "ping" | "observe" | "undo" | "recording" | "reset") => {
            return None;
        }
        // Without credentials to try: whoever may sign in is told that they are missing.
        ("POST", "login" | "rule-test" | "rule-explanation" | "rule-conflicts") => json!({}),
        ("POST", "config/compare") => json!({"services": [], "groups": []}),
        ("POST", "validate") => json!({"script": "1"}),
        ("POST", "openapi") => json!({"document": MINIMAL_OPENAPI}),
        ("PUT", "config") => json!({"services": [], "groups": []}),
        ("PUT", "toggle") => json!({"is_mocked": true}),
        ("PUT", "fields") => json!({"field": "city", "as": "kept"}),
        ("PUT", "state") => json!({"state": "start"}),
        ("PUT", "reorder") => json!({"order": []}),
        ("PUT", "members") => json!({"admins": ["alice"], "members": []}),
        ("PUT", "tables") => json!({"tables": []}),
        ("PUT", "situations") => json!({"situations": []}),
        ("PUT", "situation") => json!({"situation": null}),
        ("POST", "groups") => {
            json!({"name": "team-b", "code": "tmbbb", "admins": [], "members": []})
        }
        ("PUT", "{name}") if path == "/groups/{name}" => {
            json!({"name": "team-a", "code": "tmaaa", "admins": ["alice"], "members": ["bob"]})
        }
        ("PUT", "{name}") if !path.starts_with("/tcp") => name("orders", "billing"),
        ("POST", "tokens") => {
            json!({"name": "new", "scope": "read", "groups": ["team-a"], "expires_in_days": 1})
        }
        ("POST", "services") if path == "/services" => service("stock", None),
        ("POST", "simulate") => json!({"topic": "t", "payload": "p"}),
        ("POST", "{filename}") => return None,
        ("POST" | "PUT", _) if path.starts_with("/tcp") => raw_tcp(),
        _ => json!({}),
    })
}

#[derive(Clone, Copy)]
enum Caller {
    Nobody,
    Person(&'static str),
    /// A token of this scope, on this group.
    Token(Scope, &'static str),
}

/// Whether `caller` may make this call, on a server started for it alone.
async fn allowed(caller: Caller, method: &str, path: &str, body: Option<&Value>) -> bool {
    let realm = FakeRealm::start().await;
    let auth_config = realm.auth_config(vec!["root".into()]);
    let config = MockConfig {
        services: [("orders", None), ("billing", Some("team-a"))]
            .map(|(name, group)| serde_json::from_value::<Service>(service(name, group)).unwrap())
            .into(),
        groups: vec![
            Group {
                name: "team-a".into(),
                code: "tmaaa".into(),
                admins: vec!["alice".into()],
                members: vec!["bob".into()],
                tables: Default::default(),
                situations: Vec::new(),
            },
            Group {
                name: "team-z".into(),
                code: "tmzzz".into(),
                admins: vec!["zoe".into()],
                members: Vec::new(),
                tables: Default::default(),
                situations: Vec::new(),
            },
        ],
    };
    let data_dir = temp_data_dir("access");
    let mut state = test_state(&data_dir, config.clone(), auth_config.clone()).await;
    state.keycloak = Some(KeycloakClient::new(auth_config));
    let store = state.store.clone();
    let observation = state.observation.clone();
    let tokens = state.api_tokens.clone();
    let made = |name: &str, scope, group: &str| {
        let groups = match scope {
            Scope::Admin => vec![],
            _ => vec![group.to_string()],
        };
        let token = ApiToken::new(name.into(), scope, groups, "root".into(), 1);
        tokens.create(token).unwrap().unwrap()
    };
    made("ci", Scope::Read, "team-a");
    let root = serve(crate::server::build_router(state, &data_dir)).await;
    let client = reqwest::Client::new();

    let mut path = path
        .replace("{group}", "team-a")
        .replace("/groups/{name}", "/groups/team-a")
        .replace("/tokens/{name}", "/tokens/ci")
        .replace("/tcp/services/{name}", "/tcp/services/raw")
        .replace(
            "{name}",
            if path.starts_with("/groups/") {
                "billing"
            } else {
                "orders"
            },
        );
    if path.contains("{filename}") {
        store.replace(MockConfig::empty()).await.unwrap();
        store.flush().await;
        store.replace(config).await.unwrap();
        store.flush().await;
        let backup = store.list_backups().await.unwrap()[0].filename.clone();
        path = path.replace("{filename}", &backup);
    }
    if path.contains("{sha256}") {
        let digest = store.keep_file("a file".into()).await.unwrap();
        path = path.replace("{sha256}", &digest.to_string());
    }
    if path.contains("{id}") {
        let (group, name, call) = if path.starts_with("/groups/") {
            (Some("team-a"), "billing", "/tmaaa/billing/x")
        } else {
            (None, "orders", "/orders/x")
        };
        observation.toggle.enable(
            group,
            name,
            crate::server::observation::ObservationMode::Manual,
        );
        let relayed = client.post(format!("{root}{call}")).send().await.unwrap();
        assert_eq!(relayed.status().as_u16(), 502);
        let id = observation.store.calls(group, name)[0].id.to_string();
        path = path.replace("{id}", &id);
    }
    if path == "/tcp/services/raw" {
        let created = client
            .post(format!("{root}/api/tcp/services"))
            .bearer_auth(realm.token_for("root"))
            .json(&raw_tcp())
            .send()
            .await
            .unwrap();
        assert_eq!(created.status().as_u16(), 201);
    }

    let mut request = client.request(method.parse().unwrap(), format!("{root}/api{path}"));
    // Made last: what comes before may replace the configuration.
    match caller {
        Caller::Nobody => {}
        Caller::Person(name) => request = request.bearer_auth(realm.token_for(name)),
        Caller::Token(scope, group) => request = request.bearer_auth(made("caller", scope, group)),
    }
    if path == "/auth/validate" {
        request = request.json(&json!({"token": realm.token_for("root")}));
    } else if let Some(body) = body {
        request = request.json(body);
    }
    let status = request.send().await.unwrap().status().as_u16();
    ![401, 403, 404].contains(&status)
}

const PAGES: [&str; 2] = [
    include_str!("../../../docs/en/security-review.md"),
    include_str!("../../../docs/fr/security-review.md"),
];

/// The rows of a page's table, `| who | calls |`, between the markers of `section`.
fn documented(page: &str, section: &str) -> Vec<(String, String)> {
    let (_, rest) = page
        .split_once(&format!("<!-- {section}:start -->"))
        .expect("the start marker");
    let (table, _) = rest
        .split_once(&format!("<!-- {section}:end -->"))
        .expect("the end marker");
    table
        .lines()
        .filter(|line| line.starts_with('|'))
        .skip(2)
        .map(|line| {
            let (who, calls) = line.trim_matches('|').split_once('|').expect("two cells");
            (who.trim().to_string(), calls.trim().to_string())
        })
        .collect()
}

fn compiled(path: &str) -> bool {
    (cfg!(feature = "tcp-mock") || !path.starts_with("/tcp/"))
        && (cfg!(feature = "messaging-kafka") || !path.starts_with("/messaging/"))
}

/// Every call to try: its method, its path, its body, and what sets it apart from another of the same route.
fn calls() -> Vec<(String, String, Option<Value>, &'static str)> {
    // A service of a group is created there with the right to manage the group; one of no group needs a super-admin.
    let mut calls: Vec<_> = every_route()
        .into_iter()
        .map(|(method, path)| {
            let body = body_of(&method, &path);
            (method, path, body, "")
        })
        .collect();
    calls.push((
        "POST".into(),
        "/services".into(),
        Some(service("stock", Some("team-a"))),
        " in a group",
    ));
    calls
}

#[tokio::test]
async fn the_reviewers_page_says_who_may_call_each_route() {
    let mut found: BTreeMap<usize, BTreeMap<(String, &str), Vec<String>>> = BTreeMap::new();
    let mut missing = Vec::new();
    for (method, path, body, note) in calls() {
        let least = if compiled(&path) {
            let mut may = Vec::new();
            for (caller, _, _) in ROLES {
                may.push(allowed(caller, &method, &path, body.as_ref()).await);
            }
            assert!(may[4], "{method} {path}: refused to a super-admin too");
            let least = may.iter().position(|allowed| *allowed).unwrap();
            assert!(
                may[least..].iter().all(|allowed| *allowed),
                "{method} {path}: {may:?}, a role is refused what a lesser one may do"
            );
            least
        } else {
            missing.push(path.clone());
            // Super-admins, but the status of Kafka: judged in a build that has the feature.
            if path == "/messaging/status" { 1 } else { 4 }
        };
        found
            .entry(least)
            .or_default()
            .entry((path, note))
            .or_default()
            .push(method);
    }
    for (language, page) in PAGES.into_iter().enumerate() {
        let expected: Vec<(String, String)> = found
            .iter()
            .map(|(least, routes)| {
                let calls: Vec<String> = routes
                    .iter()
                    .map(|((path, note), methods)| {
                        let note = match (language, *note) {
                            (1, " in a group") => " dans un groupe",
                            (_, note) => note,
                        };
                        format!("`{} /api{path}`{note}", methods.join(", "))
                    })
                    .collect();
                let who = [ROLES[*least].1, ROLES[*least].2][language];
                (who.to_string(), calls.join("<br>"))
            })
            .collect();
        let rows: String = expected
            .iter()
            .map(|(who, calls)| format!("| {who} | {calls} |\n"))
            .collect();
        assert!(
            documented(page, "access") == expected,
            "page {language} of docs/*/security-review.md should have these rows (not judged in this build: \
             {missing:?}):\n{rows}"
        );
    }
}

/// What the page says of each scope of token: read, write, admin.
const TOKENS: [[&str; 3]; 2] = [
    [
        "`read`: What a member of its groups may read, by `GET`, and by ",
        "`write`: What an admin of its groups may do, but ",
        "`admin`: What a super-admin may do, but ",
    ],
    [
        "`read` : Ce qu'un membre de ses groupes peut lire, par `GET`, et par ",
        "`write` : Ce que peut faire un admin de ses groupes, sauf ",
        "`admin` : Ce que peut faire un super-admin, sauf ",
    ],
];

#[tokio::test]
async fn a_token_may_do_what_a_person_with_its_rights_may_but_for_the_calls_the_page_names() {
    use Caller::{Nobody, Person, Token};
    let mut apart: [BTreeSet<String>; 3] = Default::default();
    for (method, path, body, note) in calls() {
        if !compiled(&path) {
            continue;
        }
        let may = async |caller| allowed(caller, &method, &path, body.as_ref()).await;
        let call = format!("`{method} /api{path}`");
        let open = may(Nobody).await;
        // In its group a token reads as a member; in another it is anyone who signed in.
        for (group, reader, writer) in [("team-a", "bob", "alice"), ("team-z", "dave", "dave")] {
            let read = may(Token(Scope::Read, group)).await;
            if read && !open && method != "GET" {
                apart[0].insert(call.clone());
            }
            let as_reader = may(Person(reader)).await && (open || method == "GET" || read);
            assert_eq!(read, as_reader, "{call}{note}: read token on {group}");
            let write = may(Token(Scope::Write, group)).await;
            let as_writer = may(Person(writer)).await;
            assert!(!write || as_writer, "{call}{note}: write token on {group}");
            if as_writer && !write {
                apart[1].insert(call.clone());
            }
        }
        let admin = may(Token(Scope::Admin, "")).await;
        if !admin {
            apart[2].insert(call);
        }
    }
    for (language, page) in PAGES.into_iter().enumerate() {
        let rows = TOKENS[language].iter().zip(&apart).map(|(says, calls)| {
            let (scope, says) = says
                .split_once(if language == 0 { ": " } else { " : " })
                .unwrap();
            let calls: Vec<&str> = calls.iter().map(String::as_str).collect();
            (scope.to_string(), format!("{says}{}", calls.join(", ")))
        });
        let expected: Vec<(String, String)> = rows.collect();
        let shown = expected
            .iter()
            .map(|(scope, says)| format!("| {scope} | {says} |\n"));
        assert!(
            documented(page, "tokens") == expected,
            "page {language} of docs/*/security-review.md should have these rows:\n{}",
            shown.collect::<String>()
        );
    }
}
