//! The judges: the import of `PUT /api/config`, for what the files hold together, and a JSON Schema validator written by
//! others, for the keys. Not seen: a change of the files on a network file system.
use super::*;
use crate::server::test_support::temp_data_dir;
use serde_json::{Value, json};

fn write(directory: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = directory.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn dir(files: &[(&str, &str)]) -> PathBuf {
    let directory = temp_data_dir("mock-files");
    std::fs::create_dir_all(&directory).unwrap();
    write(&directory, files);
    directory
}

fn problems(files: &[(&str, &str)]) -> Vec<(String, String)> {
    let problems = read(&dir(files)).unwrap_err();
    let each = problems.into_iter().map(|one| (one.file, one.message));
    each.collect()
}

/// The configurations this repository ships.
fn shipped() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut shipped = Vec::new();
    for from in ["examples", "helpers/java/src/test/resources"] {
        for entry in std::fs::read_dir(root.join(from)).unwrap().flatten() {
            let name = entry.file_name().into_string().unwrap();
            if name.ends_with(".json") || name.ends_with(".yaml") {
                shipped.push((name, std::fs::read_to_string(entry.path()).unwrap()));
            }
        }
    }
    assert!(shipped.len() > 3, "{}", shipped.len());
    shipped
}

const SHOP: &str =
    "name: shop\nis_mocked: true\nrules:\n  - name: ok\n    method: GET\n    response: {}\n";

#[test]
fn every_shipped_configuration_is_read_as_its_import_whole_or_in_parts() {
    for (name, text) in shipped() {
        let read = read(&dir(&[(&name, &text)]));
        let config = read
            .unwrap_or_else(|why| panic!("{name}: {}", listed(&why)))
            .config;
        let given: MockConfig = yaml_serde::from_str(&text).unwrap();
        assert_eq!(
            Some(&config),
            crate::server::api::accepted_import(given).as_ref(),
            "{name}"
        );

        let parts = temp_data_dir("mock-files");
        for (at, group) in config.groups.iter().enumerate() {
            let text = yaml_serde::to_string(group).unwrap();
            write(&parts, &[(&format!("groups/{at:04}.yml"), &text)]);
        }
        for (at, service) in config.services.iter().enumerate() {
            let text = serde_json::to_string(service).unwrap();
            write(&parts, &[(&format!("services/a/{at:04}.json"), &text)]);
        }
        let mut whole: Value = yaml_serde::from_str(&text).unwrap();
        whole["services"] = json!([]);
        whole["groups"] = json!([]);
        // The files that the rules answer with, if any.
        write(&parts, &[("whole.json", &whole.to_string())]);
        let parts = super::read(&parts).unwrap_or_else(|why| panic!("{name}: {}", listed(&why)));
        assert_eq!(parts.config, config, "{name}");
    }
}

/// Every object of a document, by its JSON pointer.
fn objects(value: &Value, at: String, found: &mut Vec<String>) {
    match value {
        Value::Object(members) => {
            for (key, value) in members {
                let key = key.replace('~', "~0").replace('/', "~1");
                objects(value, format!("{at}/{key}"), found);
            }
            found.push(at);
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                objects(item, format!("{at}/{index}"), found);
            }
        }
        _ => {}
    }
}

#[test]
fn a_key_is_unknown_wherever_a_validator_of_the_schema_says_so() {
    let mut schema: Value = serde_json::from_str(SCHEMA).unwrap();
    schema.as_object_mut().unwrap().remove("anyOf");
    schema["$ref"] = json!("#/$defs/Configuration");
    let validator = jsonschema::validator_for(&schema).unwrap();
    let (mut refused, mut taken) = (0, 0);
    for (name, text) in shipped() {
        let given: Value = yaml_serde::from_str(&text).unwrap();
        assert_eq!(keys::unknown("Configuration", &given), Vec::<String>::new());
        if let Err(why) = validator.validate(&given) {
            panic!("{name}: {why} at {}", why.instance_path());
        }
        let mut places = Vec::new();
        objects(&given, String::new(), &mut places);
        // The largest files repeat the same shapes: some hundreds of places say it all.
        let step = places.len().div_ceil(300);
        for place in places.iter().step_by(step) {
            let mut misspelt = given.clone();
            let object = misspelt
                .pointer_mut(place)
                .unwrap()
                .as_object_mut()
                .unwrap();
            object.insert("mispelt".into(), json!("x"));
            let unknown = keys::unknown("Configuration", &misspelt);
            let valid = validator.is_valid(&misspelt);
            assert_eq!(unknown.is_empty(), valid, "{name}, {place}: {unknown:?}");
            *if valid { &mut taken } else { &mut refused } += 1;
        }
    }
    // A map whose keys are the author's takes any: the items of a collection, the files.
    assert!(
        refused > 200 && taken > 0,
        "{refused} refused, {taken} taken"
    );
}

#[test]
fn a_service_by_hand_says_only_what_it_wants() {
    let mocks = read(&dir(&[
        ("shop.yaml", SHOP),
        ("notes.md", "not read"),
        (".git/config.yaml", "not: read"),
        ("teams/pay.yml", "name: payments\ncode: pay01\n"),
        (
            "teams/cards.yml",
            "name: cards\ngroup_name: payments\nis_mocked: true\n",
        ),
    ]))
    .unwrap();
    assert_eq!(mocks.read, 3);
    let names: Vec<_> = mocks.config.services.iter().map(|one| &one.name).collect();
    assert_eq!(names, ["shop", "cards"]);
    assert_eq!(mocks.config.services[0].rules[0].response.status, 200);
    assert_eq!(mocks.config.groups[0].code, "pay01");
}

