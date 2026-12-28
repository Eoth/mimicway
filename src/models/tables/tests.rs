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
    served_all(MockConfig {
        services: vec![service],
        groups: vec![],
    })
    .await
}

async fn served_all(config: MockConfig) -> String {
    let data = temp_data_dir("tables");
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

/// Two services answer from the table of their group, but for one of its own under the same name; a collection starts
/// from its rows, and starts again when they change.
#[tokio::test]
async fn the_services_of_a_group_share_its_tables() {
    let id = in_table(json!({"type": "PathParam", "key": "id"}), "number");
    let name = |name: &str| Service {
        group_name: Some("Shops".into()),
        rules: serde_json::from_value(json!([rule(
            "found",
            "GET",
            json!({"all_of": [id], "any_of": []}),
            200,
            "{{row.city}}"
        )]))
        .unwrap(),
        ..mock_service(name, "")
    };
    let table =
        |rows: Value| json!([{"name": "customers", "columns": ["number", "city"], "rows": rows}]);
    let own: Tables = serde_json::from_value(table(json!([["1", "Rome"]]))).unwrap();
    let clients =
        json!([{"path": "/clients/{number}", "table": "customers", "items": [{"city": "Lyon"}]}]);
    let paris = table(json!([["1", "Paris"], ["", "Oslo"], ["1", "twice"]]));
    let group = |tables: &Value| json!({"name": "Shops", "code": "shops", "tables": tables});
    let base = served_all(MockConfig {
        services: vec![
            Service {
                collections: serde_json::from_value(clients).unwrap(),
                ..name("a")
            },
            Service {
                tables: own,
                ..name("b")
            },
            Service {
                group_name: None,
                ..name("alone")
            },
        ],
        groups: vec![serde_json::from_value(group(&paris)).unwrap()],
    })
    .await;
    let get = async |path: &str| send(&base, "GET", path, None).await;
    assert_eq!(get("/shops/a/customers/1").await, (200, "Paris".into()));
    assert_eq!(get("/shops/b/customers/1").await, (200, "Rome".into()));
    assert_eq!(get("/alone/customers/1").await.0, 404);

    let clients = async || {
        let (status, body) = get("/shops/a/clients").await;
        assert_eq!(status, 200);
        serde_json::from_str::<Value>(&body).unwrap()
    };
    // An empty identifier is given one; the second row of an identifier is left out.
    let start = clients().await;
    assert_eq!(start[0], json!({"number": "1", "city": "Paris"}));
    let cities: Vec<_> = start
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["city"])
        .collect();
    assert_eq!(cities, ["Paris", "Oslo", "Lyon"]);
    assert!(start[1]["number"].as_str().is_some_and(|id| id.len() > 1));
    let made = send(&base, "POST", "/shops/a/clients", Some(json!({}))).await;
    assert_eq!(made.0, 201);
    let counts = async || get("/api/groups/Shops/services/a/collections").await.1;
    assert!(counts().await.contains(r#""count":4,"left_out":1"#));

    // Neither the members of the group nor another table are a change of the rows.
    let put =
        async |tables: &Value| send(&base, "PUT", "/api/groups/Shops", Some(group(tables))).await;
    let mut members = group(&paris);
    members["members"] = json!(["ada"]);
    assert_eq!(
        send(&base, "PUT", "/api/groups/Shops", Some(members))
            .await
            .0,
        200
    );
    assert!(counts().await.contains(r#""count":4"#));
    assert_eq!(put(&table(json!([["7", "Nice"]]))).await.0, 200);
    assert_eq!(get("/shops/a/customers/7").await, (200, "Nice".into()));
    assert!(counts().await.contains(r#""count":2"#));
    assert_eq!(clients().await[0], json!({"number": "7", "city": "Nice"}));

    // Another table of the group leaves the items, and a group saved without a word of its tables keeps them.
    let made = send(&base, "POST", "/shops/a/clients", Some(json!({}))).await;
    assert_eq!(made.0, 201);
    let mut more = table(json!([["7", "Nice"]]));
    let other = json!({"name": "other", "columns": ["a"], "rows": [["1"]]});
    more.as_array_mut().unwrap().push(other);
    let tables = json!({ "tables": more });
    let saved = send(&base, "PUT", "/api/groups/Shops/tables", Some(tables)).await;
    assert_eq!(saved.0, 200);
    let kept: Value = serde_json::from_str(&saved.1).unwrap();
    assert_eq!(kept["tables"], more);
    let silent = json!({"name": "Shops", "code": "shops", "members": ["eve"]});
    let (status, group) = send(&base, "PUT", "/api/groups/Shops", Some(silent)).await;
    let group: Value = serde_json::from_str(&group).unwrap();
    assert_eq!((status, &group["tables"]), (200, &more));
    assert!(counts().await.contains(r#""count":3"#));
    let saved = json!({"tables": []});
    let saved = send(&base, "PUT", "/api/groups/Shops/tables", Some(saved)).await;
    assert_eq!(saved.0, 200);
    let group: Value = serde_json::from_str(&get("/api/groups/Shops").await.1).unwrap();
    assert_eq!(
        (&group["members"], group.get("tables")),
        (&json!(["eve"]), None)
    );
    assert!(counts().await.contains(r#""count":1"#));
    assert_eq!(put(&table(json!([["7", "Nice"]]))).await.0, 200);

    let (status, why) = put(&json!([{"name": "t", "columns": [], "rows": []}])).await;
    assert_eq!(status, 400, "{why}");
    assert_eq!(get("/shops/a/customers/7").await, (200, "Nice".into()));
}

/// What a call read before a change may still keep: its collections start from the same rows, whatever else changed.
#[test]
fn only_the_table_a_collection_starts_from_puts_it_back() {
    use crate::server::collections::starts_alike;
    let tables = |names: &[(&str, &str)]| -> Tables {
        let one = |(name, cell): &(&str, &str)| {
            Table::new(name, vec!["id".into()], vec![vec![cell.to_string()]])
        };
        names.iter().map(one).collect::<Vec<_>>().into()
    };
    let config = |of_group: Tables| MockConfig {
        services: vec![],
        groups: vec![Group {
            tables: of_group,
            ..serde_json::from_value(json!({"name": "g", "code": "ggggg"})).unwrap()
        }],
    };
    let service = |table: Option<&str>, own: Tables| Service {
        group_name: Some("g".into()),
        tables: own,
        collections: serde_json::from_value(
            json!([{"path": "/c/{id}", "table": table, "items": []}]),
        )
        .unwrap(),
        ..mock_service("shop", "")
    };
    let before = config(tables(&[("t", "1"), ("u", "1")]));
    let none = || tables(&[]);
    let cases = [
        (None, none(), tables(&[]), true),
        (Some("t"), none(), tables(&[("t", "1")]), true),
        (Some("t"), none(), tables(&[("t", "1"), ("u", "2")]), true),
        (Some("t"), none(), tables(&[("t", "2"), ("u", "1")]), false),
        (Some("t"), none(), tables(&[("u", "1")]), false),
        (Some("t"), tables(&[("t", "9")]), tables(&[]), true),
        (Some("v"), none(), tables(&[("v", "1")]), false),
    ];
    for (at, (table, own, after, alike)) in cases.into_iter().enumerate() {
        let service = service(table, own);
        let was = TablesInReach::of(&service, &before);
        assert_eq!(
            starts_alike(&service, &was, &config(after)),
            alike,
            "case {at}"
        );
    }
}
