//! `POST /api/runtime/reset`: after it, the same calls get the same answers as after an import, which is the judge here.
//! What it does not see: observation, recordings and callbacks on their way, which the reset leaves alone.
use crate::models::{MockConfig, Service};
use crate::server::api::authz_tests::start_on;
use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};
use serde_json::{Value, json};

/// A service that shows, in its answers, everything that a call moves.
fn moving(name: &str, group: Option<&str>) -> Service {
    let text = |text: &str| json!([{"type": "Template", "template": text}]);
    let rule = |name: &str, path: &str, status: u16, body: Value, state: Value| {
        json!({
            "name": name, "method": "GET", "sub_path": path, "action": "mock", "script": null,
            "conditions": {"all_of": [], "any_of": []}, "state": state,
            "response": {"status": status, "headers": [], "body": body}
        })
    };
    let mut limited = rule("limited", "/limited", 200, text("taken"), Value::Null);
    limited["response"]["chaos"] = json!({"limit": {"calls": 1, "seconds": 3600}});
    serde_json::from_value(json!({
        "name": name, "listen_path": "", "real_target_url": "", "is_mocked": true,
        "rewrite_directory_urls": false, "group_name": group, "wsdl_mode": "auto",
        "collections": [{"path": "/items/{id}", "items": [{"id": 1}]}],
        "rules": [
            rule("seq", "/seq", 200, text("{{seq}}"), Value::Null),
            rule("first", "/state", 200, text("first"), json!({"only_in": "start", "go_to": "next"})),
            rule("next", "/state", 200, text("next"), json!({"only_in": "next"})),
            limited,
        ]
    }))
    .unwrap()
}

/// The answers of a run of calls to a service, at its address.
async fn run(client: &reqwest::Client, at: &str) -> Vec<(u16, String)> {
    let mut answers = Vec::new();
    for (method, path) in [
        ("GET", "/seq"),
        ("GET", "/seq"),
        ("GET", "/state"),
        ("GET", "/state"),
        ("GET", "/limited"),
        ("GET", "/limited"),
        ("POST", "/items"),
        ("GET", "/items"),
        ("GET", "/none"),
    ] {
        let mut request = client.request(method.parse().unwrap(), format!("{at}{path}"));
        if method == "POST" {
            request = request.json(&json!({"id": 2, "of": "a call"}));
        }
        let answer = request.send().await.unwrap();
        let status = answer.status().as_u16();
        answers.push((status, answer.text().await.unwrap()));
    }
    answers
}

#[tokio::test]
async fn after_a_reset_the_calls_are_answered_as_the_first_ones() {
    let config = MockConfig {
        services: vec![moving("svc", None)],
        groups: vec![],
    };
    let data_dir = temp_data_dir("runtime-reset");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let root = serve(crate::server::build_router(state, &data_dir)).await;
    let client = reqwest::Client::new();
    let at = format!("{root}/svc");
    let first = run(&client, &at).await;
    let again = run(&client, &at).await;
    // Every kind of thing a call moves moved, or the reset would prove nothing of it.
    for (i, what) in [(0, "seq"), (2, "state"), (4, "limit"), (6, "collection")] {
        assert_ne!(first[i], again[i], "{what}");
    }
    let calls = async || {
        let logs = client.get(format!("{root}/api/logs")).send().await.unwrap();
        logs.json::<Vec<Value>>().await.unwrap().len()
    };
    assert_eq!(calls().await, 18);
    let reset = client.post(format!("{root}/api/runtime/reset")).send();
    assert_eq!(reset.await.unwrap().status().as_u16(), 200);
    assert_eq!(calls().await, 0);
    assert_eq!(run(&client, &at).await, first);
}

#[tokio::test]
async fn a_reset_is_that_of_the_services_the_caller_can_access() {
    let group = |name: &str, code: &str, member: &str| {
        serde_json::from_value(json!({
            "name": name, "code": code, "admins": [], "members": [member],
            "situations": [{"name": "down", "answers": []}]
        }))
        .unwrap()
    };
    let app = start_on(
        MockConfig {
            // The same name in both: a reset by name alone would reach the other one.
            services: vec![moving("svc", Some("team-a")), moving("svc", Some("team-b"))],
            groups: vec![
                group("team-a", "tmaaa", "bob"),
                group("team-b", "tmbbb", "carol"),
            ],
        },
        None,
    )
    .await;
    let client = reqwest::Client::new();
    let (a, b) = (
        format!("{}/tmaaa/svc", app.root()),
        format!("{}/tmbbb/svc", app.root()),
    );
    let first = run(&client, &a).await;
    assert_eq!(run(&client, &b).await, first);
    let (_, before) = app.post("carol", "/runtime/reset", json!({})).await;
    assert_eq!(run(&client, &b).await, first);
    for (who, of) in [("bob", "team-a"), ("carol", "team-b")] {
        let on = json!({"situation": "down"});
        let (status, _) = app.put(who, &format!("/groups/{of}/situation"), on).await;
        assert!(status.is_success());
    }
    let (_, mine) = app.post("bob", "/runtime/reset", json!({})).await;
    let (_, situations) = app.get("root", "/situations").await;
    assert_eq!(situations, json!({"team-b": "down"}));
    assert_eq!(app.get("bob", "/logs").await.1, json!([]));
    assert_eq!(
        app.get("carol", "/logs").await.1.as_array().unwrap().len(),
        9
    );
    assert_eq!(run(&client, &a).await, first);
    assert_ne!(run(&client, &b).await, first);
    // A check tells who started again: the same team, or everybody, not another team.
    let check = async |who: &str, reset: &Value| {
        let expected = json!({"at_least": 0, "reset": reset["reset"]});
        app.post(who, "/verify", expected).await.0.as_u16()
    };
    assert_eq!(check("carol", &before).await, 200);
    assert_eq!(check("bob", &mine).await, 200);
    let (_, later) = app.post("bob", "/runtime/reset", json!({})).await;
    assert_eq!(check("bob", &mine).await, 409);
    assert_eq!(check("bob", &later).await, 200);
    app.post("root", "/runtime/reset", json!({})).await;
    assert_eq!(check("bob", &later).await, 409);
    assert_eq!(check("carol", &before).await, 409);
}
