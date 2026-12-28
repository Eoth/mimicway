// The judge of a check is the engine that chooses a rule, run on the whole request, before the log cuts, hides or drops
// anything: a check that says "verified" must be true of the calls that were really made, those still in progress and
// those whose client went away included.
//
// What this does not see: that every call of a service is noted when it arrives (`server::api::verify_tests`, over
// HTTP); and a path with a `.` or `..` segment, refused before any service is found.
use super::*;
use crate::server::request_log::{Arrived, RequestLog};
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
    end: End,
}

/// How far the call went, with or without its body when it has no answer.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Answered,
    InProgress { read: bool },
    Abandoned { read: bool },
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
        end: End::Answered,
    }
}

fn log_of(calls: &[Made], capacity: usize) -> RequestLog {
    let (log, in_progress) = log_with_calls_in_progress(calls, capacity);
    assert!(in_progress.is_empty());
    log
}

/// The calls in progress are so for as long as what is returned with the log.
fn log_with_calls_in_progress(calls: &[Made], capacity: usize) -> (RequestLog, Vec<Arrived>) {
    let log = RequestLog::holding(capacity);
    let mut in_progress = Vec::new();
    let service = mock_service("pay", "ok");
    for call in calls {
        let captured = Arc::new(CapturedRequest::from_request_data(&call.request));
        let method = &call.request.method;
        let (End::InProgress { read } | End::Abandoned { read }) = call.end else {
            log.log_no_rule(&service, method, call.path, Some(captured));
            continue;
        };
        let arrived = log.arrived(&service, method, call.path, None);
        if read {
            arrived.received(&captured);
        }
        if call.end == (End::InProgress { read }) {
            in_progress.push(arrived);
        }
    }
    (log, in_progress)
}

fn check(expectation: &Expectation, log: &RequestLog) -> Verdict {
    let (entries, dropped) = log.of_services(|_, _| true);
    let until = Instant::now() + TIME_LIMIT;
    Verdict::of(expectation, &entries, dropped, until)
        .unwrap()
        .said()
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
        select(vec![
            End::Answered,
            End::Answered,
            End::InProgress { read: false },
            End::InProgress { read: true },
            End::Abandoned { read: false },
            End::Abandoned { read: true },
        ]),
    )
        .prop_map(|(method, path, key, body, end)| Made {
            end,
            ..made(method, path, key, body)
        })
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
        let (log, in_progress) = log_with_calls_in_progress(&calls, capacity);
        let verdict = check(&expectation, &log);
        let truth = calls.iter().filter(|call| is_one(&expectation, call)).count() as u64;
        let Expected { min, max } = expectation.expected();
        let is_true = truth >= min && max.is_none_or(|max| truth <= max);

        prop_assert!(!verdict.verified || is_true, "{truth} made, {verdict:?}");
        let logged = calls.len() - in_progress.len();
        prop_assert_eq!(verdict.dropped, logged.saturating_sub(capacity) as u64);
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
    full.clear(None);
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
    let reads = |source: serde_json::Value| {
        let condition = json!({ "source": source, "operator": { "type": "Exists" } });
        json!({ "conditions": { "any_of": [condition] } })
    };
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
        json!({ "method": "options", "count": 0 }),
        json!({ "path": "/pay/{id}.json", "count": 0 }),
        json!({ "path": "/pay/a*", "count": 0 }),
        json!({ "path": "/pay/*.json", "count": 0 }),
        json!({ "path": "/pay/{id", "count": 0 }),
        json!({ "path": "/pay/{}", "count": 0 }),
        json!({ "path": "/pay/{a}{b}", "count": 0 }),
        json!({ "path": "/pay/:", "count": 0 }),
        json!({ "path": "/pay/*/capture" }),
        json!({ "path": "/pay/*/", "count": 0 }),
        json!({ "path": "/pay/./a", "count": 0 }),
        json!({ "path": "/pay/%2E%2e/a", "count": 0 }),
        json!({ "path": format!("/pay{}", "/a".repeat(5_000)), "count": 0 }),
        json!({ "service": "a".repeat(9_000), "count": 0 }),
        reads(json!({ "type": "QueryParam", "key": "a".repeat(9_000) })),
        reads(json!({ "type": "JsonPointer", "key": "/a~" })),
        reads(json!({ "type": "JsonPointer", "key": "/a~2" })),
        reads(json!({ "type": "Header", "key": "X Id" })),
        reads(json!({ "type": "Header", "key": "X-Id: " })),
        reads(json!({ "type": "Header", "key": "X-É" })),
        json!({ "conditions": { "any_of": [regex] } }),
        json!({ "conditions": { "all_of": many } }),
        reads(json!({ "type": "JsonPointer", "key": "order.id" })),
        reads(json!({ "type": "JsonPointer", "key": "$.order" })),
        reads(json!({ "type": "XPath", "key": "" })),
        reads(json!({ "type": "XPath", "key": "//id" })),
        reads(json!({ "type": "XPath", "key": "soap:Envelope/Body" })),
        reads(json!({ "type": "XPath", "key": "orders/order[1]" })),
        reads(json!({ "type": "XPath", "key": "order/@id" })),
        reads(json!({ "type": "Header", "key": "" })),
        reads(json!({ "type": "PathParam", "key": " " })),
    ] {
        let check = read(wrong.clone());
        let refused = check.refusal().is_some() || check.wrong_expression().is_some();
        assert!(refused, "{wrong}");
    }
    for right in [
        json!({}),
        json!({ "at_least": 1, "at_most": 1, "method": "post", "path": "/" }),
        json!({ "group": "shops", "service": "pay", "count": 0 }),
        json!({ "path": "/pay/:id/%7Bid%7D/%2A" }),
        json!({ "path": "/pay/{id}/*" }),
        reads(json!({ "type": "Header", "key": "X-Id" })),
        reads(json!({ "type": "JsonPointer", "key": "/a~1b~0" })),
        reads(json!({ "type": "JsonPointer", "key": "" })),
        reads(json!({ "type": "JsonPointer", "key": "/order/id" })),
        reads(json!({ "type": "XPath", "key": "/Envelope/Body/n-1.é_" })),
        reads(json!({ "type": "BodyRaw" })),
    ] {
        assert_eq!(read(right.clone()).refusal(), None, "{right}");
    }
    let exists = json!({ "type": "Exists" });
    let page = json!({ "type": "QueryParam", "key": "page" });
    for unknown in [
        json!({ "cout": 0 }),
        json!({ "count": -1 }),
        json!({ "count": null }),
        json!({ "at_least": null }),
        json!({ "at_most": null }),
        json!({ "path": null }),
        json!({ "method": null }),
        json!({ "service": null }),
        json!({ "group": null }),
        json!({ "conditions": { "allOf": [] } }),
        json!({ "conditions": { "all_of": [{ "source": page, "operator": exists, "not": true }] } }),
        json!({ "conditions": { "any_of": [{ "source": page, "operator": { "type": "Exists", "negate": true } }] } }),
        json!({ "conditions": { "any_of": [{ "source": { "type": "BodyRaw", "path": "/id" }, "operator": exists }] } }),
        json!({ "conditions": { "any_of": [{ "source": page, "operator": { "type": "Equals", "value": "2" } }] } }),
    ] {
        let read = serde_json::from_value::<Expectation>(unknown.clone());
        assert!(read.is_err(), "{unknown}");
    }
    let twice = r#"{"conditions": {"all_of": [{"source": {"type": "BodyRaw"}, "operator": {"type": "Exists"}}], "all_of": []}}"#;
    assert!(serde_json::from_str::<Expectation>(twice).is_err());
}

