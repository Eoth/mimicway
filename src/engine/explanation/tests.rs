// The two tables of the module, line by line: what a verdict can know of a request that the log kept, and which rule is
// the nearest. The verdicts themselves are those of the rule tester, whose own tests judge them against the engine.
//
// What this does not see: whether the nearest rule is the one a user had in mind.
use super::*;
use serde_json::{Value, json};
use std::collections::HashMap;

fn rule(name: &str, method: &str, sub_path: Option<&str>, all_of: Value, any_of: Value) -> Rule {
    serde_json::from_value(json!({
        "name": name, "method": method, "sub_path": sub_path, "action": "mock", "script": null,
        "conditions": {"all_of": all_of, "any_of": any_of},
        "response": {"status": 200, "headers": [], "body": []}
    }))
    .unwrap()
}

fn condition(source: &str, key: &str, value: &str) -> Value {
    json!({"source": {"type": source, "key": key}, "operator": {"type": "Eq", "value": value}})
}

fn in_table(table: &str, column: &str) -> Value {
    json!({
        "source": {"type": "QueryParam", "key": "plan"},
        "operator": {"type": "InTable", "value": {"table": table, "column": column}}
    })
}

fn asked(path: &str, query: &[(&str, &str)], headers: &[(&str, &str)], body: &str) -> RequestData {
    let of = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    };
    RequestData {
        tables: serde_json::from_value::<crate::models::Tables>(json!([
            {"name": "plans", "columns": ["code", "label"], "rows": [["vip", "Gold"]]}
        ]))
        .unwrap()
        .into(),
        state: None,
        query_params: of(query),
        headers: of(headers),
        body: body.as_bytes().to_vec(),
        content_type: Some("application/json".into()),
        path_params: HashMap::new(),
        method: "GET".into(),
        remaining_path: path.into(),
    }
}

#[test]
fn a_verdict_is_unknown_where_the_log_does_not_say() {
    use {Missing::*, Verdict::*};
    let exists = |source: &str, key: &str| json!({"source": {"type": source, "key": key}, "operator": {"type": "Exists"}});
    let raw =
        json!({"source": {"type": "BodyRaw"}, "operator": {"type": "Contains", "value": "a"}});
    let request = asked(
        "/orders",
        &[("plan", "vip")],
        &[("Authorization", REDACTED), ("x-tenant", "a")],
        r#"{"a":1}"#,
    );
    for (condition, whole, cut) in [
        (
            condition("Header", "authorization", "Bearer x"),
            (Unknown, Some(HeaderValue)),
            (Unknown, Some(HeaderValue)),
        ),
        (
            exists("Header", "authorization"),
            (Matched, None),
            (Matched, None),
        ),
        (
            condition("Header", "cookie", "x"),
            (Failed, None),
            (Failed, None),
        ),
        (
            condition("Header", "x-tenant", "a"),
            (Matched, None),
            (Matched, None),
        ),
        (
            condition("QueryParam", "plan", "vip"),
            (Matched, None),
            (Matched, None),
        ),
        (
            condition("QueryParam", "plan", "free"),
            (Failed, None),
            (Failed, None),
        ),
        (
            condition("PathParam", "id", "7"),
            (Failed, None),
            (Failed, None),
        ),
        (
            condition("JsonPointer", "/a", "1"),
            (Matched, None),
            (Unknown, Some(Body)),
        ),
        (
            exists("JsonPointer", "/b"),
            (Failed, None),
            (Unknown, Some(Body)),
        ),
        (
            condition("XPath", "a/b", "1"),
            (Failed, None),
            (Unknown, Some(Body)),
        ),
        (
            condition("FormField", "a", "1"),
            (Failed, None),
            (Unknown, Some(Body)),
        ),
        (in_table("plans", "code"), (Matched, None), (Matched, None)),
        (in_table("plans", "label"), (Failed, None), (Failed, None)),
        (
            in_table("plans", "gone"),
            (Unknown, Some(Table)),
            (Unknown, Some(Table)),
        ),
        (
            in_table("gone", "code"),
            (Unknown, Some(Table)),
            (Unknown, Some(Table)),
        ),
        (raw, (Matched, None), (Unknown, Some(Body))),
    ] {
        for (whole_body, expected) in [(true, whole), (false, cut)] {
            let rules = [rule("r", "GET", None, json!([condition]), json!([]))];
            let explained = explain(&rules, Some("r"), &request, whole_body).unwrap();
            let one = &explained.all_of[0];
            assert_eq!(
                (one.verdict, one.missing),
                expected,
                "{condition} {whole_body}"
            );
            assert_eq!(explained.outcome, expected.0, "{condition} {whole_body}");
            assert!(one.missing.is_none() || (one.found_value.is_none() && one.hint.is_none()));
        }
    }
}

