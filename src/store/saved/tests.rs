//! The judges: the files that the releases themselves saved of one configuration (`given.json`, sent to each by
//! `PUT /api/config`), and the reading of what is written, on drawn configurations. Not seen here: that the releases
//! read what is written now, which was tried by hand when this format was made: 0.3.0 to 0.5.3 do, the two before do not
//! (they want `rewrite_directory_urls`).
use super::*;
use crate::models::Service;
use crate::server::test_support::mock_service;
use proptest::prelude::*;
use serde_json::json;

fn given() -> MockConfig {
    serde_json::from_str(include_str!("given.json")).unwrap()
}

#[test]
fn what_each_release_saved_is_read_as_it_was_given() {
    for (releases, saved) in [
        ("0.1.0 to 0.3.0", include_str!("by-0.1.0-to-0.3.0.yaml")),
        ("0.4.0 to 0.5.3", include_str!("by-0.4.0-to-0.5.3.yaml")),
        ("this one", include_str!("version-2.yaml")),
    ] {
        assert_eq!(read(saved).unwrap(), given(), "{releases}");
    }
}

/// A change of this file is a change of the format: what is left out of the files already saved has to stay the same.
#[test]
fn the_format_is_the_one_of_its_version() {
    let written = text(&given()).unwrap();
    if std::env::var_os("UPDATE_SAVED").is_some() {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/store/saved/version-2.yaml"
        );
        std::fs::write(file, &written).unwrap();
        return;
    }
    assert_eq!(written, include_str!("version-2.yaml"));
    let before = include_str!("by-0.4.0-to-0.5.3.yaml").len();
    assert!(
        written.len() * 5 < before * 4,
        "{} of {before}",
        written.len()
    );
}

#[test]
fn a_file_of_a_later_format_is_refused_in_words() {
    let later = "version: 3 # of the format\nservices: []\ngroups: []\n";
    let why = read(later).unwrap_err();
    assert!(
        why.contains("version 3") && why.contains("version 2"),
        "{why}"
    );
    for earlier in [
        "services: []\ngroups: []\n",
        "version: 1\nservices: []\ngroups: []\n",
        "version: ours\nservices: []\ngroups: []\n",
    ] {
        assert_eq!(read(earlier).unwrap(), MockConfig::empty());
    }
}

#[test]
fn the_version_is_read_however_it_is_written() {
    let rest = "services: []\ngroups: []\n";
    for later in [
        "\"version\": 3\n",
        "version : 3\n",
        "version: '3'\n",
        "version: 2.1\n",
        "version: 99999999999999999999999999\n",
        "\u{feff}version: 3\n",
    ] {
        let why = read(&format!("{later}{rest}")).expect_err(later);
        assert!(why.contains("up to version 2"), "{later}: {why}");
    }
    let marked = format!("\u{feff}{rest}");
    assert_eq!(read(&marked).unwrap(), MockConfig::empty());
    let json = r#"{"services": [], "groups": [], "version": 3}"#;
    assert!(newer(json).is_some());
    // A text of several lines may have one that looks like the key.
    let inside = "services: []\ngroups: []\nnote: \"a\nversion: 3\nb\"\n";
    assert_eq!(read(inside).unwrap(), MockConfig::empty());
}

fn answering(name: &str, bodies: &[String]) -> Service {
    let rules = bodies.iter().enumerate().map(|(at, body)| {
        json!({
            "name": format!("r{at}"), "method": "GET", "action": "mock", "conditions": {},
            "response": {"body": [{"type": "Literal", "value": body}]},
        })
    });
    Service {
        rules: rules
            .map(|rule| serde_json::from_value(rule).unwrap())
            .collect(),
        ..mock_service(name, "")
    }
}

/// As many as the caps let there be in several groups, all with one body: a reader bounds what anchors unfold to.
#[test]
fn a_body_that_thousands_of_rules_share_is_written_once() {
    let body = "a long body, ".repeat(300);
    let config = MockConfig {
        services: (0..5)
            .map(|at| answering(&format!("s{at}"), &vec![body.clone(); 1_000]))
            .collect(),
        groups: vec![],
    };
    let written = text(&config).unwrap();
    assert_eq!(written.matches(&body).count(), 1);
    assert_eq!(read(&written).unwrap(), config);
}

fn a_body() -> impl Strategy<Value = String> {
    prop_oneof![
        // Few enough to be drawn several times.
        (0..3_usize).prop_map(|at| format!("shared {at} ").repeat(12)),
        prop::sample::select(vec![
            "", "~", "42", "version: 3", "\nversion: 3\n", "*body-0011223344556677", "&body-0011223344556677",
            "body: *body-0011223344556677 and something to make it long enough to be shared by the others",
            "- a\n- b: 'c'\n  \n\n", " leading", "trailing \n", "#not a comment", "\u{feff}é\u{85}\t\r\n",
        ])
        .prop_map(str::to_string),
        "\\PC{0,80}",
    ]
}

fn a_service(name: &'static str) -> impl Strategy<Value = Service> {
    let response = (
        a_body(),
        any::<bool>(),
        0..3_u16,
        prop::option::of(0..2_u64),
    )
        .prop_map(|(body, empty, status, delay)| {
            let body = if empty {
                json!([])
            } else {
                json!([{"type": "Template", "template": body}])
            };
            let chaos = delay.map(|delay| json!({"delay_ms": delay, "error_status": 500 + status}));
            json!({"status": 200 + status, "body": body, "chaos": chaos})
        });
    let rule = (prop::collection::vec(response, 1..3), any::<[bool; 4]>()).prop_map(
        |(mut responses, [all, any, script, path])| {
            let condition =
                json!([{"source": {"type": "BodyRaw"}, "operator": {"type": "Exists"}}]);
            let listed = |there: bool| if there { condition.clone() } else { json!([]) };
            let response = responses.pop();
            let scenarios = responses
                .iter()
                .map(|one| json!({"name": "s", "response": one}));
            serde_json::from_value(json!({
                "name": "r", "method": "GET", "action": if path { "proxy" } else { "mock" },
                "sub_path": path.then_some(""), "script": script.then_some("1"),
                "conditions": {"all_of": listed(all), "any_of": listed(any)},
                "response": response, "scenarios": scenarios.collect::<Vec<_>>(),
            }))
            .unwrap()
        },
    );
    prop::collection::vec(rule, 0..5).prop_map(move |rules| Service {
        rules,
        ..mock_service(name, "")
    })
}

proptest! {
    #![proptest_config(crate::test_seed::config(512, 0x5a7e))]

    #[test]
    fn what_is_written_is_read_back_and_is_never_longer(services in (a_service("a"), a_service("b"))) {
        let config = MockConfig { services: vec![services.0, services.1], groups: vec![] };
        let written = text(&config).unwrap();
        prop_assert_eq!(&read(&written).unwrap(), &config, "{}", written);
        let whole = yaml_serde::to_string(&config).unwrap();
        prop_assert!(written.len() <= whole.len() + "version: 2\n".len());
        prop_assert_eq!(length(&config), serde_json::to_vec(&config).unwrap().len());
    }

    #[test]
    fn a_text_is_given_when_it_fits_and_only_then(
        services in (a_service("a"), a_service("b")),
        share in 0..100_usize,
    ) {
        let config = MockConfig { services: vec![services.0, services.1], groups: vec![] };
        let written = text(&config).unwrap();
        let long = written.len();
        prop_assert_eq!(text_within(&config, long).unwrap(), Some(written));
        for most in [long - 1, long * share / 100] {
            prop_assert_eq!(text_within(&config, most).unwrap(), None, "{} of {}", most, long);
        }
    }
}
