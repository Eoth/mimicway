//! Every route that changes what is kept writes one entry, which names its caller, its call and what it changed: each is
//! called once, on a server of its own, with authentication on. The routes come from the source of `routes()`: one
//! added tomorrow fails `every_route_that_writes_has_its_case` until it is here. That the others write none, and that no
//! change goes without its entry whatever the route answers, is judged in `identity_tests.rs`.
use crate::auth::test_realm::FakeRealm;
use crate::models::{AutomaticMark, MockConfig, ObservationRef, Service};
use crate::server::automatic::service_fingerprint;
use crate::server::test_support::{mock_service, serve, temp_data_dir, test_state};
use reqwest::Method;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The routes that change nothing that is kept: they read, sign in, or move what the calls to the services move.
const KEPT_NOWHERE: [(&str, &str); 24] = [
    ("POST", "/auth/login"),
    ("POST", "/auth/validate"),
    ("POST", "/auth/start"),
    ("POST", "/auth/finish"),
    ("POST", "/auth/logout"),
    ("POST", "/script/validate"),
    ("POST", "/rule-test"),
    ("POST", "/rule-explanation"),
    ("POST", "/rule-conflicts"),
    ("POST", "/config/compare"),
    ("POST", "/import/openapi"),
    ("POST", "/import/wsdl"),
    ("DELETE", "/logs"),
    ("POST", "/verify"),
    ("POST", "/runtime/reset"),
    ("PUT", "/groups/{name}/situation"),
    ("POST", "/messaging/simulate"),
    // Of `MOCKS_DIR` alone: `mock_files/tests.rs`.
    ("POST", "/config/reload"),
    // A file is told by the rule that names it.
    ("POST", "/files"),
    ("PUT", "{service}/state"),
    ("POST", "{service}/collections/reset"),
    ("POST", "{service}/ping"),
    ("POST", "{service}/drift"),
    ("PUT", "{service}/recording/fields"),
];
/// The same, which turn on or off what watches a service.
const WATCHING: [(&str, &str); 4] = [
    ("POST", "{service}/observe"),
    ("DELETE", "{service}/observe"),
    ("POST", "{service}/recording"),
    ("DELETE", "{service}/recording"),
];

