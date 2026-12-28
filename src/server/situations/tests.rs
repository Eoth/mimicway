// The situations of a group: which response every combination of what the request asks for and what is on gives, against
// the table of the module written another way; then two services and two runs of tests at once, through the real router.
//
// What this does not see: the bar and the form of the interface (frontend/e2e/situations.spec.js).
use super::*;
use crate::server::scenarios::Answering;
use crate::server::test_support::{auth_disabled, mock_service, serve, temp_data_dir, test_state};
use axum::http::HeaderMap;
use proptest::prelude::*;
use serde_json::{Value, json};

fn rule(name: &str, scenarios: &[&str]) -> Value {
    let answer = |body: &str| json!({"status": 200, "headers": [], "body": [{"type": "Literal", "value": body}]});
    let scenarios: Vec<_> = (scenarios.iter())
        .map(|one| json!({"name": one, "response": answer(one)}))
        .collect();
    json!({
        "name": name, "method": "GET", "sub_path": format!("/{name}"), "action": "mock", "script": null,
        "conditions": {"all_of": [], "any_of": []}, "response": answer("usual"), "scenarios": scenarios
    })
}

fn service(name: &str, rules: Value) -> Service {
    Service {
        group_name: Some("Shops".into()),
        rules: serde_json::from_value(rules).unwrap(),
        ..mock_service(name, "")
    }
}

fn answers(of: &[(&str, &str, &str)]) -> Value {
    of.iter()
        .map(|(service, rule, scenario)| json!({"service": service, "rule": rule, "scenario": scenario}))
        .collect()
}

fn group(situations: Value) -> Group {
    let group =
        json!({"name": "Shops", "code": "shops", "members": ["bob"], "situations": situations});
    serde_json::from_value(group).unwrap()
}

#[test]
fn the_request_is_heard_before_what_is_on() {
    let pay = service("bank", json!([rule("pay", &["refused", "slow"])]));
    let group = group(json!([
        {"name": "down", "answers": answers(&[("bank", "pay", "refused")])},
        {"name": "late", "answers": answers(&[("bank", "pay", "slow")])},
        // Of another service, of another rule, and a scenario that is gone.
        {"name": "aside", "answers": answers(&[("shop", "pay", "slow"), ("bank", "buy", "slow")])},
        {"name": "lost", "answers": answers(&[("bank", "pay", "gone")])},
    ]));
    let names = [
        None,
        Some("down"),
        Some("late"),
        Some("aside"),
        Some("lost"),
        Some("none"),
    ];
    for on in &names[..5] {
        let situations = Situations::default();
        assert!(situations.turn_on(&group, *on));
        assert!(!situations.turn_on(&group, Some("none")));
        assert_eq!(situations.on(&group).as_deref(), *on);
        for situation in names {
            for scenario in [None, Some("refused"), Some("slow"), Some("gone")] {
                let mut headers = HeaderMap::new();
                if let Some(name) = situation {
                    headers.insert("x-mimicway-situation", name.parse().unwrap());
                }
                let mut query = HashMap::new();
                if let Some(name) = scenario {
                    query.insert("mimicway-scenario".to_string(), name.to_string());
                }
                let asked = Asked {
                    headers: &headers,
                    query: &query,
                };
                let of = situations.of(Some(&group), asked);
                let answering = Answering::new(&pay.rules[0], "bank", asked, of);
                let expected = match (scenario, situation.or(*on)) {
                    (Some(asked @ ("refused" | "slow")), _) => (Some(asked), None),
                    (_, Some("down")) => (Some("refused"), Some("down")),
                    (_, Some("late")) => (Some("slow"), Some("late")),
                    _ => (None, None),
                };
                let got = (answering.scenario_name(), answering.situation);
                assert_eq!(got, expected, "on {on:?}, {situation:?}, {scenario:?}");
            }
        }
    }
}

#[test]
fn a_situation_follows_what_is_renamed_in_place() {
    let before = service("bank", json!([rule("a", &["x", "y"]), rule("b", &["x"])]));
    let start = [("bank", "a", "y"), ("bank", "b", "x"), ("shop", "a", "y")];
    let follow = |after: &Service| {
        let mut config = MockConfig {
            services: vec![],
            groups: vec![group(json!([{"name": "s", "answers": answers(&start)}]))],
        };
        follow_renames(&mut config, &before, after);
        serde_json::to_value(&config.groups[0].situations[0].answers).unwrap()
    };
    let cases = [
        (
            "bank",
            json!([rule("a", &["x", "y"]), rule("b", &["x"])]),
            start,
        ),
        (
            "money",
            json!([rule("pay", &["x", "late"]), rule("b", &["x"])]),
            [
                ("money", "pay", "late"),
                ("money", "b", "x"),
                ("shop", "a", "y"),
            ],
        ),
        // Moved, not renamed.
        (
            "bank",
            json!([rule("b", &["x"]), rule("a", &["y", "x"])]),
            start,
        ),
        // Two rules that take each other's name are two rules moved.
        (
            "bank",
            json!([rule("b", &["x", "y"]), rule("a", &["x"])]),
            start,
        ),
        // Removed, or one more: nothing says that the other is the same.
        ("bank", json!([rule("c", &["x"])]), start),
        (
            "bank",
            json!([rule("c", &["y"]), rule("b", &["x"]), rule("d", &["x"])]),
            start,
        ),
        (
            "bank",
            json!([rule("a", &["z"]), rule("b", &["z"])]),
            [("bank", "a", "y"), ("bank", "b", "z"), ("shop", "a", "y")],
        ),
    ];
    for (at, (name, rules, expected)) in cases.into_iter().enumerate() {
        assert_eq!(
            follow(&service(name, rules)),
            answers(&expected),
            "case {at}"
        );
    }
    let mut moved = service("money", json!([rule("pay", &["x", "y"])]));
    moved.group_name = None;
    assert_eq!(follow(&moved), answers(&start));
}

