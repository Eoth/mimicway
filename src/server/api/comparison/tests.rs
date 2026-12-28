//! The judge of a comparison is the API itself: the verdicts are followed call by call, on the real routes with real
//! tokens, and each must be answered as the comparison said. Once followed, the same file compares as what is here.
use super::super::authz_tests::start_on;
use crate::models::MockConfig;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use serde_json::{Value, json};

fn rule(name: &str, status: u16) -> Value {
    json!({
        "name": name, "method": "GET", "sub_path": null, "action": "mock", "script": null,
        "conditions": {"all_of": [], "any_of": []},
        "response": {"status": status, "headers": [], "body": [], "chaos": null}
    })
}

fn service(name: &str, group: Option<&str>, listen_path: &str, rules: Vec<Value>) -> Value {
    json!({
        "name": name, "group_name": group, "listen_path": listen_path, "real_target_url": "",
        "is_mocked": true, "wsdl_mode": "auto", "rules": rules
    })
}

// Names that meet: the same group in another case, a service named as the code of a group, a code taken by another
// group, a name with spaces around it or that no service may have.
fn any_group(names: &'static [&'static str]) -> impl Strategy<Value = Value> {
    let name = prop::sample::select(names);
    let code = prop::sample::select(&["teama", "opsss", "", "x"][..]);
    (name, code, any::<bool>())
        .prop_map(|(name, code, own)| json!({"name": name, "code": code, "admins": if own { vec!["alice"] } else { vec!["dan"] }, "members": ["bob"]}))
}

fn any_service(names: &'static [&'static str]) -> impl Strategy<Value = Value> {
    let name = prop::sample::select(names);
    let group = prop::sample::select(&[None, Some("team"), Some("ops"), Some("nowhere")][..]);
    let rules = prop::sample::subsequence(vec!["r1", "r2", "r3"], 0..=3).prop_shuffle();
    let rules = rules.prop_flat_map(|names| {
        let status = prop::sample::select(&[200_u16, 201][..]);
        prop::collection::vec(status, names.len()).prop_map(move |statuses| {
            let both = names.iter().zip(statuses);
            both.map(|(name, status)| rule(name, status)).collect()
        })
    });
    let path = prop::sample::select(&["", "/p"][..]);
    (name, group, path, rules).prop_map(|(name, group, path, rules): (_, _, _, Vec<Value>)| {
        service(name, group, path, rules)
    })
}

/// The configuration that creating these groups, then these services, leaves: what cannot be created is left out.
fn stored(groups: Vec<Value>, services: Vec<Value>) -> MockConfig {
    let mut config = MockConfig::empty();
    for group in groups {
        let group = serde_json::from_value(group).unwrap();
        if let Ok(group) = super::check_group_identity(&config, group, None) {
            config.groups.push(group);
        }
    }
    for service in services {
        let service = serde_json::from_value(service).unwrap();
        if super::check_service_slot(&config, &service, None).is_ok() {
            config.services.push(service);
        }
    }
    config
}