#[test]
fn each_problem_names_its_file_and_says_what_an_import_would() {
    let twice = "A service named \"shop\" already exists in this group.";
    assert_eq!(
        problems(&[
            ("a.yaml", SHOP),
            (
                "b/c.json",
                &json!({"name": "shop", "is_mocked": true}).to_string()
            )
        ]),
        [("b/c.json".to_string(), twice.to_string())]
    );
    let of = |text: &str| {
        let found = problems(&[("ok.yaml", SHOP), ("x.yaml", text)]);
        assert!(found.iter().all(|(file, _)| file == "x.yaml"), "{found:?}");
        let messages: Vec<String> = found.into_iter().map(|(_, message)| message).collect();
        messages.join(" | ")
    };
    assert!(of("name: a b\nis_mocked: true").contains("letters, digits"));
    assert!(
        of("name: a\nis_mocked: true\ngroup_name: ghost")
            .contains("\"ghost\", which is not defined")
    );
    assert!(of("name: a\n").contains("is_mocked"), "{}", of("name: a\n"));
    assert!(of("name: [").contains("line 2"), "{}", of("name: ["));
    assert!(of("- a").contains("a service, a group, or a configuration"));
    assert!(of("").contains("a service, a group, or a configuration"));
    assert_eq!(
        of(
            "name: a\nis_mocked: true\nrules:\n  - name: r\n    methd: GET\n    response: {chaos: {delay: 3}}"
        ),
        "Unknown key: rules[0].methd. | Unknown key: rules[0].response.chaos.delay."
    );
    // Every wrong entry at once, not the first one.
    let several = "services:\n- {name: a b, is_mocked: true}\n- {name: api, is_mocked: true}\ngroups:\n- {name: g, code: long-code}";
    assert_eq!(of(several).split(" | ").count(), 3, "{}", of(several));
}

#[test]
fn a_directory_without_mocks_is_refused() {
    let empty = dir(&[("readme.txt", "")]);
    assert!(listed(&read(&empty).unwrap_err()).contains("no .yaml"));
    assert!(read(&empty.join("absent")).is_err());
}

fn answering_with(name: &str, sha256: &str) -> String {
    json!({
        "name": name, "is_mocked": true,
        "rules": [{"name": "r", "method": "GET", "response": {"file": {"sha256": sha256, "name": "a.pdf"}}}]
    })
    .to_string()
}

#[tokio::test]
async fn the_files_of_the_rules_come_from_their_directory_or_from_an_export() {
    let digest = |bytes: &[u8]| Digest::of(bytes).to_string();
    let exported = json!({
        "services": [], "files": {digest(b"two"): base64::engine::general_purpose::STANDARD.encode("two")}
    });
    let directory = dir(&[
        ("files/invoice.pdf", "one"),
        ("files/unused.json", "{}"),
        ("one.json", &answering_with("one", &digest(b"one"))),
        ("two.json", &answering_with("two", &digest(b"two"))),
        ("export.json", &exported.to_string()),
    ]);
    let store = open(&temp_data_dir("mock-files-data"), directory.clone())
        .await
        .unwrap();
    for (bytes, kept) in [(b"one".as_slice(), true), (b"two", true), (b"{}", false)] {
        let found = store.stored_file(Digest::of(bytes)).await;
        assert_eq!(found.is_some(), kept, "{bytes:?}");
    }
    write(
        &directory,
        &[("three.json", &answering_with("three", &digest(b"three")))],
    );
    let missing = reload(&store).await.unwrap();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].file, "three.json");
    assert!(missing[0].message.contains("a.pdf"), "{missing:?}");
    let wrong = json!({"services": [], "files": {digest(b"three"): "AAAA"}}).to_string();
    write(&directory, &[("wrong.json", &wrong)]);
    assert!(listed(&reload(&store).await.unwrap()).contains("are not its bytes"));
}

#[tokio::test]
async fn wrong_files_change_nothing_and_right_ones_everything() {
    let directory = dir(&[("shop.yaml", SHOP)]);
    let store = open(&temp_data_dir("mock-files-data"), directory.clone())
        .await
        .unwrap();
    let names = async || {
        let config = store.snapshot().await;
        let names = config.services.iter().map(|one| one.name.clone());
        names.collect::<Vec<_>>()
    };
    write(
        &directory,
        &[
            ("new.yaml", "name: new\nis_mocked: true"),
            ("bad.yaml", "name: a b\nis_mocked: true"),
        ],
    );
    let problems = reload(&store).await.unwrap();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems_of(store.source().unwrap()), problems);
    assert_eq!(names().await, ["shop"]);
    std::fs::remove_file(directory.join("bad.yaml")).unwrap();
    assert_eq!(reload(&store).await, Some(Vec::new()));
    assert_eq!(problems_of(store.source().unwrap()), []);
    assert_eq!(names().await, ["new", "shop"]);

    // Every way to change it, but the files.
    let changed = MockConfig::empty();
    assert!(store.replace(changed.clone()).await.is_err());
    assert!(store.replace_capped(changed).await.is_err());
    assert!(store.reset().await.is_err());
    assert!(
        store
            .update(|config| config.services.clear())
            .await
            .is_err()
    );
    let none = |config: &mut MockConfig| {
        config.services.clear();
        Ok::<(), ()>(())
    };
    assert!(store.try_update(none).await.is_err());
    assert!(store.try_replacing(none).await.is_err());
    assert!(
        store
            .keep_file(axum::body::Bytes::from_static(b"x"))
            .await
            .is_err()
    );
    assert_eq!(names().await, ["new", "shop"]);
}
