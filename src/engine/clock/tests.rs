// The time of a response: the texts that say one, against dates and durations drawn and written apart from the reader;
// every place of a response that reads the time, under a fixed one; then requests through the real router.
//
// What this does not see: a new source of time added by a dependency (the sources of this crate are read, not theirs),
// and the time field of the service form (frontend/e2e/frozen-time.spec.js).
use super::*;
use crate::engine::script::{ScriptContext, ScriptEngine};
use crate::models::{MockConfig, Service};
use crate::server::test_support::{auth_disabled, mock_service, serve, temp_data_dir, test_state};
use crate::server::validation::validate_service;
use proptest::prelude::*;
use serde_json::json;
use std::collections::HashMap;

const DAY: i64 = 86_400_000;

#[test]
fn a_time_is_read_as_it_is_written() {
    let fixed = |text: &str| match Clock::parse(text) {
        Some(Clock::Fixed(instant)) => Some(instant),
        _ => None,
    };
    // From `date -u -d <text> +%s%3N`.
    assert_eq!(fixed("1970-01-01"), Some(0));
    assert_eq!(fixed(" 2024-02-29T23:59:59.250Z "), Some(1_709_251_199_250));
    assert_eq!(fixed("2026-12-31T10:00:00+02:00"), Some(1_798_704_000_000));
    assert_eq!(fixed("9999-12-31T23:59:59.999Z"), Some(LAST));
    let shifted = [
        ("+2d", 2 * DAY),
        ("2d", 2 * DAY),
        ("-1h30m", -5_400_000),
        ("+1d2h3m4s", DAY + 7_384_000),
        ("90m", 5_400_000),
        ("+0s", 0),
    ];
    for (text, by) in shifted {
        assert_eq!(Clock::parse(text), Some(Clock::Shifted(by)), "{text}");
    }
    let unreadable = [
        "",
        "+",
        "-",
        "2",
        "+2",
        "d",
        "+d",
        "+2w",
        "+2D",
        "+1m1h",
        "+1h1h",
        "+1h 30m",
        "1.5h",
        "--1d",
        "+-1d",
        "tomorrow",
        "1969-12-31",
        "2026-02-30",
        "2026-12-31T25:00",
        "1969-12-31T23:59:59+00:00",
        "1970-01-01T00:00+01:00",
        "9999-12-31T23:59:59-01:00",
        "+3000000d",
        "+99999999999999999999d",
        "+9223372036854775807d",
        "2é",
        "é",
    ];
    for text in unreadable {
        assert_eq!(Clock::parse(text), None, "{text}");
    }
}

proptest! {
    #![proptest_config(crate::test_seed::config(512, 0x636c_6f63_6b31))]

    #[test]
    fn any_instant_and_any_duration_are_read_back(
        instant in 0..=LAST, offset in -1439..1440i64,
        days in 0..3000i64, hours in 0..100i64, minutes in 0..100i64, seconds in 0..100i64, back: bool, junk in "\\PC{0,12}",
    ) {
        // The local time of a place `offset` minutes from UTC names the same instant.
        let local = instant + offset * 60_000;
        if (0..=LAST).contains(&local) {
            let sign = if offset < 0 { '-' } else { '+' };
            let (h, m) = (offset.abs() / 60, offset.abs() % 60);
            let date = super::super::template_dates::format_millis(local, "yyyy-MM-ddTHH:mm:ss.SSS");
            prop_assert_eq!(Clock::parse(&format!("{date}{sign}{h:02}:{m:02}")), Some(Clock::Fixed(instant)));
        }
        let total = ((days * 24 + hours) * 60 + minutes) * 60 + seconds;
        let sign = if back { "-" } else { "+" };
        let by = if back { -total } else { total } * 1000;
        prop_assert_eq!(
            Clock::parse(&format!("{sign}{days}d{hours}h{minutes}m{seconds}s")),
            Some(Clock::Shifted(by))
        );
        // Whatever the text, a time that is read is one a response can write.
        if let Some(clock) = Clock::parse(&junk) {
            prop_assert!((0..=LAST).contains(&clock.now_ms()));
        }
        prop_assert!((0..=LAST).contains(&Clock::Shifted(by).now_ms()));
    }
}

fn in_script(code: &str) -> String {
    let nothing = ScriptContext {
        body: String::new(),
        headers: HashMap::new(),
        query_params: HashMap::new(),
        path_params: HashMap::new(),
    };
    ScriptEngine::new().execute(code, &nothing).unwrap().value
}

