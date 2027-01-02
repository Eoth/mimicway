//! The judges: the import of `PUT /api/config`, for what the files hold together, and a JSON Schema validator written by
//! others, for the keys. Not seen: a change of the files on a network file system.
use super::*;
use crate::i18n::in_language;
use crate::server::test_support::temp_data_dir;
use serde_json::{Value, json};

fn read_in(directory: &Path, room: usize) -> Result<Mocks, Vec<FileProblem>> {
    super::read(&Place {
        directory: directory.to_path_buf(),
        room,
        data: directory.join("data"),
    })
}

fn read(directory: &Path) -> Result<Mocks, Vec<FileProblem>> {
    read_in(directory, 20 << 20)
}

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
        let parts = self::read(&parts).unwrap_or_else(|why| panic!("{name}: {}", listed(&why)));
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
async fn what_the_files_change_is_told_with_who_had_them_read() {
    use crate::store::audit::{Who, acting};
    let directory = dir(&[("shop.yaml", SHOP)]);
    let store = open(&temp_data_dir("mock-files-data"), directory.clone())
        .await
        .unwrap();
    write(&directory, &[("new.yaml", "name: new\nis_mocked: true")]);
    let marie = Who::User("marie".into());
    acting(marie, "POST /api/config/reload".into(), reload(&store)).await;
    std::fs::remove_file(directory.join("new.yaml")).unwrap();
    acting(Who::Server, "the files of MOCKS_DIR".into(), reload(&store)).await;
    let page = store.audit_page(None, 10).await.unwrap();
    let told: Vec<Value> = page
        .entries
        .iter()
        .map(|one| {
            let one: Value = serde_json::from_str(one.get()).unwrap();
            json!([one["who"], one["via"], one["changes"][0]["did"]])
        })
        .collect();
    let marie = json!({"kind": "user", "name": "marie"});
    assert_eq!(
        told,
        [
            json!([{"kind": "server"}, "the files of MOCKS_DIR", "removed"]),
            json!([marie, "POST /api/config/reload", "created"]),
        ]
    );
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

#[test]
fn a_file_may_leave_out_what_the_api_asks_for() {
    let whole = json!({
        "name": "a", "listen_path": "", "real_target_url": "", "is_mocked": true, "wsdl_mode": "auto",
        "rules": [{
            "name": "r", "method": "GET", "action": "mock", "conditions": {"all_of": [], "any_of": []},
            "response": {"body": []},
            "scenarios": [{"name": "s", "response": {"body": []}}],
        }],
    });
    let written = |service: &Value| self::read(&dir(&[("a.json", &service.to_string())]));
    let full = written(&whole).unwrap().config;
    let places = [
        ("Service", ""),
        ("Rule", "/rules/0"),
        ("MockResponse", "/rules/0/response"),
        ("MockResponse", "/rules/0/scenarios/0/response"),
    ];
    for (kind, place) in places {
        assert!(!given::left_out(kind).is_empty());
        for (key, value) in given::left_out(kind) {
            let mut short = whole.clone();
            let object = short.pointer_mut(place).unwrap().as_object_mut().unwrap();
            let usual = object.remove(key).unwrap() == value;
            let read = written(&short).unwrap().config;
            assert_eq!(read == full, usual, "{place} {key}");
            let said = serde_json::from_value::<Service>(short).unwrap_err();
            assert!(said.to_string().contains(key), "{said}");
        }
    }
}

fn shipped_config() -> MockConfig {
    let given = include_str!("../../store/saved/given.json");
    serde_json::from_str(given).unwrap()
}

#[test]
fn a_file_is_read_as_it_is_written_by_hand() {
    let service = "name: a\nis_mocked: true\n";
    let schema = include_str!("schema.json");
    let named = r#"{"$schema": "./mimicway.schema.json", "name": "b", "is_mocked": true}"#;
    let mocks = read(&dir(&[
        ("bom.yaml", &format!("\u{feff}{service}")),
        ("mimicway.schema.json", schema),
        ("named.json", named),
    ]));
    assert_eq!(mocks.unwrap().read, 2);
    // The file that a server saved, as it is.
    let saved = crate::store::saved::text(&shipped_config()).unwrap();
    assert!(saved.contains(": *body-"));
    let read_back = read(&dir(&[("mock-config.yaml", &saved)])).unwrap();
    assert_eq!(read_back.config, shipped_config());
    let later = saved.replace("version: 2", "version: 3");
    let found = problems(&[("mock-config.yaml", &later)]);
    assert!(found[0].1.contains("version 3"), "{found:?}");

    let said = |name: &str, text: &str| {
        let found = problems(&[(name, text)]);
        assert_eq!(found.len(), 1, "{found:?}");
        found[0].1.clone()
    };
    for (name, text) in [
        ("a.yaml", "name: a\nis_mocked: true\nname: b\n"),
        ("a.json", r#"{"name": "a", "is_mocked": true, "name": "b"}"#),
    ] {
        let said = said(name, text);
        assert!(said.contains("the key \"name\" is given twice"), "{said}");
    }
    assert!(said("a.yaml", "name: g\n").contains("says neither"));
    let item = "collections: [{path: '/a/{id}', items: [{id: '1', n: .nan}]}]";
    let item = said("a.yaml", &format!("{service}{item}"));
    assert!(item.contains("NaN is not a number of JSON"), "{item}");
    let group = said("a.yaml", "name: g\nadmins: [ann]\n");
    assert_eq!(group, "The field \"code\" is missing.");
    let rule = said(
        "a.yaml",
        &format!("{service}rules: [{{name: r, response: {{}}}}]"),
    );
    assert_eq!(rule, "The field \"rules[0].method\" is missing.");
    let status = "rules: [{name: r, method: GET, response: {status: ok}}]";
    let status = said("a.yaml", &format!("{service}{status}"));
    assert!(
        status.starts_with("rules[0].response.status: invalid type"),
        "{status}"
    );
}

#[cfg(unix)]
#[test]
fn what_is_not_a_file_is_said_and_not_waited_for() {
    use std::os::unix::ffi::OsStrExt;
    let directory = dir(&[("shop.yaml", SHOP)]);
    let pipe = directory.join("pipe.yaml");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    std::os::unix::fs::symlink("/dev/zero", directory.join("zero.json")).unwrap();
    let odd = std::ffi::OsStr::from_bytes(b"\xff.yaml");
    std::fs::write(directory.join(odd), SHOP).unwrap();
    let found = listed(&read(&directory).unwrap_err());
    let mut lines: Vec<&str> = found.lines().collect();
    lines.sort();
    let expected = [
        "pipe.yaml: This is not a file.",
        "zero.json: This is not a file.",
        "\u{fffd}.yaml: The name of this file is not UTF-8.",
    ];
    assert_eq!(lines, expected);
}

#[tokio::test]
async fn the_files_of_the_rules_have_the_room_of_the_setting() {
    let (one, two) = ("1".repeat(60_000), "2".repeat(60_000));
    let digest = |text: &str| Digest::of(text.as_bytes()).to_string();
    let directory = dir(&[
        ("files/one", &one),
        ("files/two", &two),
        ("a.json", &answering_with("a", &digest(&one))),
        ("b.json", &answering_with("b", &digest(&two))),
    ]);
    assert!(read_in(&directory, 120_000).is_ok());
    let said = listed(&read_in(&directory, 119_999).unwrap_err());
    assert!(said.contains("MAX_FILES_BYTES"), "{said}");

    // A file replaced by another one, again and again: the room is the one of the files there are, as `validate` says.
    let data = temp_data_dir("mock-files-data");
    let mut quotas = Quotas::from_env();
    quotas.files_bytes = 120_000;
    let own = answering_with("own", &Digest::of(b"own").to_string());
    std::fs::create_dir_all(data.join("files")).unwrap();
    std::fs::write(
        data.join("files").join(Digest::of(b"own").to_string()),
        "own",
    )
    .unwrap();
    std::fs::write(data.join("mock-config.yaml"), own).unwrap();
    let store = MockStore::of_files(&data, directory.clone(), MockConfig::empty()).unwrap();
    let store = store.with_quotas(quotas);
    let kept = async |bytes: &[u8]| store.stored_file(Digest::of(bytes)).await.is_some();
    for turn in 0..5 {
        let new = turn.to_string().repeat(60_000);
        write(
            &directory,
            &[
                ("files/one", &new),
                ("a.json", &answering_with("a", &digest(&new))),
            ],
        );
        assert_eq!(reload(&store).await, Some(Vec::new()), "{turn}");
        assert!(kept(new.as_bytes()).await && kept(two.as_bytes()).await);
    }
    // The one before the last may still be on its way to a client; the configuration without `MOCKS_DIR` has its own.
    let stays = [("3", true), ("1", false), ("0", false)];
    for (turn, stays) in stays {
        assert_eq!(kept(turn.repeat(60_000).as_bytes()).await, stays, "{turn}");
    }
    assert!(kept(b"own").await);
}

/// `MOCKS_DIR` and `DATA_PATH` name one directory, or lead to one: nothing there is the server's to remove.
#[tokio::test]
async fn the_files_beside_the_mocks_are_never_removed() {
    let digest = |text: &str| Digest::of(text.as_bytes()).to_string();
    let directory = dir(&[
        ("files/used", "used"),
        ("a.json", &answering_with("a", &digest("used"))),
    ]);
    let others = [digest("an answer kept for later"), digest("another")];
    for name in &others {
        std::fs::write(directory.join("files").join(name), "theirs").unwrap();
    }
    let linked = temp_data_dir("mock-files-linked");
    std::fs::create_dir_all(&linked).unwrap();
    let data = linked.join("data");
    std::os::unix::fs::symlink(&directory, &data).unwrap();
    for data in [&directory, &data] {
        let store = open(data, directory.clone()).await.unwrap();
        assert!(store.stored_file(Digest::of(b"used")).await.is_some());
        for name in &others {
            assert!(directory.join("files").join(name).exists(), "{name}");
        }
    }
}

/// `MOCKS_DIR=.` where the server was started: its data are beside the mocks.
#[test]
fn the_data_of_the_server_are_no_mocks() {
    let directory = dir(&[
        ("shop.yaml", SHOP),
        ("data/mock-config.yaml", "services: 3"),
    ]);
    assert_eq!(read(&directory).unwrap().read, 1);
}

#[tokio::test]
async fn problems_are_told_in_the_language_of_whoever_asks() {
    let directory = dir(&[("shop.yaml", SHOP)]);
    let store = open(&temp_data_dir("mock-files-data"), directory.clone())
        .await
        .unwrap();
    write(
        &directory,
        &[("shop.yaml", "name: a\nis_mocked: true\nmock: 1\n")],
    );
    // Seen by the follower, which has no language.
    let english = reload(&store).await.unwrap();
    assert_eq!(english[0].message, "Unknown key: mock.");
    let source = store.source().unwrap();
    let french = in_language(Language::French, async { problems_of(source) }).await;
    assert_ne!(french, english);
    assert!(french[0].message.ends_with("mock."), "{french:?}");
    assert_eq!(
        in_language(Language::French, reload(&store)).await,
        Some(french)
    );
}
