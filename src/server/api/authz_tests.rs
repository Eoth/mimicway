//! Authorization of the management API with authentication enabled, through the real router and real tokens.
//! Users: `root` is a super-admin; `alice` administers `team-a`, `bob` is a member of it; `carol` administers
//! `team-b`.
use crate::auth::keycloak::KeycloakClient;
use crate::auth::test_realm::FakeRealm;
use crate::models::{Group, MockConfig, Service};
use crate::server::AppState;
use crate::server::test_support::{mock_service, serve, temp_data_dir, test_state};
use reqwest::StatusCode;
use serde_json::{Value, json};

pub(super) struct App {
    root: String,
    realm: FakeRealm,
    client: reqwest::Client,
}

fn group(name: &str, code: &str, admins: &[&str], members: &[&str]) -> Group {
    Group {
        name: name.into(),
        code: code.into(),
        admins: admins.iter().map(|s| s.to_string()).collect(),
        members: members.iter().map(|s| s.to_string()).collect(),
        tables: Default::default(),
        situations: Vec::new(),
    }
}

fn grouped(name: &str, group: &str) -> Service {
    Service {
        group_name: Some(group.into()),
        ..mock_service(name, name)
    }
}

pub(super) async fn start() -> App {
    start_with(None).await
}

/// With `allowed_targets`, the proxy connects only within that `PROXY_ALLOWED_TARGETS` list.
async fn start_with(allowed_targets: Option<&str>) -> App {
    start_on(two_teams(), allowed_targets).await
}

pub(super) async fn start_with_tokens(tokens: crate::auth::tokens::ApiTokens) -> App {
    start_as(two_teams(), |state| state.api_tokens = tokens).await
}

fn two_teams() -> MockConfig {
    MockConfig {
        services: vec![grouped("billing", "team-a"), grouped("stock", "team-b")],
        groups: vec![
            group("team-a", "tmaaa", &["alice"], &["bob"]),
            group("team-b", "tmbbb", &["carol"], &[]),
        ],
    }
}

pub(super) async fn start_on(config: MockConfig, allowed_targets: Option<&str>) -> App {
    let restricted = |state: &mut AppState| {
        if let Some(list) = allowed_targets {
            state.proxy = crate::engine::ProxyClient::restricted(
                crate::engine::AllowedTargets::parse(list).unwrap(),
            );
        }
    };
    start_as(config, restricted).await
}

async fn start_as(config: MockConfig, with: impl FnOnce(&mut AppState)) -> App {
    let realm = FakeRealm::start().await;
    let auth_config = realm.auth_config(vec!["root".into()]);
    let data_dir = temp_data_dir("authz");
    let mut state = test_state(&data_dir, config, auth_config.clone()).await;
    state.keycloak = Some(KeycloakClient::new(auth_config));
    with(&mut state);
    let root = serve(crate::server::build_router(state, &data_dir)).await;
    App {
        root,
        realm,
        client: reqwest::Client::new(),
    }
}

impl App {
    pub(super) fn root(&self) -> &str {
        &self.root
    }

    /// `user` is the name of a person, or the secret of an API token.
    async fn call(
        &self,
        user: &str,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}/api{path}", self.root))
            .bearer_auth(match user.starts_with(crate::auth::tokens::PREFIX) {
                true => user.to_string(),
                false => self.realm.token_for(user),
            });
        if let Some(body) = body {
            request = request.json(&body);
        }
        let resp = request.send().await.unwrap();
        let status = resp.status();
        (status, resp.json().await.unwrap_or(Value::Null))
    }

    pub(super) async fn get(&self, user: &str, path: &str) -> (StatusCode, Value) {
        self.call(user, reqwest::Method::GET, path, None).await
    }

    pub(super) async fn put(&self, user: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(user, reqwest::Method::PUT, path, Some(body))
            .await
    }

    pub(super) async fn post(&self, user: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(user, reqwest::Method::POST, path, Some(body))
            .await
    }

    pub(super) async fn delete(&self, user: &str, path: &str) -> (StatusCode, Value) {
        self.call(user, reqwest::Method::DELETE, path, None).await
    }
}

fn service_json(name: &str, group: Option<&str>) -> Value {
    let mut service = serde_json::to_value(mock_service(name, name)).unwrap();
    service["group_name"] = json!(group);
    service
}