/// Each rule is nearer than all those after it, wherever they stand in the list.
#[test]
fn the_nearest_rule_is_the_one_that_lacks_the_least() {
    let no = |n: usize| -> Vec<Value> {
        (0..n)
            .map(|i| condition("QueryParam", &format!("no{i}"), "x"))
            .collect()
    };
    let secret = condition("Header", "authorization", "Bearer x");
    let good = condition("QueryParam", "plan", "vip");
    let ranked = [
        rule(
            "takes it",
            "GET",
            Some("/orders/{id}"),
            json!([good]),
            json!([]),
        ),
        rule(
            "one unknown",
            "GET",
            Some("/orders/{id}"),
            json!([good, secret]),
            json!([]),
        ),
        rule(
            "one of two unknown",
            "GET",
            Some("/orders/{id}"),
            json!([secret]),
            json!([no(1)[0], secret]),
        ),
        rule(
            "one fails",
            "GET",
            Some("/orders/*"),
            json!(no(1)),
            json!([]),
        ),
        rule("none of three", "GET", None, json!([secret]), json!(no(3))),
        rule(
            "two fail",
            "GET",
            Some("/orders/7"),
            json!(no(1)),
            json!(no(2)),
        ),
        rule(
            "other method",
            "POST",
            Some("/orders/7"),
            json!([good]),
            json!([]),
        ),
        rule(
            "other method, one fails",
            "POST",
            Some("/orders/7"),
            json!(no(1)),
            json!([]),
        ),
        rule(
            "one segment differs",
            "GET",
            Some("/orders/8"),
            json!(no(2)),
            json!([]),
        ),
        rule(
            "one segment more",
            "GET",
            Some("/orders/7/lines"),
            json!(no(3)),
            json!([]),
        ),
        rule(
            "two segments differ",
            "GET",
            Some("/users/8"),
            json!([good]),
            json!([]),
        ),
        rule(
            "two segments beyond",
            "GET",
            Some("/"),
            json!([secret]),
            json!([]),
        ),
        rule("nothing", "POST", Some("/orders/8"), json!([]), json!([])),
    ];
    let request = asked(
        "/orders/7",
        &[("plan", "vip")],
        &[("authorization", REDACTED)],
        "",
    );
    for (at, expected) in ranked.iter().enumerate() {
        let mut rules = ranked[at..].to_vec();
        for _ in 0..2 {
            let nearest = explain(&rules, None, &request, true).unwrap();
            assert_eq!(nearest.rule.name, expected.name);
            rules.reverse();
        }
    }
    let outcome = |rule: &Rule| {
        explain(std::slice::from_ref(rule), None, &request, true)
            .unwrap()
            .outcome
    };
    let outcomes: Vec<Verdict> = ranked.iter().map(outcome).collect();
    assert_eq!(
        outcomes[..3],
        [Verdict::Matched, Verdict::Unknown, Verdict::Unknown]
    );
    assert!(outcomes[3..].iter().all(|o| *o == Verdict::Failed));
}

#[test]
fn between_two_rules_as_near_the_first_counts() {
    let same = |name: &str| {
        rule(
            name,
            "GET",
            None,
            json!([condition("QueryParam", "a", name)]),
            json!([]),
        )
    };
    let rules = [same("one"), same("two")];
    let request = asked("/", &[], &[], "");
    assert_eq!(
        explain(&rules, None, &request, true).unwrap().rule.name,
        "one"
    );
    assert_eq!(
        explain(&rules, Some("two"), &request, true)
            .unwrap()
            .rule
            .name,
        "two"
    );
    assert!(explain(&rules, Some("gone"), &request, true).is_none());
    assert!(explain(&[], None, &request, true).is_none());
}

/// What a report is made of holds no credential of a header, and the verdict read from it is the same.
#[test]
fn the_rule_explained_holds_no_credential_of_a_header() {
    let secrets = json!([
        condition("Header", "Authorization", "Bearer s3cret"),
        {"source": {"type": "Header", "key": "X-Api-Key"}, "operator": {"type": "Contains", "value": "s3cret"}},
        condition("Header", "x-tenant", "a"),
    ]);
    let mut one = rule("r", "GET", None, secrets.clone(), secrets);
    one.response.headers = serde_json::from_value(json!([
        {"name": "Set-Cookie", "value": "s3cret"}, {"name": "x-kept", "value": "kept"}
    ]))
    .unwrap();
    for headers in [
        &[
            ("authorization", REDACTED),
            ("x-api-key", REDACTED),
            ("x-tenant", "a"),
        ][..],
        &[("x-tenant", "a")],
    ] {
        let request = asked("/", &[], headers, "");
        let explained = explain(std::slice::from_ref(&one), Some("r"), &request, true).unwrap();
        let text = json!(explained).to_string();
        assert!(!text.contains("s3cret") && text.contains("kept"), "{text}");
        let again = explain(
            std::slice::from_ref(&explained.rule),
            Some("r"),
            &request,
            true,
        )
        .unwrap();
        assert_eq!(json!(again), json!(explained));
    }
}

/// A rule of another state lacks one thing, like a condition that fails.
#[test]
fn the_state_is_one_more_condition() {
    let mut paid = rule("paid", "GET", Some("/orders"), json!([]), json!([]));
    paid.state = Some(crate::models::RuleState {
        only_in: Some("paid".into()),
        ..Default::default()
    });
    let vip = json!([
        condition("QueryParam", "plan", "vip"),
        condition("QueryParam", "a", "b")
    ]);
    let rules = [rule("vip", "GET", Some("/orders"), vip, json!([])), paid];
    let mut request = asked("/orders", &[], &[], "");
    let nearest = explain(&rules, None, &request, true).unwrap();
    assert_eq!(nearest.rule.name, "paid");
    assert_eq!(
        (nearest.outcome, nearest.state_matches),
        (Verdict::Failed, false)
    );
    request.state = Some("paid".into());
    let answered = explain(&rules, Some("paid"), &request, true).unwrap();
    assert_eq!(
        (answered.outcome, answered.state_matches),
        (Verdict::Matched, true)
    );
}