/// What a check reads is what a rule reads.
#[test]
fn the_conditions_are_those_of_a_rule() {
    let (table, value) = (json!({ "table": "t", "column": "c" }), json!("7"));
    let sources = [
        json!({ "type": "QueryParam", "key": "page" }),
        json!({ "type": "XPath", "key": "a/id" }),
        json!({ "type": "BodyRaw" }),
    ];
    let operators = [
        json!({ "type": "Exists" }),
        json!({ "type": "Regex", "value": value }),
        json!({ "type": "InTable", "value": table }),
    ];
    for source in &sources {
        for operator in &operators {
            let one = json!({ "source": source, "operator": operator });
            let group = json!({ "all_of": [one, one], "any_of": [one] });
            let of_a_rule: ConditionGroup = serde_json::from_value(group.clone()).unwrap();
            assert_eq!(read(json!({ "conditions": group })).conditions, of_a_rule);
        }
    }
}

#[test]
fn a_parameter_that_nothing_names_is_a_doubt() {
    let log = log_of(&[made("GET", "/pay/7", None, vec![])], 10);
    let other = json!({ "all_of": [{ "source": { "type": "PathParam", "key": "ident" }, "operator": { "type": "Exists" } }] });
    let verdict = check(
        &read(json!({ "path": "/pay/{id}", "conditions": other, "count": 0 })),
        &log,
    );
    assert_eq!((verdict.verified, verdict.undecided), (false, 1));
}

#[test]
fn a_check_stops_at_its_time_limit() {
    let log = log_of(&[made("GET", "/pay/7", None, vec![])], 10);
    let (entries, dropped) = log.of_services(|_, _| true);
    let late = Verdict::of(&read(json!({})), &entries, dropped, Instant::now());
    assert!(late.is_none());
}

/// The log cuts a body, not a header nor a parameter.
#[test]
fn a_regular_expression_reads_no_more_than_so_much_of_a_value() {
    let found = |length: usize| {
        let mut call = made("GET", "/pay/7", None, vec![]);
        let query = &mut call.request.query_params;
        query.insert("page".into(), "a".repeat(length));
        let log = log_of(&[call], 10);
        let is = |operator: serde_json::Value| {
            let page =
                json!({ "source": { "type": "QueryParam", "key": "page" }, "operator": operator });
            let conditions = json!({ "all_of": [page] });
            let verdict = check(&read(json!({ "conditions": conditions })), &log);
            (verdict.found, verdict.undecided)
        };
        let regex = is(json!({ "type": "Regex", "value": "^a+$" }));
        (regex, is(json!({ "type": "Contains", "value": "aa" })))
    };
    assert_eq!(found(MAX_SEARCHED), ((1, 0), (1, 0)));
    assert_eq!(found(MAX_SEARCHED + 1), ((0, 1), (1, 0)));
}

#[test]
fn a_path_no_service_in_reach_answers_is_refused() {
    let addresses = || ["/shops/pay/*".to_string(), "/stock/v1/{id}".to_string()];
    let refused = |path: Option<&str>| {
        let expectation = Expectation {
            path: path.map(String::from),
            ..Expectation::default()
        };
        expectation.out_of_reach(addresses()).is_some()
    };
    for path in [
        "/pay/7",
        "/shops/pya/7",
        "/stock/v2/7",
        "/stock/v1",
        "/",
        "/{a}",
    ] {
        assert!(refused(Some(path)), "{path}");
    }
    for path in [
        "/shops/pay/7",
        "/shops/pay",
        "/{group}/pay/7",
        "/stock/v1/7",
        "/*",
    ] {
        assert!(!refused(Some(path)), "{path}");
    }
    assert!(!refused(None));
    assert!(read(json!({})).out_of_reach(Vec::new()).is_some());
}
