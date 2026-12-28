// The judge of a check is the engine that chooses a rule, run on the whole request, before the log cuts, hides or drops
// anything: a check that says "verified" must be true of the calls that were really made.
//
// What this does not see: calls the server refuses before it reads its rules, which are never logged (a body over the
// limit); and the time between an answer and its entry in the log (frontend/e2e/verify-calls.spec.js checks right
// after the answer).
use super::*;
use crate::server::request_log::RequestLog;
use crate::server::test_support::mock_service;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::json;

const HIDDEN: &str = "authorization";

/// A call as it was made.
#[derive(Debug, Clone)]
struct Made {
    path: &'static str,
    request: RequestData,
}

fn long_body() -> Vec<u8> {
    let padding = "x".repeat(crate::server::request_log::max_body_size());
    format!(r#"{{"pad": "{padding}", "id": "7"}}"#).into_bytes()
}

fn made(method: &str, path: &'static str, key: Option<&str>, body: Vec<u8>) -> Made {
    let headers = key.map(|key| (HIDDEN.to_string(), key.to_string()));
    Made {
        path,
        request: RequestData {
            method: method.into(),
            headers: headers.into_iter().collect(),
            query_params: HashMap::from([("page".to_string(), "2".to_string())]),
            body,
            ..RequestData::default()
        },
    }
}

fn log_of(calls: &[Made], capacity: usize) -> RequestLog {
    let log = RequestLog::holding(capacity);
    let service = mock_service("pay", "ok");
    for call in calls {
        let captured = CapturedRequest::from_request_data(&call.request);
        log.log_no_rule(&service, &call.request.method, call.path, Some(captured));
    }
    log
}

fn check(expectation: &Expectation, log: &RequestLog) -> Verdict {
    let (entries, dropped) = log.of_services(|_, _| true);
    Verdict::of(expectation, &entries, dropped).said()
}

fn read(expectation: serde_json::Value) -> Expectation {
    serde_json::from_value(expectation).unwrap()
}

/// What a rule of this method, path and conditions would have taken.
fn is_one(expectation: &Expectation, call: &Made) -> bool {
    let method = expectation.method.as_deref();
    let params = MatchEngine::matches_sub_path(&expectation.path, call.path);
    method.is_none_or(|method| MatchEngine::matches_method(method, &call.request.method))
        && params.is_some_and(|params| {
            MatchEngine::matches_group(&expectation.conditions, &call.request, Some(&params))
        })
}

fn arb_call() -> impl Strategy<Value = Made> {
    let bodies = select(vec![
        br#"{"id": "7"}"#.to_vec(),
        br#"{"id": "8"}"#.to_vec(),
        b"id=7".to_vec(),
        // Latin-1: neither the engine nor the log can read it as text.
        b"<a><id>7</id>\xe9</a>".to_vec(),
        b"<a><id>7</id></a>".to_vec(),
        long_body(),
        Vec::new(),
    ]);
    (
        select(vec!["GET", "POST"]),
        select(vec!["/pay/7", "/pay/8", "/pay/7/refund", "/stock/7"]),
        select(vec![None, Some("Bearer a"), Some("[redacted]")]),
        bodies,
    )
        .prop_map(|(method, path, key, body)| made(method, path, key, body))
}

fn arb_condition() -> impl Strategy<Value = Condition> {
    let source = select(vec![
        ConditionSource::Header("Authorization".into()),
        ConditionSource::QueryParam("page".into()),
        ConditionSource::PathParam("id".into()),
        ConditionSource::JsonPointer("/id".into()),
        ConditionSource::XPath("a/id".into()),
        ConditionSource::FormField("id".into()),
        ConditionSource::BodyRaw,
    ]);
    let operator = select(vec![
        Operator::Exists,
        Operator::Eq("7".into()),
        Operator::Eq("2".into()),
        Operator::Eq("Bearer a".into()),
        Operator::Contains("7".into()),
        Operator::Contains("redacted".into()),
        Operator::Regex("^[0-9]$".into()),
    ]);
    (source, operator).prop_map(|(source, operator)| Condition { source, operator })
}

fn arb_expectation() -> impl Strategy<Value = Expectation> {
    let numbers = || proptest::option::of(0u64..4);
    (
        proptest::option::of(select(vec!["GET", "post"])),
        proptest::option::of(select(vec![
            "/pay/{id}",
            "/pay/*",
            "/pay/{id}/refund",
            "/*",
        ])),
        proptest::collection::vec(arb_condition(), 0..3),
        proptest::collection::vec(arb_condition(), 0..3),
        prop_oneof![
            numbers().prop_map(|count| (count, None, None)),
            (numbers(), numbers()).prop_map(|(min, max)| (None, min, max)),
        ],
    )
        .prop_map(|(method, path, all_of, any_of, numbers)| Expectation {
            method: method.map(String::from),
            path: path.map(String::from),
            conditions: ConditionGroup { all_of, any_of },
            count: numbers.0,
            at_least: numbers.1,
            at_most: numbers.2,
            ..Expectation::default()
        })
}

proptest! {
    #![proptest_config(crate::test_seed::config(2000, 0x7665_7269_6679))]

    #[test]
    fn a_check_says_verified_only_when_the_calls_made_say_so(
        calls in proptest::collection::vec(arb_call(), 0..7),
        expectation in arb_expectation(),
        capacity in 1usize..9,
    ) {
        prop_assume!(expectation.refusal().is_none());
        let verdict = check(&expectation, &log_of(&calls, capacity));
        let truth = calls.iter().filter(|call| is_one(&expectation, call)).count() as u64;
        let Expected { min, max } = expectation.expected();
        let is_true = truth >= min && max.is_none_or(|max| truth <= max);

        prop_assert!(!verdict.verified || is_true, "{truth} made, {verdict:?}");
        prop_assert_eq!(verdict.dropped, calls.len().saturating_sub(capacity) as u64);
        prop_assert!(verdict.found <= truth);
        prop_assert!(truth <= verdict.found + verdict.undecided + verdict.dropped);
        // Nothing hidden, nothing dropped: the check says what is true, both ways.
        if verdict.undecided + verdict.dropped == 0 {
            prop_assert_eq!(verdict.found, truth);
            prop_assert_eq!(verdict.verified, is_true);
        }
        // No doubt is said where the pattern reads nothing the log hides.
        let conditions = &expectation.conditions;
        if conditions.all_of.is_empty() && conditions.any_of.is_empty() {
            prop_assert_eq!(verdict.undecided, 0);
        }
    }
}

/// The property holds of a check that never says "verified", or always doubts: these are the cases each part is for.
#[test]
fn what_the_log_does_not_hold_is_a_doubt_and_never_a_success() {
    let long = made("POST", "/pay/7", Some("Bearer a"), long_body());
    let short = made("POST", "/pay/7", None, br#"{"id": "7"}"#.to_vec());
    let log = log_of(&[short, long], 10);
    let id = json!({ "source": { "type": "JsonPointer", "key": "/id" }, "operator": { "type": "Eq", "value": "7" } });
    let key = |operator| json!({ "source": { "type": "Header", "key": "Authorization" }, "operator": operator });
    let numbers = |condition: &serde_json::Value, numbers: serde_json::Value| {
        let mut expectation =
            json!({ "path": "/pay/{id}", "conditions": { "all_of": [condition] } });
        let fields = expectation.as_object_mut().unwrap();
        fields.extend(numbers.as_object().unwrap().clone());
        let verdict = check(&read(expectation), &log);
        (verdict.verified, verdict.found, verdict.undecided)
    };
    assert_eq!(numbers(&id, json!({})), (true, 1, 1));
    assert_eq!(numbers(&id, json!({ "count": 1 })), (false, 1, 1));
    assert_eq!(numbers(&id, json!({ "at_most": 2 })), (true, 1, 1));
    let is_there = key(json!({ "type": "Exists" }));
    assert_eq!(numbers(&is_there, json!({ "count": 1 })), (true, 1, 0));
    let is_a = key(json!({ "type": "Eq", "value": "Bearer a" }));
    assert_eq!(numbers(&is_a, json!({ "count": 1 })), (false, 0, 1));

    let full = log_of(
        &[
            made("GET", "/a", None, vec![]),
            made("GET", "/a", None, vec![]),
        ],
        1,
    );
    let verdict = |numbers| check(&read(numbers), &full);
    assert!(verdict(json!({ "at_least": 1 })).verified);
    let exact = verdict(json!({ "count": 1 }));
    assert!(!exact.verified);
    assert!(
        exact.message.contains("REQUEST_LOG_MAX_ENTRIES"),
        "{}",
        exact.message
    );
    full.clear(|_, _| true);
    assert!(verdict(json!({ "count": 0 })).verified);
}

#[test]
fn a_relayed_call_is_known_by_its_method_and_path_alone() {
    let log = RequestLog::holding(10);
    let service = mock_service("pay", "ok");
    log.log_proxy(&service, "GET", "/pay/7", "http://backend/7", 200, None);
    let on = |source: serde_json::Value| {
        let conditions =
            json!({ "all_of": [{ "source": source, "operator": { "type": "Eq", "value": "7" } }] });
        let verdict = check(
            &read(json!({ "path": "/pay/{id}", "conditions": conditions })),
            &log,
        );
        (verdict.found, verdict.undecided)
    };
    assert_eq!(on(json!({ "type": "PathParam", "key": "id" })), (1, 0));
    assert_eq!(on(json!({ "type": "PathParam", "key": "other" })), (0, 1));
    assert_eq!(on(json!({ "type": "QueryParam", "key": "page" })), (0, 1));
}

#[test]
fn a_failure_names_the_nearest_calls_the_nearest_first() {
    let calls = [
        made("GET", "/stock/7", None, vec![]),
        made("GET", "/pay/7", None, vec![]),
        made("POST", "/stock/7", None, vec![]),
    ];
    let log = log_of(&calls, 10);
    let expectation = json!({ "method": "post", "path": "/pay/{id}", "count": 2 });
    let verdict = check(&read(expectation), &log);
    assert_eq!(
        verdict.message,
        "Calls expected: exactly 2; found: 0. Nearest calls: GET /pay/7 (404), POST /stock/7 (404), GET /stock/7 (404)."
    );
    // Enough were found, or too many: another call explains nothing.
    let verdict = check(&read(json!({ "path": "/pay/{id}", "at_most": 0 })), &log);
    assert_eq!(verdict.message, "Calls expected: exactly 0; found: 1.");
    assert_eq!(verdict.calls.len(), 1);
}

#[test]
fn a_check_that_would_pass_by_mistake_is_refused() {
    let table = json!({ "source": { "type": "BodyRaw" }, "operator": { "type": "InTable", "value": { "table": "t", "column": "c" } } });
    let regex =
        json!({ "source": { "type": "BodyRaw" }, "operator": { "type": "Regex", "value": "(" } });
    let many =
        vec![json!({ "source": { "type": "BodyRaw" }, "operator": { "type": "Exists" } }); 21];
    for wrong in [
        json!({ "count": 1, "at_least": 1 }),
        json!({ "count": 1, "at_most": 1 }),
        json!({ "at_least": 2, "at_most": 1 }),
        json!({ "group": "shops" }),
        json!({ "method": "PSOT", "count": 0 }),
        json!({ "path": "http://localhost:7342/pay", "count": 0 }),
        json!({ "path": "/pay?page=2", "count": 0 }),
        json!({ "conditions": { "all_of": [table] } }),
        json!({ "conditions": { "any_of": [regex] } }),
        json!({ "conditions": { "all_of": many } }),
    ] {
        assert!(read(wrong.clone()).refusal().is_some(), "{wrong}");
    }
    for right in [
        json!({}),
        json!({ "at_least": 1, "at_most": 1, "method": "post", "path": "/" }),
        json!({ "group": "shops", "service": "pay", "count": 0 }),
    ] {
        assert_eq!(read(right.clone()).refusal(), None, "{right}");
    }
    for unknown in [json!({ "cout": 0 }), json!({ "count": -1 })] {
        assert!(serde_json::from_value::<Expectation>(unknown).is_err());
    }
}