#[tokio::test]
async fn a_service_moves_only_where_its_editor_may_create_services() {
    let app = start().await;
    let path = "/groups/team-a/services/billing";
    // A member edits the service but cannot move it, an admin of team-a cannot push it into team-b nor out of
    // any group.
    let (status, _) = app
        .put("bob", path, service_json("billing", Some("team-a")))
        .await;
    assert_eq!(status, StatusCode::OK);
    for (user, target) in [
        ("bob", Some("team-b")),
        ("alice", Some("team-b")),
        ("alice", None),
    ] {
        let (status, _) = app.put(user, path, service_json("billing", target)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{user} -> {target:?}");
    }
    let (status, _) = app
        .put("root", path, service_json("billing", Some("team-b")))
        .await;
    assert_eq!(status, StatusCode::OK);
}

/// With `PROXY_ALLOWED_TARGETS` set, saving a target looks its name up: a user without the right to save the service
/// is refused before the lookup, and learns nothing of where a name resolves.
#[tokio::test]
async fn a_target_is_looked_up_only_for_a_user_who_may_save_its_service() {
    let app = start_with(Some("10.0.0.0/8")).await;
    let aimed = |name: &str, group: &str| {
        let mut service = service_json(name, Some(group));
        service["real_target_url"] = json!("http://localhost:1/");
        service
    };
    let billing = "/groups/team-a/services/billing";
    let refused = [
        (
            "dave",
            reqwest::Method::POST,
            "/services",
            aimed("fresh", "team-a"),
        ),
        (
            "carol",
            reqwest::Method::POST,
            "/services",
            aimed("fresh", "team-a"),
        ),
        (
            "carol",
            reqwest::Method::PUT,
            billing,
            aimed("billing", "team-a"),
        ),
        (
            "bob",
            reqwest::Method::PUT,
            billing,
            aimed("billing", "team-b"),
        ),
    ];
    for (user, method, path, body) in refused {
        let (status, body) = app.call(user, method.clone(), path, Some(body)).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "{user} {method} {path}: {body}"
        );
    }
    let allowed = [
        (
            "alice",
            reqwest::Method::POST,
            "/services",
            aimed("fresh", "team-a"),
        ),
        (
            "bob",
            reqwest::Method::PUT,
            billing,
            aimed("billing", "team-a"),
        ),
    ];
    for (user, method, path, body) in allowed {
        let (status, body) = app.call(user, method.clone(), path, Some(body)).await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "{user} {method} {path}: {body}"
        );
        let message = body["error"].as_str().unwrap();
        assert!(
            message.contains("localhost resolves to") && message.contains("127.0.0.1"),
            "{message}"
        );
    }
}