#[test]
fn scripts_and_fake_data_read_the_time_that_is_set() {
    crate::test_seed::draw_from(0x636c_6f63_6b32);
    // The last second of a leap day.
    let clock = Clock::parse("2024-02-29T23:59:59.250Z").unwrap();
    CLOCK.sync_scope(clock, || {
        for (code, expected) in [
            ("now_ms()", "1709251199250"),
            ("now_iso()", "2024-02-29T23:59:59Z"),
            ("year()", "2024"),
            ("date_now()", "2024-02-29"),
            (r#"date_now("fr")"#, "29/02/2024"),
            ("date_past(60)", "2023-12-31"),
            (r#"date_future(1, "en")"#, "03/01/2024"),
            (r#"fake("TimestampMs")"#, "1709251199250"),
        ] {
            assert_eq!(in_script(code), expected, "{code}");
        }
        for _ in 0..200 {
            let (past, future) = (
                in_script(r#"fake("DatePast")"#),
                in_script(r#"fake("DateFuture")"#),
            );
            assert!(
                ("2019-03-02".."2024-02-29").contains(&past.as_str()),
                "{past}"
            );
            assert!(
                ("2024-03-01".."2029-02-28").contains(&future.as_str()),
                "{future}"
            );
        }
    });
    let real: i64 = in_script("now_ms()").parse().unwrap();
    assert!((of_the_machine() - real).abs() < 60_000);
}

#[test]
fn what_makes_a_response_reads_no_other_clock() {
    let sources = [
        ("template.rs", include_str!("../template.rs")),
        ("template_dates.rs", include_str!("../template_dates.rs")),
        ("renderer.rs", include_str!("../renderer.rs")),
        ("script.rs", include_str!("../script.rs")),
        ("script_json.rs", include_str!("../script_json.rs")),
        ("fake.rs", include_str!("../fake.rs")),
        ("escape.rs", include_str!("../escape.rs")),
    ];
    for (name, source) in sources {
        let code = source.split("mod tests").next().unwrap();
        assert!(
            !code.contains("SystemTime"),
            "{name} reads the time of the machine"
        );
    }
}

const BODY: &str = r#"{{now_ms}} {{now_epoch}} {{now_iso}} {{now_iso | date("dd/MM/yyyy")}} {{script}} {{fake.TimestampMs}}"#;

fn service(clock: Option<&str>) -> Service {
    let response = |delay_ms: u64| {
        json!({
            "status": 200, "headers": [{"name": "X-Now", "value": "{{now_iso}}"}],
            "body": [{"type": "Template", "template": BODY}],
            "chaos": {"delay_ms": delay_ms, "error_rate": 0.0, "error_status": 500}
        })
    };
    let mut stream = response(0);
    stream["events"] = json!({"events": [{"event": null, "data": "{{now_iso}}", "delay_ms": 0}]});
    Service {
        clock: clock.map(str::to_string),
        rules: serde_json::from_value(json!([{
            "name": "now", "method": "GET", "sub_path": null, "action": "mock", "script": "now_iso()",
            "conditions": {"all_of": [], "any_of": []},
            "response": response(0),
            "scenarios": [{"name": "slow", "response": response(120)}, {"name": "stream", "response": stream}]
        }]))
        .unwrap(),
        ..mock_service("calendar", "")
    }
}

async fn served(service: Service) -> (String, crate::server::request_log::RequestLog) {
    let data = temp_data_dir("clock");
    let config = MockConfig {
        services: vec![service],
        groups: vec![],
    };
    let state = test_state(&data, config, auth_disabled()).await;
    let log = state.request_log.clone();
    (serve(crate::server::build_router(state, &data)).await, log)
}

/// The status, the header and the body of a call.
async fn get(base: &str, query: &str, headers: &[(&str, &str)]) -> (u16, String, String) {
    let mut request = reqwest::Client::new().get(format!("{base}/calendar{query}"));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = request.send().await.unwrap();
    let now = response.headers().get("x-now");
    let now = now
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default();
    (
        response.status().as_u16(),
        now,
        response.text().await.unwrap(),
    )
}

const TIME: &str = "X-Mimicway-Time";

#[tokio::test]
async fn the_same_request_at_the_same_frozen_time_gets_the_same_bytes() {
    let (base, _) = served(service(None)).await;
    let at = |second: u32| format!("2024-02-29T23:59:{second:02}Z");
    let expected = |second: u32| {
        let epoch = 1_709_251_140 + second;
        let now = at(second);
        (
            200,
            now.clone(),
            format!("{epoch}000 {epoch} {now} 29/02/2024 {now} {epoch}000"),
        )
    };
    // Together on one server, each at its own time, across the delay of a response.
    let slow = ("X-Mimicway-Scenario", "slow");
    let calls = (0..40).map(|i| {
        let (base, second) = (&base, i % 20);
        async move {
            let time = at(second);
            let both = [(TIME, time.as_str()), slow];
            let headers = if i % 2 == 0 { &both[..] } else { &both[..1] };
            (second, get(base, "", headers).await)
        }
    });
    for (second, got) in futures_util::future::join_all(calls).await {
        assert_eq!(got, expected(second));
    }
    let stream = [(TIME, "2024-02-29"), ("X-Mimicway-Scenario", "stream")];
    let (_, now, events) = get(&base, "", &stream).await;
    assert_eq!(now, "2024-02-29T00:00:00Z");
    assert_eq!(events.trim(), "data: 2024-02-29T00:00:00Z");
}

fn millis(text: &str) -> i64 {
    iso_to_millis(text).unwrap()
}

#[tokio::test]
async fn a_request_says_its_time_else_the_service_does_else_it_is_the_real_one() {
    let (base, log) = served(service(Some("2024-02-29"))).await;
    let frozen = "2024-02-29T00:00:00Z";
    assert_eq!(get(&base, "", &[]).await.1, frozen);
    assert_eq!(get(&base, "", &[(TIME, " ")]).await.1, frozen);
    for (query, headers) in [
        ("", vec![(TIME, "2001-01-01")]),
        ("?mimicway-time=2001-01-01T00:00:00Z", vec![]),
        ("", vec![("Cookie", "a=b; mimicway-time=2001-01-01")]),
        ("?mimicway-time=2002-01-01", vec![(TIME, "2001-01-01")]),
    ] {
        assert_eq!(
            get(&base, query, &headers).await.1,
            "2001-01-01T00:00:00Z",
            "{query} {headers:?}"
        );
    }
    // A duration is from the real time, not from the frozen one: `+0s` leaves the time of the service.
    for (query, header, by) in [
        ("", "+0s", 0),
        ("", "-1h", -3_600_000),
        ("?mimicway-time=+2d", "", 2 * DAY),
    ] {
        let got = millis(&get(&base, query, &[(TIME, header)]).await.1);
        assert!(
            (got - by - of_the_machine()).abs() < 60_000,
            "{query}{header}"
        );
    }
    let (status, _, message) = get(&base, "", &[(TIME, "tomorrow")]).await;
    assert_eq!(status, 400);
    assert!(message.contains("2026-12-31T10:00:00Z"), "{message}");
    let last = serde_json::to_value(log.recent(1)).unwrap();
    assert_eq!(last[0]["status"], 400);
    assert_eq!(last[0]["rule_matched"], "now");
}

#[tokio::test]
async fn the_rule_tester_reads_the_time_of_the_service_and_of_the_captured_request() {
    let (base, _) = served(service(None)).await;
    for (clock, headers, expected, unreadable) in [
        (
            json!("2024-02-29"),
            json!({}),
            "2024-02-29T00:00:00Z",
            false,
        ),
        // A name that HTTP refuses, in a request written by hand, hides nothing.
        (
            json!(null),
            json!({"x-mimicway-time": "2001-01-01", "not a name": "x"}),
            "2001-01-01T00:00:00Z",
            false,
        ),
        // A mock answers 400: the tester says so, and goes on at the time of the service.
        (
            json!("2024-02-29"),
            json!({"x-mimicway-time": "31 décembre"}),
            "2024-02-29T00:00:00Z",
            true,
        ),
    ] {
        let request = json!({
            "clock": clock, "method": "GET", "sub_path": null, "conditions": {"all_of": [], "any_of": []},
            "script": "now_iso()", "response_headers": [{"name": "X-Now", "value": "{{now_iso}} {{script}}"}],
            "request": {"method": "GET", "remaining_path": "/", "headers": headers}
        });
        let answer = reqwest::Client::new().post(format!("{base}/api/rule-test"));
        let answer: serde_json::Value = answer
            .json(&request)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            answer["response_headers"][0]["value"],
            format!("{expected} {expected}"),
            "{answer}"
        );
        assert_eq!(answer["unreadable_time"], unreadable, "{answer}");
    }
}

#[test]
fn a_service_keeps_a_time_that_can_be_read() {
    let kept = serde_json::to_value(service(Some("+2d"))).unwrap();
    assert_eq!(kept["clock"], "+2d");
    assert!(
        serde_json::to_value(service(None))
            .unwrap()
            .get("clock")
            .is_none()
    );
    assert!(validate_service(&service(Some("+2d"))).is_ok());
    for text in ["", "tomorrow", "2026-02-30"] {
        let refusal = validate_service(&service(Some(text))).unwrap_err();
        assert_eq!(refusal.field, "clock");
        assert!(refusal.message.contains("+2d"), "{}", refusal.message);
    }
}
