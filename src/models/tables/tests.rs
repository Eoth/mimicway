// The tables of a service, judged by a plain reading of their rows on drawn tables, and through the real router: a
// thousand customers answered by one rule, and another rule for those the table does not hold.
//
// What this does not see: the form that writes a table (frontend/e2e/tables.spec.js), and what a rule that reads one
// hides (`engine::matcher::conflict_judge`).
use super::*;
use crate::models::{MockConfig, Service};
use crate::server::test_support::{auth_disabled, mock_service, serve, temp_data_dir, test_state};
use proptest::prelude::*;
use serde_json::{Value, json};

proptest! {
    #![proptest_config(crate::test_seed::config(512, 0x7461_626c_6573_0001))]

    /// The first row whose cell is the value, a missing cell being empty; a copy with other rows answers with its own.
    #[test]
    fn a_row_is_the_first_one_that_holds_the_value(
        rows in prop::collection::vec(prop::collection::vec("[ab]{0,2}", 0..=3), 0..12),
        column in 0_usize..4,
        value in "[ab]{0,2}",
    ) {
        let names = ["x", "y", "z", "none"];
        let table = Table::new("t", names[..3].iter().map(|n| n.to_string()).collect(), rows);
        let mut fewer = table.clone();
        for table in [&table, &{ table.row("x", "a"); fewer.rows.pop(); fewer }] {
            let cell = |row: &Vec<String>, at: usize| row.get(at).cloned().unwrap_or_default();
            let first = (table.rows.iter()).find(|row| column < 3 && cell(row, column) == value);
            let found = table.row(names[column], &value);
            prop_assert_eq!(found.is_some(), first.is_some());
            for (at, name) in names.iter().enumerate() {
                let expected = first.map(|row| cell(row, at));
                prop_assert_eq!(found.map(|row| row.get(name).to_string()), expected);
            }
        }
    }
}

fn in_table(source: Value, column: &str) -> Value {
    json!({"source": source, "operator": {"type": "InTable", "value": {"table": "customers", "column": column}}})
}

fn rule(name: &str, method: &str, conditions: Value, status: u16, body: &str) -> Value {
    json!({
        "name": name, "method": method, "sub_path": "/customers/{id}", "action": "mock", "script": null,
        "conditions": conditions,
        "response": {
            "status": status, "headers": [{"name": "X-City", "value": "{{row.city}}"}],
            "body": [{"type": "Template", "template": body}]
        }
    })
}

fn shop() -> Service {
    let rows: Vec<_> = (1..=1000)
        .map(|i| {
            json!([
                i.to_string(),
                format!("Name \"{i}\""),
                format!("n{i}@test.example")
            ])
        })
        .collect();
    let id = || in_table(json!({"type": "PathParam", "key": "id"}), "number");
    let mail = in_table(json!({"type": "JsonPointer", "key": "/mail"}), "mail");
    Service {
        tables: serde_json::from_value(json!([
            {"name": "customers", "columns": ["number", "full name", "mail", "city"], "rows": rows}
        ]))
        .unwrap(),
        rules: serde_json::from_value(json!([
            rule(
                "found",
                "GET",
                json!({"all_of": [id()], "any_of": []}),
                200,
                r#"{"id": {{path.id}}, "name": {{row.full name | json_value}}}"#
            ),
            rule(
                "missing",
                "GET",
                json!({"all_of": [], "any_of": []}),
                404,
                "none{{row.number}}"
            ),
            // The row of the first condition that holds: of the path, else of the body.
            rule(
                "either",
                "POST",
                json!({"all_of": [], "any_of": [id(), mail]}),
                200,
                "{{row.number}}"
            ),
        ]))
        .unwrap(),
        ..mock_service("shop", "")
    }
}

async fn send(base: &str, method: &str, path: &str, body: Option<Value>) -> (u16, String) {
    let request = reqwest::Client::new().request(method.parse().unwrap(), format!("{base}{path}"));
    let request = match body {
        Some(body) => request.json(&body),
        None => request,
    };
    let response = request.send().await.unwrap();
    (response.status().as_u16(), response.text().await.unwrap())
}

async fn served(service: Service) -> String {
    let data = temp_data_dir("tables");
    let config = MockConfig {
        services: vec![service],
        groups: vec![],
    };
    let state = test_state(&data, config, auth_disabled()).await;
    serve(crate::server::build_router(state, &data)).await
}