#[test]
fn an_answer_left_under_a_name_goes_when_the_name_is_taken_again() {
    let before = service("bank", json!([rule("pay", &["refused"])]));
    let start = [
        ("bank", "buy", "closed"),
        ("shop", "pay", "old"),
        ("bank", "pay", "refused"),
    ];
    for (name, rule_name, expected) in [
        (
            "bank",
            "buy",
            vec![("shop", "pay", "old"), ("bank", "buy", "refused")],
        ),
        (
            "shop",
            "pay",
            vec![("shop", "buy", "closed"), ("shop", "pay", "refused")],
        ),
    ] {
        let after = service(name, json!([rule(rule_name, &["refused"])]));
        let mut config = MockConfig {
            services: vec![],
            groups: vec![group(json!([{"name": "s", "answers": answers(&start)}]))],
        };
        follow_renames(&mut config, &before, &after);
        let situation = &config.groups[0].situations[0];
        assert_eq!(
            serde_json::to_value(&situation.answers).unwrap(),
            answers(&expected)
        );
        assert_eq!(scenario_in(situation, name, rule_name), Some("refused"));
    }
}

#[test]
fn a_name_taken_again_is_stale_in_every_situation() {
    let before = service("bank", json!([rule("a", &["slow", "down"])]));
    let after = service("bank", json!([rule("b", &["slow", "down"])]));
    // `b` was deleted after the first situation was written, which says nothing of `a`.
    let mut config = MockConfig {
        services: vec![],
        groups: vec![group(json!([
            {"name": "one", "answers": answers(&[("bank", "b", "down"), ("bank", "c", "down")])},
            {"name": "two", "answers": answers(&[("bank", "a", "slow")])},
        ]))],
    };
    follow_renames(&mut config, &before, &after);
    let [one, two] = &config.groups[0].situations[..] else {
        panic!("two situations");
    };
    assert_eq!(scenario_in(one, "bank", "b"), None);
    assert_eq!(scenario_in(one, "bank", "c"), Some("down"));
    assert_eq!(scenario_in(two, "bank", "b"), Some("slow"));
}

proptest! {
    #![proptest_config(crate::test_seed::config(1024, 0x7369_7475_3031))]

    /// Whatever is renamed, deleted or created, one change after the other, the group can still be saved: names are
    /// drawn from three, so that each is left and taken again.
    #[test]
    fn a_group_can_be_saved_after_any_changes_of_its_services(
        first in proptest::collection::vec((0..3usize, 0..3usize), 0..6),
        changes in proptest::collection::vec((0..3usize, 0..3usize, proptest::collection::vec(0..3usize, 0..3)), 1..8),
    ) {
        const NAMES: [&str; 3] = ["a", "b", "c"];
        let of = |name: usize, rules: &[usize]| {
            service(NAMES[name], rules.iter().map(|one| rule(NAMES[*one], &["x"])).collect())
        };
        let mut said: Vec<_> = first.iter().map(|(s, r)| (NAMES[*s], NAMES[*r], "x")).collect();
        said.sort();
        said.dedup();
        let mut config = MockConfig {
            services: vec![of(0, &[0, 1])],
            groups: vec![group(json!([{"name": "s", "answers": answers(&said)}]))],
        };
        for (at, name, rules) in changes {
            let after = of(name, &rules);
            let taken = config.services.iter().position(|one| one.name == after.name);
            if at >= config.services.len() {
                if taken.is_none() {
                    config.services.push(after);
                }
            } else if taken.is_none_or(|taken| taken == at) {
                let before = std::mem::replace(&mut config.services[at], after.clone());
                let chosen = |service: &Service| {
                    let rule = service.rules.first()?;
                    scenario_in(&config.groups[0].situations[0], &service.name, &rule.name).map(str::to_string)
                };
                let was = chosen(&before);
                // The one rule of a service is the same under another name.
                let one_rule = before.rules.len() == 1 && after.rules.len() == 1;
                follow_renames(&mut config, &before, &after);
                if one_rule && was.is_some() {
                    let rule = &after.rules[0].name;
                    prop_assert!(scenario_in(&config.groups[0].situations[0], &after.name, rule).is_some());
                }
            } else {
                config.services.remove(at);
            }
            let kept = crate::server::validation::check_situations(&config.groups[0].situations);
            prop_assert!(kept.is_ok(), "{:?}", config.groups[0].situations);
        }
    }
}