/// A route, its path with names, its body, and what the entry says: `did kind name`.
type Case = (&'static str, &'static str, String, Value, &'static str);

/// The routes of a service, `{service}` being the service out of any group, then the one of a group.
fn of_a_service() -> [(&'static str, &'static str, Value, &'static str); 6] {
    let service = |rules: Value| {
        let mut one = serde_json::to_value(mock_service("one", "other")).unwrap();
        one["rules"] = rules;
        one
    };
    [
        ("PUT", "", service(json!([])), "changed service one"),
        ("DELETE", "", Value::Null, "removed service one"),
        (
            "PUT",
            "/toggle",
            json!({"is_mocked": false}),
            "changed service one",
        ),
        (
            "PUT",
            "/rules/reorder",
            json!({"order": ["second", "any"]}),
            "changed service one",
        ),
        (
            "POST",
            "/recording/save",
            json!({"replace": true}),
            "changed service one",
        ),
        ("POST", "/observe/undo", Value::Null, "removed service made"),
    ]
}

fn cases() -> Vec<Case> {
    let group = json!({"name": "team", "code": "tmaaa", "admins": ["root"], "members": ["bob"]});
    let mut other = group.clone();
    (other["name"], other["code"]) = (json!("crew"), json!("crewa"));
    let mut all: Vec<Case> = vec![
        (
            "PUT",
            "/config",
            "/config".into(),
            json!({"services": [], "groups": []}),
            "removed group team",
        ),
        (
            "DELETE",
            "/config/reset",
            "/config/reset".into(),
            Value::Null,
            "removed group team",
        ),
        (
            "POST",
            "/config/restore/{filename}",
            "/config/restore/{backup}".into(),
            Value::Null,
            "removed group team",
        ),
        (
            "POST",
            "/services",
            "/services".into(),
            serde_json::to_value(mock_service("new", "")).unwrap(),
            "created service new",
        ),
        (
            "POST",
            "/groups",
            "/groups".into(),
            other.clone(),
            "created group crew",
        ),
        (
            "PUT",
            "/groups/{name}",
            "/groups/team".into(),
            other,
            "changed group crew",
        ),
        (
            "DELETE",
            "/groups/{name}",
            "/groups/team".into(),
            Value::Null,
            "removed group team",
        ),
        (
            "PUT",
            "/groups/{name}/members",
            "/groups/team/members".into(),
            json!({"admins": ["root"], "members": ["zoe"]}),
            "changed group team",
        ),
        (
            "PUT",
            "/groups/{name}/tables",
            "/groups/team/tables".into(),
            json!({"tables": [{"name": "t", "columns": ["a"], "rows": [["1"]]}]}),
            "changed group team",
        ),
        (
            "PUT",
            "/groups/{name}/situations",
            "/groups/team/situations".into(),
            json!({"situations": [{"name": "s", "steps": []}]}),
            "changed group team",
        ),
        (
            "POST",
            "/tokens",
            "/tokens".into(),
            json!({"name": "cd", "scope": "admin", "expires_in_days": 1}),
            "created token cd",
        ),
        (
            "DELETE",
            "/tokens/{name}",
            "/tokens/ci".into(),
            Value::Null,
            "removed token ci",
        ),
    ];
    for (method, rest, body, said) in of_a_service() {
        let mut grouped = body.clone();
        if grouped.get("group_name").is_some() {
            grouped["group_name"] = json!("team");
        }
        for (root, path, body) in [
            ("/services/{name}", "/services/one", body),
            (
                "/groups/{group}/services/{name}",
                "/groups/team/services/one",
                grouped,
            ),
        ] {
            let pattern: &'static str = Box::leak(format!("{root}{rest}").into_boxed_str());
            all.push((method, pattern, format!("{path}{rest}"), body, said));
        }
    }
    if cfg!(feature = "tcp-mock") {
        let service = |name: &str| {
            let port = crate::test_ports::reserve_port();
            json!({"name": name, "listen_port": port, "rules": []})
        };
        all.extend([
            (
                "POST",
                "/tcp/services",
                "/tcp/services".into(),
                service("line"),
                "created tcp_service line",
            ),
            (
                "PUT",
                "/tcp/services/{name}",
                "/tcp/services/wire".into(),
                service("cable"),
                "changed tcp_service cable",
            ),
            (
                "DELETE",
                "/tcp/services/{name}",
                "/tcp/services/wire".into(),
                Value::Null,
                "removed tcp_service wire",
            ),
        ]);
    }
    all
}

#[test]
fn every_route_that_writes_has_its_case() {
    let mut told: BTreeSet<(String, String)> = cases()
        .iter()
        .map(|case| (case.0.into(), case.1.into()))
        .collect();
    for (method, path) in KEPT_NOWHERE.into_iter().chain(WATCHING) {
        for root in ["/services/{name}", "/groups/{group}/services/{name}"] {
            told.insert((method.into(), path.replace("{service}", root)));
        }
    }
    let mut routes = crate::server::api::access_tests::every_route();
    routes.retain(|(method, path)| {
        method != "GET" && (cfg!(feature = "tcp-mock") || !path.starts_with("/tcp/"))
    });
    assert_eq!(routes, told);
}

/// The service `one` in a group and out of any, each with two rules, and the one that automatic observation made for it.
fn given() -> MockConfig {
    let mut services = Vec::new();
    for group in [None, Some("team".to_string())] {
        let mut one = Service {
            group_name: group.clone(),
            real_target_url: "http://127.0.0.1:1".into(),
            ..mock_service("one", "first")
        };
        let mut second = one.rules[0].clone();
        (second.name, second.method) = ("second".into(), "PUT".into());
        one.rules.push(second);
        let mut made = Service {
            group_name: group.clone(),
            rules: Vec::new(),
            ..mock_service("made", "")
        };
        made.automatic = Some(AutomaticMark {
            observation: ObservationRef {
                group_name: group,
                name: "one".into(),
            },
            fingerprint: service_fingerprint(&made),
        });
        services.extend([one, made]);
    }
    let group = json!({"name": "team", "code": "tmaaa", "admins": ["root"], "members": []});
    MockConfig {
        services,
        groups: vec![serde_json::from_value(group).unwrap()],
    }
}

struct Server {
    root: String,
    token: String,
    client: reqwest::Client,
    state: crate::server::AppState,
}

impl Server {
    async fn start(realm: &FakeRealm) -> Self {
        let data_dir = temp_data_dir("audit-api");
        let auth = realm.auth_config(vec!["root".into()]);
        let state = test_state(&data_dir, MockConfig::empty(), auth).await;
        // The first state is the backup to restore.
        let earlier = |cfg: &mut MockConfig| cfg.services.push(mock_service("earlier", ""));
        state.store.update(earlier).await.unwrap();
        state.store.flush().await;
        state.store.replace(given()).await.unwrap();
        let root = serve(crate::server::build_router(state.clone(), &data_dir)).await;
        let server = Self {
            root,
            token: realm.token_for("root"),
            client: reqwest::Client::new(),
            state,
        };
        let ci = json!({"name": "ci", "scope": "admin", "expires_in_days": 1});
        assert_eq!(server.call("POST", "/tokens", ci).await.0, 201);
        if cfg!(feature = "tcp-mock") {
            let port = crate::test_ports::reserve_port();
            let wire = json!({"name": "wire", "listen_port": port, "rules": []});
            assert_eq!(server.call("POST", "/tcp/services", wire).await.0, 201);
        }
        server
    }

    async fn call(&self, method: &str, path: &str, body: Value) -> (u16, String) {
        let method: Method = method.parse().unwrap();
        let request = self
            .client
            .request(method, format!("{}/api{path}", self.root));
        let request = request.bearer_auth(&self.token);
        let request = match body.is_null() {
            true => request,
            false => request.json(&body),
        };
        let answer = request.send().await.unwrap();
        (answer.status().as_u16(), answer.text().await.unwrap())
    }

    async fn entries(&self) -> Vec<Value> {
        let (status, page) = self.call("GET", "/audit?limit=200", Value::Null).await;
        assert_eq!(status, 200, "{page}");
        let mut page: Value = serde_json::from_str(&page).unwrap();
        serde_json::from_value(page["entries"].take()).unwrap()
    }
}

#[tokio::test]
async fn every_call_that_changes_what_is_kept_has_one_entry_that_names_it() {
    let realm = FakeRealm::start().await;
    for (method, pattern, path, body, said) in cases() {
        let server = Server::start(&realm).await;
        let group = pattern.starts_with("/groups/{group}").then_some("team");
        if pattern.ends_with("/recording/save") {
            let recording = path.trim_end_matches("/save");
            let toggle = recording.replace("/recording", "/toggle");
            let on = server.call("PUT", &toggle, json!({"is_mocked": false}));
            assert_eq!(on.await.0, 200, "{pattern}");
            assert_eq!(
                server.call("POST", recording, Value::Null).await.0,
                204,
                "{pattern}"
            );
            server.state.observation.recording.hold_a_call(group, "one");
        }
        if (method, pattern) == ("DELETE", "/groups/{name}") {
            // Its services would take the names of those out of any group.
            let emptied = server.state.store.update(|cfg| cfg.services.clear());
            emptied.await.unwrap();
        }
        let backups = server.state.store.list_backups().await.unwrap();
        let path = path.replace("{backup}", &backups.last().unwrap().filename);
        let before = server.entries().await.len();
        let (status, answer) = server.call(method, &path, body).await;
        assert!(
            (200..300).contains(&status),
            "{method} {path}: {status} {answer}"
        );
        let entries = server.entries().await;
        assert_eq!(entries.len(), before + 1, "{method} {path}");
        let entry = &entries[0];
        assert_eq!(entry["who"], json!({"kind": "user", "name": "root"}));
        assert_eq!(entry["via"], format!("{method} /api{path}"));
        let change = &entry["changes"][0];
        let word = |key: &str| change[key].as_str().unwrap();
        let named = format!("{} {} {}", word("did"), word("kind"), word("name"));
        assert_eq!(named, said, "{method} {path}: {entry}");
        assert!(word("diff").starts_with("@@ "), "{method} {path}: {entry}");
        if said.ends_with("service one") || said.ends_with("service made") {
            assert_eq!(change["group"].as_str(), group, "{method} {path}");
        }
    }
}

#[tokio::test]
async fn a_token_signs_its_changes_and_its_secret_is_in_no_entry() {
    let realm = FakeRealm::start().await;
    let mut server = Server::start(&realm).await;
    let asked = json!({"name": "cd", "scope": "admin", "expires_in_days": 1});
    let (_, made) = server.call("POST", "/tokens", asked).await;
    let made: Value = serde_json::from_str(&made).unwrap();
    let secret = made["secret"].as_str().unwrap().to_string();
    let person = std::mem::replace(&mut server.token, secret.clone());
    assert_eq!(
        server.call("DELETE", "/services/one", Value::Null).await.0,
        204
    );
    server.token = person;
    let (status, whole) = server.call("GET", "/audit/export", Value::Null).await;
    assert_eq!(status, 200);
    assert!(!whole.contains(&secret));
    let digest = ring::digest::digest(&ring::digest::SHA256, secret.as_bytes());
    let digest: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert!(!whole.contains(&digest));
    // The export is what the pages hold, the oldest first.
    let lines: Vec<Value> = whole
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        lines.last().unwrap()["who"],
        json!({"kind": "token", "name": "cd"})
    );
    let mut entries = server.entries().await;
    entries.reverse();
    assert_eq!(lines, entries);
}

#[tokio::test]
async fn someone_called_anonymous_is_somebody() {
    let realm = FakeRealm::start().await;
    let mut server = Server::start(&realm).await;
    let root = std::mem::replace(&mut server.token, realm.token_for("anonymous"));
    let group = json!({"name": "mine", "code": "mineb", "admins": [], "members": []});
    assert_eq!(server.call("POST", "/groups", group).await.0, 201);
    assert_eq!(server.call("GET", "/audit", Value::Null).await.0, 403);
    assert_eq!(
        server.call("GET", "/audit/export", Value::Null).await.0,
        403
    );
    server.token = root;
    let who = json!({"kind": "user", "name": "anonymous"});
    assert_eq!(server.entries().await[0]["who"], who);
}

/// The work that goes on when the client leaves runs in a task of its own, and still answers in the language of the call.
#[cfg(feature = "tcp-mock")]
#[tokio::test]
async fn a_refused_change_is_told_in_the_language_of_its_caller() {
    let realm = FakeRealm::start().await;
    let server = Server::start(&realm).await;
    let port = crate::test_ports::reserve_port();
    let request = server
        .client
        .post(format!("{}/api/tcp/services", server.root))
        .bearer_auth(&server.token)
        .header("accept-language", "fr")
        .json(&json!({"name": "wire", "listen_port": port, "rules": []}));
    let said = request.send().await.unwrap().text().await.unwrap();
    assert!(said.contains("existe déjà"), "{said}");
}
