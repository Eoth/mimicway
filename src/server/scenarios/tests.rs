// The scenarios of a rule: every place a request can name one from, against a table written by hand, and two clients
// of the same server at the same time, through the real router.
//
// What this does not see: the form that writes them (frontend/e2e/scenarios.spec.js).
use super::*;
use crate::models::{MockConfig, Service};
use crate::server::test_support::{auth_disabled, mock_service, serve, temp_data_dir, test_state};
use crate::server::validation::validate_service;
use axum::http::HeaderValue;
use serde_json::{Value, json};

fn answer(status: u16, body: &str, delay_ms: u64) -> Value {
    json!({
        "status": status, "headers": [{"name": "X-Path", "value": "{{path.id}}"}],
        "body": [{"type": "Template", "template": body}],
        "chaos": {"delay_ms": delay_ms, "error_rate": 0.0, "error_status": 500}
    })
}

fn service(scenarios: Value) -> Service {
    Service {
        rules: serde_json::from_value(json!([{
            "name": "order", "method": "GET", "sub_path": "/orders/{id}", "action": "mock", "script": null,
            "conditions": {"all_of": [], "any_of": []},
            "response": answer(200, "order {{path.id}}", 0),
            "scenarios": scenarios
        }]))
        .unwrap(),
        ..mock_service("shop", "")
    }
}

fn shop() -> Service {
    let mut stream = answer(200, "", 0);
    stream["events"] =
        json!({"events": [{"event": null, "data": "one {{path.id}}", "delay_ms": 0}]});
    service(json!([
        {"name": "refused", "response": answer(402, "refused {{path.id}}", 0)},
        {"name": "slow", "response": answer(504, "slow", 150)},
        {"name": "stream", "response": stream},
    ]))
}

#[test]
fn a_request_names_its_scenario_in_a_header_else_in_the_address_else_in_a_cookie() {
    let service = shop();
    let said = [
        None,
        Some(""),
        Some("refused"),
        Some("slow"),
        Some("unknown"),
    ];
    let mut cases = 0;
    for in_header in said {
        for in_address in said {
            for in_cookie in said {
                let mut headers = HeaderMap::new();
                let mut query = HashMap::new();
                if let Some(name) = in_header {
                    headers.insert("x-mimicway-scenario", format!(" {name} ").parse().unwrap());
                }
                if let Some(name) = in_address {
                    query.insert("mimicway-scenario".to_string(), name.to_string());
                }
                if let Some(name) = in_cookie {
                    // On the second line, after a value that is no text.
                    headers.append("cookie", HeaderValue::from_bytes(b"c=\xe9; d").unwrap());
                    let cookie = format!("a=refused; mimicway-scenario={name}; b=slow");
                    headers.append("cookie", cookie.parse().unwrap());
                }
                let first = [in_header, in_address, in_cookie]
                    .into_iter()
                    .flatten()
                    .find(|name| !name.is_empty());
                let expected = first.filter(|name| *name != "unknown");
                let answering = Answering::new(
                    &service.rules[0],
                    &service.name,
                    Asked {
                        headers: &headers,
                        query: &query,
                    },
                    None,
                );
                assert_eq!(answering.scenario_name(), expected, "{headers:?} {query:?}");
                let status = match expected {
                    Some("refused") => 402,
                    Some("slow") => 504,
                    _ => 200,
                };
                assert_eq!(answering.response().status, status);
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 125);
}

async fn get(base: &str, id: &str, scenario: Option<&str>) -> (u16, String, String) {
    let request = reqwest::Client::new().get(format!("{base}/shop/orders/{id}"));
    let request = match scenario {
        Some(name) => request.header("X-Mimicway-Scenario", name),
        None => request,
    };
    let response = request.send().await.unwrap();
    let path = response.headers()["x-path"].to_str().unwrap().to_string();
    (
        response.status().as_u16(),
        path,
        response.text().await.unwrap(),
    )
}

#[tokio::test]
async fn two_clients_of_one_server_get_different_scenarios_at_the_same_time() {
    let data = temp_data_dir("scenarios");
    let config = MockConfig {
        services: vec![shop()],
        groups: vec![],
    };
    let state = test_state(&data, config, auth_disabled()).await;
    let log = state.request_log.clone();
    let base = serve(crate::server::build_router(state, &data)).await;
    let of = |status: u16, id: &str, body: &str| (status, id.to_string(), body.to_string());
    for _ in 0..5 {
        let (slow, refused, usual, unknown) = tokio::join!(
            get(&base, "1", Some("slow")),
            get(&base, "2", Some("refused")),
            get(&base, "3", None),
            get(&base, "4", Some("unknown")),
        );
        assert_eq!(slow, of(504, "1", "slow"));
        assert_eq!(refused, of(402, "2", "refused 2"));
        assert_eq!(usual, of(200, "3", "order 3"));
        assert_eq!(unknown, of(200, "4", "order 4"));
    }
    let (status, _, events) = get(&base, "5", Some("stream")).await;
    assert_eq!((status, events.trim()), (200, "data: one 5"));

    let entries = serde_json::to_value(log.recent(200)).unwrap();
    let entries = entries.as_array().unwrap();
    assert_eq!(entries.len(), 21);
    for entry in entries {
        let expected = match entry["path"].as_str().unwrap() {
            "/shop/orders/1" => json!("slow"),
            "/shop/orders/2" => json!("refused"),
            "/shop/orders/5" => json!("stream"),
            _ => Value::Null,
        };
        assert_eq!(entry["scenario"], expected, "{entry}");
        assert_eq!(entry["rule_matched"], "order");
    }
}

#[test]
fn a_rule_keeps_its_scenarios_and_refuses_the_ones_no_request_can_name() {
    let kept = serde_json::to_value(shop()).unwrap();
    assert_eq!(kept["rules"][0]["scenarios"][1]["name"], "slow");
    assert!(validate_service(&serde_json::from_value(kept).unwrap()).is_ok());
    let none = serde_json::to_value(service(json!([]))).unwrap();
    assert!(none["rules"][0].get("scenarios").is_none());

    let named = |names: &[&str]| {
        let all = names
            .iter()
            .map(|name| json!({"name": name, "response": answer(200, "", 0)}));
        validate_service(&service(all.collect()))
    };
    let twenty_one: Vec<_> = (0..21).map(|i| i.to_string()).collect();
    let twenty_one: Vec<_> = twenty_one.iter().map(String::as_str).collect();
    let long = "a".repeat(65);
    assert!(named(&["Time-out_2.b", "time-out", &long[..64]]).is_ok());
    assert!(named(&twenty_one[..20]).is_ok());
    let refused = [
        (vec![""], "from 1 to 64"),
        (vec!["a b"], "from 1 to 64"),
        (vec!["é"], "from 1 to 64"),
        (vec!["a;b"], "from 1 to 64"),
        (vec![long.as_str()], "from 1 to 64"),
        (vec!["a", "b", "a"], "two scenarios"),
        (twenty_one, "at most 20"),
    ];
    for (names, reason) in refused {
        let refusal = named(&names).unwrap_err();
        assert_eq!(refusal.field, "rules");
        assert!(refusal.message.contains(reason), "{}", refusal.message);
    }
    let mut stream = answer(200, "", 0);
    stream["events"] = json!({"events": []});
    let empty = service(json!([{"name": "stream", "response": stream}]));
    assert!(validate_service(&empty).is_err(), "a stream without events");
}