#[tokio::test]
async fn a_rename_cannot_take_the_name_of_another_service_of_the_group() {
    let app = start().await;
    let (status, _) = app
        .post(
            "alice",
            "/services",
            service_json("invoices", Some("team-a")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = app
        .put(
            "alice",
            "/groups/team-a/services/invoices",
            service_json("billing", Some("team-a")),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn services_cannot_join_an_undefined_group() {
    let app = start().await;
    let (status, _) = app
        .post("root", "/services", service_json("x", Some("ghost")))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn group_codes_and_ungrouped_service_names_never_collide() {
    let app = start().await;
    let (status, _) = app
        .post("root", "/services", service_json("tmaaa", None))
        .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "ungrouped service named like a group code"
    );
    let (status, _) = app
        .post("root", "/services", service_json("orders", None))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = app
        .post(
            "root",
            "/groups",
            json!({"name": "team-c", "code": "orders", "admins": [], "members": []}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "6 characters");
    let (status, _) = app
        .post("root", "/services", service_json("ordrs", None))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = app
        .post(
            "root",
            "/groups",
            json!({"name": "team-c", "code": "ordrs", "admins": [], "members": []}),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "group code named like an ungrouped service"
    );
}

/// A browser resolves `.` and `..` in an address before it sends the request, so the interface would never reach the
/// group again. A name that only contains dots stays a name.
#[tokio::test]
async fn a_group_never_takes_a_name_that_a_browser_cannot_address() {
    let app = start().await;
    let group = |name: &str| json!({"name": name, "code": "", "admins": [], "members": []});
    for name in [".", "..", " .. "] {
        let (status, _) = app.post("root", "/groups", group(name)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "creating {name:?}");
        let (status, _) = app.put("alice", "/groups/team-a", group(name)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "renaming to {name:?}");
    }
    for name in ["...", "v1.2", "..a"] {
        let (status, _) = app.post("root", "/groups", group(name)).await;
        assert_eq!(status, StatusCode::CREATED, "{name:?}");
    }
}

#[tokio::test]
async fn updating_a_group_validates_it_and_keeps_its_services() {
    let app = start().await;
    let renamed =
        json!({"name": "team-alpha", "code": "alpha", "admins": ["alice"], "members": ["bob"]});
    let (status, _) = app.put("alice", "/groups/team-a", renamed).await;
    assert_eq!(status, StatusCode::OK);
    let (status, service) = app.get("bob", "/groups/team-alpha/services/billing").await;
    assert_eq!(status, StatusCode::OK, "the service followed its group");
    assert_eq!(service["group_name"], "team-alpha");

    let (status, _) = app
        .put(
            "alice",
            "/groups/team-alpha",
            json!({"name": "team-alpha", "code": "tmbbb", "admins": ["alice"], "members": []}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "code of team-b");
    let (status, _) = app
        .put(
            "alice",
            "/groups/team-alpha",
            json!({"name": " ", "code": "alpha", "admins": ["alice"], "members": []}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .put(
            "carol",
            "/groups/team-alpha",
            json!({"name": "mine", "code": "mines", "admins": ["carol"], "members": []}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_configuration_and_the_log_only_show_what_the_user_can_access() {
    let app = start().await;
    let (_, config) = app.get("bob", "/config").await;
    let names: Vec<&str> = config["services"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["billing"]);
    assert_eq!(config["groups"].as_array().unwrap().len(), 1);
    let (_, everything) = app.get("root", "/config").await;
    assert_eq!(everything["services"].as_array().unwrap().len(), 2);

    let traffic = app
        .client
        .get(format!("{}/tmaaa/billing/anything", app.root))
        .header("authorization", "Bearer team-a-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(traffic.text().await.unwrap(), "billing");
    let (_, carol_log) = app.get("carol", "/logs").await;
    assert_eq!(carol_log.as_array().unwrap().len(), 0);
    let (_, bob_log) = app.get("bob", "/logs").await;
    assert_eq!(bob_log.as_array().unwrap().len(), 1);
    assert_eq!(bob_log[0]["group_name"], "team-a");

    // A check counts the calls its author may see, and a service named must be one of them.
    let check = json!({ "path": "/tmaaa/billing/*" });
    // Of the services of others, it says no more than of an address that does not exist.
    let refused = app.post("carol", "/verify", check.clone()).await;
    assert_eq!(refused.0, StatusCode::BAD_REQUEST);
    let nowhere = app.post("carol", "/verify", json!({ "path": "/nowhere" }));
    let nowhere = nowhere.await.1["error"].as_str().unwrap().to_string();
    let said = refused.1["error"].as_str().unwrap();
    assert_eq!(said.replace("/tmaaa/billing/*", "/nowhere"), nowhere);
    let any = app.post("carol", "/verify", json!({ "count": 0 })).await;
    assert_eq!(any.1["verified"], true);
    for (user, found) in [("bob", 1), ("root", 1)] {
        let (_, verdict) = app.post(user, "/verify", check.clone()).await;
        assert_eq!(verdict["found"], found, "{user}: {verdict}");
        assert_eq!(verdict["verified"], true);
    }
    let named = json!({ "group": "team-a", "service": "billing", "count": 0 });
    // Nor does it say that others have a service of this name.
    let refused = app.post("carol", "/verify", named.clone()).await;
    let mut unknown = named.clone();
    unknown["service"] = json!("nothing");
    let nowhere = app.post("carol", "/verify", unknown).await;
    assert_eq!(refused.0, StatusCode::BAD_REQUEST);
    assert_eq!(nowhere.0, StatusCode::BAD_REQUEST);
    let said = refused.1["error"]
        .as_str()
        .unwrap()
        .replace("billing", "nothing");
    assert_eq!(said, nowhere.1["error"].as_str().unwrap());
    assert_eq!(app.post("bob", "/verify", named).await.1["found"], 1);
    let unknown = json!({ "service": "billing", "count": 0 });
    let refused = app.post("root", "/verify", unknown).await;
    assert_eq!(refused.0, StatusCode::BAD_REQUEST);
    assert!(refused.1["error"].as_str().unwrap().contains("billing"));

    let hits = "/groups/team-a/services/billing/hits";
    assert_eq!(app.get("carol", hits).await.0, StatusCode::FORBIDDEN);
    let count = async || app.get("bob", hits).await.1["rules"].clone();
    let taken = |hits: &Value| {
        hits.as_object()
            .unwrap()
            .values()
            .map(|n| n.as_u64().unwrap())
            .sum::<u64>()
    };
    assert_eq!(taken(&count().await), 1);
    // Clearing the log leaves to another team what it alone sees.
    assert_eq!(app.delete("carol", "/logs").await.0, StatusCode::NO_CONTENT);
    assert_eq!(taken(&count().await), 1);
    assert_eq!(app.get("bob", "/logs").await.1.as_array().unwrap().len(), 1);
    assert_eq!(app.delete("bob", "/logs").await.0, StatusCode::NO_CONTENT);
    assert_eq!(taken(&count().await), 0);
    assert_eq!(app.get("root", "/logs").await.1, json!([]));
}

#[tokio::test]
async fn concurrent_creations_of_one_service_create_it_once() {
    let app = start().await;
    let attempts =
        (0..10).map(|_| app.post("root", "/services", service_json("once", Some("team-a"))));
    let statuses: Vec<StatusCode> = futures_util::future::join_all(attempts)
        .await
        .into_iter()
        .map(|(status, _)| status)
        .collect();
    assert_eq!(
        statuses
            .iter()
            .filter(|s| **s == StatusCode::CREATED)
            .count(),
        1,
        "{statuses:?}"
    );
    let (_, config) = app.get("root", "/config").await;
    let count = config["services"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["name"] == "once")
        .count();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn creating_returns_the_service_of_the_requested_group() {
    let app = start().await;
    let mut other = service_json("stock", Some("team-a"));
    other["real_target_url"] = json!("");
    let (status, created) = app.post("root", "/services", other).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["group_name"], "team-a", "not the team-b namesake");
}

#[cfg(feature = "messaging-kafka")]
#[tokio::test]
async fn kafka_log_and_simulation_are_reserved_to_super_admins() {
    let app = start().await;
    let message = json!({"topic": "orders", "payload": "{}", "headers": {}});
    for user in ["alice", "bob"] {
        assert_eq!(
            app.get(user, "/messaging/logs").await.0,
            StatusCode::FORBIDDEN,
            "{user}"
        );
        let (status, _) = app.post(user, "/messaging/simulate", message.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{user}");
    }
    assert_eq!(app.get("root", "/messaging/logs").await.0, StatusCode::OK);
    let (status, _) = app.post("root", "/messaging/simulate", message).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[cfg(feature = "tcp-mock")]
#[tokio::test]
async fn raw_tcp_mocks_are_reserved_to_super_admins() {
    let app = start().await;
    let tcp_service = |name: &str| {
        json!({
            "name": name,
            "listen_port": 0,
            "rules": [{"name": "ping", "matcher": {"type": "Any"}, "response_hex": "706f6e67"}],
        })
    };
    let (status, _) = app
        .post("root", "/tcp/services", tcp_service("heartbeat"))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    for user in ["alice", "bob"] {
        assert_eq!(
            app.get(user, "/tcp/services").await.0,
            StatusCode::FORBIDDEN,
            "{user}"
        );
        assert_eq!(
            app.get(user, "/tcp/status").await.0,
            StatusCode::FORBIDDEN,
            "{user}"
        );
        let (status, _) = app.post(user, "/tcp/services", tcp_service("beacon")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{user}");
        let (status, _) = app
            .put(user, "/tcp/services/heartbeat", tcp_service("heartbeat"))
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{user}");
        let (status, _) = app
            .call(
                user,
                reqwest::Method::DELETE,
                "/tcp/services/heartbeat",
                None,
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{user}");
    }
    let (status, services) = app.get("root", "/tcp/services").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(services[0]["name"], "heartbeat");
    assert_eq!(app.get("root", "/tcp/status").await.0, StatusCode::OK);
    let (status, _) = app
        .put("root", "/tcp/services/heartbeat", tcp_service("heartbeat"))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app
        .call(
            "root",
            reqwest::Method::DELETE,
            "/tcp/services/heartbeat",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

// Every handler reads its user from the request's extensions, which only the authentication middleware fills. A route
// mounted outside it must refuse every call rather than run as some default user: the anonymous user of a server
// without authentication is a super-admin.
#[tokio::test]
async fn a_route_mounted_without_the_authentication_middleware_refuses_every_call() {
    let data_dir = temp_data_dir("no-auth-layer");
    let config = MockConfig {
        services: vec![mock_service("billing", "x")],
        groups: vec![],
    };
    let state = test_state(
        &data_dir,
        config,
        crate::server::test_support::auth_disabled(),
    )
    .await;
    let root = serve(
        axum::Router::new()
            .nest("/api", super::routes())
            .with_state(state),
    )
    .await;
    let client = reqwest::Client::new();
    let calls = [
        client.get(format!("{root}/api/config")),
        client
            .put(format!("{root}/api/config"))
            .json(&MockConfig::empty()),
        client.delete(format!("{root}/api/config/reset")),
        client.delete(format!("{root}/api/services/billing")),
        client.get(format!("{root}/api/logs")),
    ];
    for call in calls {
        let response = call.send().await.unwrap();
        assert_eq!(
            response.status(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "{}",
            response.url()
        );
    }
    let services = client
        .get(format!("{root}/api/services"))
        .send()
        .await
        .unwrap();
    assert_eq!(services.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        client
            .get(format!("{root}/api/services/billing"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "the service is still there, and was never deleted"
    );
}

// A call kept by observation holds what an application sent its backend: read only with the right to read the
// service's suggestions, by either of its routes, never through a route that names another service.
#[tokio::test]
async fn the_calls_observed_for_a_service_are_read_only_by_those_who_may_read_the_service() {
    let app = start().await;
    let billing = "/groups/team-a/services/billing";
    let mut proxy = service_json("billing", Some("team-a"));
    proxy["is_mocked"] = json!(false);
    proxy["real_target_url"] = json!("http://127.0.0.1:1");
    assert_eq!(app.put("bob", billing, proxy).await.0, StatusCode::OK);
    let (status, _) = app
        .post("bob", &format!("{billing}/observe"), json!({}))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let relayed = app
        .client
        .post(format!("{}/tmaaa/billing/ws", app.root))
        .body("<call/>")
        .send()
        .await
        .unwrap();
    assert_eq!(relayed.status(), StatusCode::BAD_GATEWAY);

    let (status, calls) = app.get("bob", &format!("{billing}/observed-calls")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(calls.as_array().unwrap().len(), 1, "{calls}");
    let one = format!("{billing}/observed-calls/{}", calls[0]["id"]);
    let (status, detail) = app.get("bob", &one).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["request"]["body"]["text"], "<call/>");
    assert_eq!(app.get("root", &one).await.0, StatusCode::OK);

    for path in [format!("{billing}/observed-calls"), one.clone()] {
        let (status, body) = app.get("carol", &path).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
        assert!(!body.to_string().contains("<call/>"), "{path}: {body}");
    }
    // The route without a group names another service, which does not exist.
    let ungrouped = format!("/services/billing/observed-calls/{}", calls[0]["id"]);
    assert_eq!(app.get("root", &ungrouped).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        app.get("root", "/groups/team-b/services/billing/observed-calls")
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

// Automatic mode changes what the relay answers and creates services: it asks for the right to create a service in
// the service's group, which a member does not have; manual mode stays open to whoever may read the service, and
// leaving automatic mode (manual, or off) too.
#[tokio::test]
async fn automatic_observation_is_turned_on_only_by_those_who_may_create_a_service_in_its_group() {
    let app = start().await;
    let billing = "/groups/team-a/services/billing";
    let mut proxy = service_json("billing", Some("team-a"));
    proxy["is_mocked"] = json!(false);
    proxy["real_target_url"] = json!("http://127.0.0.1:1");
    assert_eq!(app.put("alice", billing, proxy).await.0, StatusCode::OK);
    let observe = format!("{billing}/observe");
    let mode = |app_mode: &str| json!({ "mode": app_mode });

    assert_eq!(
        app.post("bob", &observe, mode("automatic")).await.0,
        StatusCode::FORBIDDEN
    );
    let (_, status) = app.get("bob", "/observation/status").await;
    assert_eq!(status, json!([]), "a refusal turns nothing on");
    assert_eq!(
        app.post("carol", &observe, mode("automatic")).await.0,
        StatusCode::FORBIDDEN,
        "the admin of another group"
    );

    assert_eq!(
        app.post("alice", &observe, mode("automatic")).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, status) = app.get("bob", "/observation/status").await;
    assert_eq!(status[0]["mode"], "automatic");
    assert_eq!(
        app.post("root", &observe, mode("automatic")).await.0,
        StatusCode::NO_CONTENT
    );
    // Undoing it asks for the same right.
    let undo = format!("{billing}/observe/undo");
    assert_eq!(
        app.post("bob", &undo, json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.post("carol", &undo, json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    let (_, status) = app.get("bob", "/observation/status").await;
    assert_eq!(
        status[0]["mode"], "automatic",
        "a refused undo changes nothing"
    );

    assert_eq!(
        app.post("bob", &observe, mode("manual")).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, status) = app.get("bob", "/observation/status").await;
    assert_eq!(status[0]["mode"], "manual");
    assert_eq!(app.delete("bob", &observe).await.0, StatusCode::NO_CONTENT);
}

// Automatic mode lasts while whoever turned it on may still create a service in the group: removed from its admins, it
// returns to manual mode at once, whatever route changed the group.
#[tokio::test]
async fn automatic_observation_returns_to_manual_when_its_owner_loses_the_right() {
    let app = start().await;
    let billing = "/groups/team-a/services/billing";
    let mut proxy = service_json("billing", Some("team-a"));
    proxy["is_mocked"] = json!(false);
    proxy["real_target_url"] = json!("http://127.0.0.1:1");
    assert_eq!(app.put("alice", billing, proxy).await.0, StatusCode::OK);
    let observe = format!("{billing}/observe");
    assert_eq!(
        app.post("alice", &observe, json!({"mode": "automatic"}))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let members = json!({"admins": ["carol"], "members": ["alice", "bob"]});
    assert_eq!(
        app.put("root", "/groups/team-a/members", members).await.0,
        StatusCode::OK
    );
    let (_, status) = app.get("bob", "/observation/status").await;
    assert_eq!(status[0]["mode"], "manual", "{status}");

    // Turned on again by an admin who stays one, it stays automatic through other changes of the group.
    assert_eq!(
        app.post("carol", &observe, json!({"mode": "automatic"}))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let members = json!({"admins": ["carol"], "members": ["bob"]});
    assert_eq!(
        app.put("carol", "/groups/team-a/members", members).await.0,
        StatusCode::OK
    );
    let (_, status) = app.get("bob", "/observation/status").await;
    assert_eq!(status[0]["mode"], "automatic", "{status}");
}

#[tokio::test]
async fn automatic_mode_creates_nothing_more_once_whoever_turned_it_on_loses_the_right() {
    let app = start().await;
    let answer = |name: &'static str| {
        axum::routing::get(move || async move {
            (
                [("content-type", "text/xml")],
                format!("<all><url>http://127.0.0.1:1/ws/{name}</url></all>"),
            )
        })
    };
    let backend = serve(
        axum::Router::new()
            .route("/first", answer("Orders"))
            .route("/second", answer("Stock")),
    )
    .await;
    let billing = "/groups/team-a/services/billing";
    let mut proxy = service_json("billing", Some("team-a"));
    proxy["is_mocked"] = json!(false);
    proxy["real_target_url"] = json!(backend);
    assert_eq!(app.put("alice", billing, proxy).await.0, StatusCode::OK);
    assert_eq!(
        app.post(
            "alice",
            &format!("{billing}/observe"),
            json!({"mode": "automatic"})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    // With her right, her observation creates the service the backend names.
    let call = |path: &'static str| {
        let url = format!("{}/tmaaa/billing/{path}", app.root);
        let client = app.client.clone();
        async move { assert!(client.get(url).send().await.unwrap().status().is_success()) }
    };
    call("first").await;
    let names = || async {
        let (_, services) = app.get("root", "/services").await;
        let mut names: Vec<String> = services
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap().to_string())
            .collect();
        names.sort();
        names
    };
    assert_eq!(names().await, vec!["Orders", "billing", "stock"]);
    // A super-admin takes the group's administration from alice: her automatic observation creates nothing more.
    assert_eq!(
        app.put(
            "root",
            "/groups/team-a/members",
            json!({"admins": [], "members": ["alice", "bob"]})
        )
        .await
        .0,
        StatusCode::OK
    );
    call("second").await;
    assert_eq!(
        names().await,
        vec!["Orders", "billing", "stock"],
        "nothing more created"
    );
    let (_, status) = app.get("root", "/observation/status").await;
    assert_eq!(status[0]["mode"], "manual");
}