fn path_of(verdict: &Value) -> String {
    let name = verdict["name"].as_str().unwrap();
    match verdict["group_name"].as_str() {
        Some(group) => format!("/groups/{group}/services/{name}"),
        None => format!("/services/{name}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_comparison_says_is_what_the_api_does() {
    let mut runner =
        proptest::test_runner::TestRunner::new(crate::test_seed::config(1, 0x636f_6d70_6172_6501));
    let here = (
        prop::collection::vec(any_group(&["team", "ops"]), 0..3),
        prop::collection::vec(any_service(&["a", "b", "teama"]), 0..6),
    );
    let file = (
        prop::collection::vec(any_group(&["team", "ops", "TEAM", " ops ", ""]), 0..4),
        prop::collection::vec(
            any_service(&["a", "b", " a ", "teama", "opsss", "a b"]),
            0..7,
        ),
    );
    let users = prop::sample::select(
        &[
            "root",
            "root",
            "alice",
            "bob",
            "a write token",
            "an admin token",
        ][..],
    );
    let drawn = (here, file, users, any::<bool>());
    let mut seen = std::collections::BTreeMap::new();
    for _ in 0..80 {
        let ((groups, services), (file_groups, mut file_services), user, exported) =
            drawn.new_tree(&mut runner).unwrap().current();
        let config = stored(groups, services);
        let mut names: Vec<String> = config.groups.iter().map(|g| g.name.clone()).collect();
        let app = start_on(config, None).await;
        let scope = match user {
            "a write token" if !names.is_empty() => Some("write"),
            "an admin token" => {
                names.clear();
                Some("admin")
            }
            _ => None,
        };
        let mut caller = user.to_string();
        if let Some(scope) = scope {
            let asked =
                json!({"name": "ci", "scope": scope, "groups": names, "expires_in_days": 1});
            let (status, made) = app.post("root", "/tokens", asked).await;
            assert_eq!(status, 201, "{made}");
            caller = made["secret"].as_str().unwrap().to_string();
        }
        let caller = caller.as_str();
        if exported {
            // A file made here, before other changes.
            file_services.splice(
                0..0,
                app.get("root", "/services")
                    .await
                    .1
                    .as_array()
                    .unwrap()
                    .iter()
                    .skip(1)
                    .cloned(),
            );
        }
        let file = json!({"groups": file_groups, "services": file_services});
        let before = app.get("root", "/config").await.1;
        let (status, said) = app.post(caller, "/config/compare", file.clone()).await;
        assert_eq!(status, 200, "{said}");
        assert_eq!(app.get("root", "/config").await.1, before);
        let context =
            |verdict: &Value| format!("{user}: {verdict}\nhere {before:#}\nfile {file:#}");

        for (verdict, group) in said["groups"].as_array().unwrap().iter().zip(&file_groups) {
            let state = verdict["state"].as_str().unwrap();
            *seen.entry(format!("group {state}")).or_insert(0) += 1;
            let wanted = json!({"name": group["name"], "code": verdict["code"]});
            let (status, answer) = app.post(caller, "/groups", wanted).await;
            match state {
                "new" => {
                    assert_eq!(status, 201, "{answer} {}", context(verdict));
                    assert_eq!(answer["code"], verdict["code"], "{}", context(verdict));
                }
                _ => assert!(status.is_client_error(), "{}", context(verdict)),
            }
        }
        let verdicts = said["services"].as_array().unwrap();
        for (verdict, service) in verdicts.iter().zip(&file_services) {
            let state = verdict["state"].as_str().unwrap();
            *seen.entry(format!("service {state}")).or_insert(0) += 1;
            let (created, answer) = app.post(caller, "/services", service.clone()).await;
            assert_eq!(
                created == 201,
                state == "new",
                "{answer} {}",
                context(verdict)
            );
            if state == "different" {
                let (status, answer) = app.put(caller, &path_of(verdict), service.clone()).await;
                assert_eq!(status, 200, "{answer} {}", context(verdict));
            }
            assert_eq!(verdict["reason"].is_string(), state == "refused");
        }

        let (_, again) = app.post(caller, "/config/compare", file.clone()).await;
        for (kind, now) in [
            ("groups", &again["groups"]),
            ("services", &again["services"]),
        ] {
            let was = said[kind].as_array().unwrap();
            for (was, now) in was.iter().zip(now.as_array().unwrap()) {
                let expected = if was["state"] == "refused" {
                    "refused"
                } else {
                    "same"
                };
                assert_eq!(now["state"], expected, "{now} {}", context(was));
            }
        }
    }
    // Every verdict was drawn, or this test says nothing of it.
    assert_eq!(seen.len(), 7, "{seen:?}");
}

#[tokio::test]
async fn a_difference_is_named() {
    let config = |service: Value| json!({"groups": [], "services": [service]});
    let base = vec![rule("kept", 200), rule("changed", 200), rule("gone", 200)];
    let here = serde_json::from_value(config(service("a", None, "", base.clone()))).unwrap();
    let app = start_on(here, None).await;
    let marked = {
        let mut service = service("a", None, "", base.clone());
        let mark = json!({"observation": {"name": "x", "group_name": null}, "fingerprint": "1"});
        service["automatic"] = mark.clone();
        service["rules"][0]["automatic"] = mark;
        service
    };
    let changed = vec![rule("new", 200), rule("changed", 404), rule("kept", 200)];
    let mut swapped = base.clone();
    swapped.swap(0, 1);
    for (file, state, settings, added, removed, changed, reordered) in [
        (
            marked,
            "same",
            false,
            json!([]),
            json!([]),
            json!([]),
            false,
        ),
        (
            service("a", None, "/p", base),
            "different",
            true,
            json!([]),
            json!([]),
            json!([]),
            false,
        ),
        (
            service("a", None, "", changed),
            "different",
            false,
            json!(["new"]),
            json!(["gone"]),
            json!(["changed"]),
            true,
        ),
        (
            service("a", None, "", swapped),
            "different",
            false,
            json!([]),
            json!([]),
            json!([]),
            true,
        ),
    ] {
        let (_, said) = app.post("root", "/config/compare", config(file)).await;
        let expected = json!({
            "name": "a", "group_name": null, "state": state, "reason": null, "settings": settings,
            "added": added, "removed": removed, "changed": changed, "reordered": reordered
        });
        assert_eq!(said["services"][0], expected);
    }
}

#[tokio::test]
async fn a_target_the_proxy_may_not_reach_is_refused_before_anything_changes() {
    let app = start_on(MockConfig::empty(), Some("10.0.0.0/8")).await;
    let mut outside = service("a", None, "", vec![]);
    outside["real_target_url"] = json!("http://192.0.2.1:9/");
    let file = json!({"groups": [], "services": [outside.clone()]});
    let (_, said) = app.post("root", "/config/compare", file).await;
    let (status, answer) = app.post("root", "/services", outside).await;
    assert_eq!(status, 400);
    assert_eq!(said["services"][0]["state"], "refused");
    assert_eq!(said["services"][0]["reason"], answer["error"]);
}
