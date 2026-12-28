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
    // Told apart by the number, which is nobody's.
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