#[tokio::test]
async fn a_rule_answers_with_the_row_of_the_request() {
    let base = served(shop()).await;
    let get = async |id: &str| send(&base, "GET", &format!("/shop/customers/{id}"), None).await;
    for i in [1, 500, 1000] {
        let (status, body) = get(&i.to_string()).await;
        assert_eq!(status, 200);
        let said: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(said, json!({"id": i, "name": format!("Name \"{i}\"")}));
    }
    assert_eq!(get("1001").await, (404, "none".into()));
    let post = async |id: &str, mail: &str| {
        let body = json!({ "mail": mail });
        send(&base, "POST", &format!("/shop/customers/{id}"), Some(body)).await
    };
    assert_eq!(post("7", "n8@test.example").await, (200, "7".into()));
    assert_eq!(post("x", "n8@test.example").await, (200, "8".into()));
    assert_eq!(post("x", "y").await.0, 404);
}

/// The tester and "Why this answer" read the tables sent with the rule, as the service does.
#[tokio::test]
async fn the_tester_reads_the_tables() {
    let shop = serde_json::to_value(shop()).unwrap();
    let base = served(mock_service("other", "")).await;
    let ask = async |route: &str, mut payload: Value, id: &str| -> Value {
        payload["tables"] = shop["tables"].clone();
        payload["request"] = json!({"method": "GET", "remaining_path": format!("/customers/{id}")});
        let (status, body) = send(&base, "POST", route, Some(payload)).await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    };
    let mut tested = shop["rules"][0].clone();
    tested["response_headers"] = json!([{"name": "X-Name", "value": "{{row.full name}}"}]);
    let found = ask("/api/rule-test", tested.clone(), "7").await;
    assert_eq!(found["overall_matched"], true);
    assert_eq!(found["response_headers"][0]["value"], "Name \"7\"");
    assert_eq!(
        ask("/api/rule-test", tested, "x").await["overall_matched"],
        false
    );
    let rules = json!({"rules": [shop["rules"][0]]});
    for (id, outcome) in [("7", "matched"), ("x", "failed")] {
        let explained = ask("/api/rule-explanation", rules.clone(), id).await;
        assert_eq!(explained["explanation"]["outcome"], outcome);
    }
}

#[tokio::test]
async fn a_table_that_no_rule_could_read_is_refused() {
    let base = served(mock_service("other", "")).await;
    let mut service = serde_json::to_value(mock_service("shop", "")).unwrap();
    // A configuration without tables is written as it was.
    assert!(service.get("tables").is_none());
    let table = |name: &str, columns: &[&str], rows: Value| json!({"name": name, "columns": columns, "rows": rows});
    let one = |column: &str| json!([table("t", &[column], json!([["a"]]))]);
    let large = "x".repeat(600 * 1024);
    let mut refused = vec![
        json!([table("", &["a"], json!([]))]),
        json!([table(" t", &["a"], json!([]))]),
        json!([table("t", &["a"], json!([])), table("t", &["b"], json!([]))]),
        json!([table("t", &[], json!([]))]),
        json!([table("t", &["a", "a"], json!([]))]),
        json!([table("t", &["a"], json!([["1", "2"]]))]),
        json!([table("t", &["a"], json!(vec![["1"]; 10_001]))]),
        json!([table("t", &["a"], json!([[large], [large]]))]),
        json!(
            (0..21)
                .map(|i| table(&i.to_string(), &["a"], json!([])))
                .collect::<Vec<_>>()
        ),
    ];
    for column in [
        "",
        " a",
        "a ",
        "a|b",
        "a | upper",
        "a\"",
        "a}}",
        "{a}",
        "a(",
        "a\nb",
    ] {
        refused.push(one(column));
    }
    for tables in refused {
        service["tables"] = tables;
        let (status, said) = send(&base, "POST", "/api/services", Some(service.clone())).await;
        assert_eq!(status, 400, "{said} {:.200}", service["tables"].to_string());
        assert!(said.contains("able"), "{said}");
    }
    for column in ["a", "Balance (€)", "first name", "a.b", "É"] {
        service["tables"] = one(column);
        let (status, said) = send(&base, "POST", "/api/services", Some(service.clone())).await;
        assert_eq!(status, 201, "{column}: {said}");
        assert_eq!(
            send(&base, "DELETE", "/api/services/shop", None).await.0,
            204
        );
    }
}