async fn call(base: &str, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let request = reqwest::Client::new().request(method.parse().unwrap(), format!("{base}{path}"));
    let request = match body {
        Some(body) => request.json(&body),
        None => request,
    };
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    (status, response.json().await.unwrap_or_default())
}

/// The answers of the two services to a run of tests that names a situation, or none.
async fn run(base: &str, situation: Option<&str>) -> [String; 2] {
    let get = async |path: &str| {
        let request = reqwest::Client::new().get(format!("{base}{path}"));
        let request = match situation {
            Some(name) => request.header("X-Mimicway-Situation", name),
            None => request,
        };
        request.send().await.unwrap().text().await.unwrap()
    };
    [get("/shops/bank/pay").await, get("/shops/shop/buy").await]
}

#[tokio::test]
async fn one_situation_changes_two_services_and_two_runs_have_each_their_own() {
    let situations = json!([
        {"name": "down", "answers": answers(&[("bank", "pay", "refused"), ("shop", "buy", "closed")])},
        {"name": "late", "answers": answers(&[("bank", "pay", "slow")])},
    ]);
    let config = MockConfig {
        services: vec![
            service("bank", json!([rule("pay", &["refused", "slow"])])),
            service("shop", json!([rule("buy", &["closed"])])),
        ],
        groups: vec![group(json!([]))],
    };
    let data = temp_data_dir("situations");
    let state = test_state(&data, config, auth_disabled()).await;
    let log = state.request_log.clone();
    let base = serve(crate::server::build_router(state, &data)).await;

    let body = json!({ "situations": situations });
    let saved = call(&base, "PUT", "/api/groups/Shops/situations", Some(body)).await;
    assert_eq!((saved.0, &saved.1["situations"]), (200, &situations));
    assert_eq!(saved.1["members"], json!(["bob"]));
    let twice = json!({"situations": [{"name": "a", "answers": answers(&[("s", "r", "x"), ("s", "r", "y")])}]});
    for refused in [
        twice,
        json!({"situations": [{"name": "a b"}]}),
        json!({"situations": [{"name": "a"}, {"name": "a"}]}),
        json!({"situations": vec![json!({"name": "a"}); 51]}),
    ] {
        let refused = call(&base, "PUT", "/api/groups/Shops/situations", Some(refused)).await;
        assert_eq!(refused.0, 400, "{}", refused.1);
    }

    let turn = async |name: Option<&str>| {
        let body = json!({ "situation": name });
        call(&base, "PUT", "/api/groups/Shops/situation", Some(body))
            .await
            .0
    };
    let on = async || call(&base, "GET", "/api/situations", None).await.1;
    assert_eq!(run(&base, None).await, ["usual", "usual"]);
    assert_eq!(on().await, json!({}));
    assert_eq!(turn(Some("down")).await, 200);
    assert_eq!(on().await, json!({"Shops": "down"}));
    let (first, second, third, fourth) = tokio::join!(
        run(&base, None),
        run(&base, Some("late")),
        run(&base, Some("down")),
        run(&base, Some("usual")),
    );
    assert_eq!(first, ["refused", "closed"]);
    assert_eq!(second, ["slow", "usual"]);
    assert_eq!(third, ["refused", "closed"]);
    assert_eq!(fourth, ["usual", "usual"]);
    let entries = serde_json::to_value(log.recent(200)).unwrap();
    let of = |name: &str| {
        let entries = entries.as_array().unwrap().iter();
        entries.filter(|one| one["situation"] == name).count()
    };
    assert_eq!([of("down"), of("late")], [4, 1]);

    assert_eq!(turn(Some("none")).await, 400);
    assert_eq!(turn(None).await, 200);
    assert_eq!(run(&base, None).await, ["usual", "usual"]);

    // It stays on through a change of something else, under the new name of a service, and goes with its situation.
    assert_eq!(turn(Some("down")).await, 200);
    let path = "/api/groups/Shops/services/bank";
    let mut bank = call(&base, "GET", path, None).await.1;
    bank["name"] = json!("money");
    assert_eq!(call(&base, "PUT", path, Some(bank)).await.0, 200);
    let get = async |path: &str| {
        reqwest::get(format!("{base}{path}"))
            .await
            .unwrap()
            .text()
            .await
    };
    assert_eq!(get("/shops/money/pay").await.unwrap(), "refused");
    let silent = json!({"name": "Shops", "code": "shops"});
    let kept = call(&base, "PUT", "/api/groups/Shops", Some(silent))
        .await
        .1;
    assert_eq!(kept["situations"][0]["answers"][0]["service"], "money");
    assert_eq!(kept["members"], json!(["bob"]));
    assert_eq!(on().await, json!({"Shops": "down"}));
    let body = json!({"situations": [situations[1]]});
    assert_eq!(
        call(&base, "PUT", "/api/groups/Shops/situations", Some(body))
            .await
            .0,
        200
    );
    assert_eq!(on().await, json!({}));
    assert_eq!(get("/shops/money/pay").await.unwrap(), "usual");
}
