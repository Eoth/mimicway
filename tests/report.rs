//! `mimicway report`, run as the binary: what it says is compared with what the documentation says, and it leaves
//! nothing behind.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

const SECURITY_MODEL: &str = include_str!("../docs/en/security.md");
const README: &str = include_str!("../README.md");

fn empty_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mimicway-report-{}", fastrand::u64(..)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The report of an instance whose only settings are `settings`, and the exit code.
fn report(settings: &[(&str, &str)]) -> (String, Option<i32>) {
    let output = Command::new(env!("CARGO_BIN_EXE_mimicway"))
        .arg("report")
        .env_clear()
        .envs(settings.iter().copied())
        .output()
        .expect("run the binary");
    let text = [output.stdout, output.stderr].concat();
    (String::from_utf8(text).unwrap(), output.status.code())
}

/// The `- name: value` lines under the line that starts with `title`.
fn listed(report: &str, title: &str) -> Vec<(String, String)> {
    report
        .lines()
        .skip_while(|line| !line.starts_with(title))
        .skip(1)
        .map_while(|line| line.strip_prefix("- "))
        .map(|line| line.split_once(": ").expect("name: value"))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// The first two cells of each row of the first table under `heading`.
fn table(page: &str, heading: &str) -> Vec<(String, String)> {
    page.lines()
        .skip_while(|line| *line != heading)
        .skip_while(|line| !line.starts_with('|'))
        .take_while(|line| line.starts_with('|'))
        .skip(2)
        .map(|line| {
            let mut cells = line.trim_matches('|').split(" | ").map(str::trim);
            let mut next = || cells.next().unwrap().trim_matches('`').to_string();
            (next(), next())
        })
        .collect()
}

#[test]
fn the_flows_are_those_of_the_security_model_and_no_other() {
    let documented: Vec<String> = table(SECURITY_MODEL, "## Every outbound network flow")
        .into_iter()
        .map(|(flow, _)| flow)
        .collect();
    assert_eq!(documented.len(), 7, "{documented:?}");
    let data = empty_dir();
    let (text, code) = report(&[("DATA_PATH", data.to_str().unwrap())]);
    assert_eq!(code, Some(0), "{text}");
    let mut flows: Vec<String> = listed(&text, "Outbound flows")
        .into_iter()
        .map(|(flow, _)| flow)
        .collect();
    assert_eq!(flows.len(), 7, "{text}");
    flows.sort();
    let mut documented = documented;
    documented.sort();
    assert_eq!(flows, documented);
    assert_eq!(
        std::fs::read_dir(&data).unwrap().count(),
        0,
        "nothing written"
    );
}

#[test]
fn without_settings_the_limits_are_the_defaults_of_the_readme() {
    let absent = |name: &str| {
        name == "PORT"
            || (name.starts_with("MESSAGE_LOG_") && !cfg!(feature = "messaging-kafka"))
            || (name.starts_with("TCP_MOCK_") && !cfg!(feature = "tcp-mock"))
    };
    let documented: BTreeMap<String, String> = table(README, "## Configuration")
        .into_iter()
        .filter(|(name, default)| default.parse::<u64>().is_ok() && !absent(name))
        .collect();
    assert!(documented.len() > 15, "{documented:?}");
    let (text, _) = report(&[]);
    let listed: BTreeMap<String, String> = listed(&text, "Limits in force").into_iter().collect();
    assert_eq!(listed, documented);
    assert!(text.contains("\nListens on: 127.0.0.1:7342\n"), "{text}");
}

#[test]
fn the_settings_and_the_stored_targets_show_without_their_credentials() {
    let data = empty_dir();
    std::fs::write(
        data.join("mock-config.yaml"),
        "services:\n- name: orders\n  listen_path: ''\n  real_target_url: https://user:secret@orders.test:8443/base?key=secret\n  is_mocked: false\n  rewrite_directory_urls: false\n  group_name: null\n  wsdl_mode: auto\n  rules:\n  - name: r\n    method: POST\n    action: mock\n    script: null\n    sub_path: null\n    conditions: {all_of: [], any_of: []}\n    response:\n      body: []\n      callbacks:\n      - url: https://user:secret@hooks.test/{{body.id}}?key=secret\n      - url: '{{body.url}}'\ngroups: []\n",
    )
    .unwrap();
    let (text, code) = report(&[
        ("DATA_PATH", data.to_str().unwrap()),
        ("PORT", "8080"),
        ("BIND_ADDRESS", "0.0.0.0"),
        ("PROXY_ALLOWED_TARGETS", "*.test, 10.0.0.0/8"),
        ("AUTH_ENABLED", "true"),
        ("KEYCLOAK_URL", "https://admin:secret@login.test/auth"),
        ("KEYCLOAK_REALM", "r"),
        ("KEYCLOAK_CLIENT_ID", "c"),
        ("HTTPS_PROXY", "http://user:secret@proxy.test:3128"),
        ("API_WRITES_PER_MINUTE", "0"),
        ("MAX_OPEN_STREAMS", "7"),
    ]);
    assert_eq!(code, Some(0), "{text}");
    assert!(!text.contains("secret"), "{text}");
    for expected in [
        "Listens on: 0.0.0.0:8080\n",
        &format!("Writes under: {}\n", data.display()),
        "Authentication: on\n",
        "within PROXY_ALLOWED_TARGETS (*.test, 10.0.0.0/8); now: https://orders.test:8443\n",
        "or that the requests give them, within PROXY_ALLOWED_TARGETS (*.test, 10.0.0.0/8); now: https://hooks.test\n",
        "- Target lookup: the system's DNS resolver, when a target is saved and for the addresses that a service observed in automatic mode names\n",
        "- Identity provider: https://login.test, through the HTTP proxy the environment names\n",
        "- API_WRITES_PER_MINUTE: unlimited\n",
        "- MAX_OPEN_STREAMS: 7\n",
    ] {
        assert!(
            text.contains(expected),
            "{expected:?} is missing from:\n{text}"
        );
    }
}

#[test]
fn settings_the_server_would_refuse_are_refused_with_the_same_words() {
    let (text, code) = report(&[("AUTH_ENABLED", "true")]);
    assert_eq!(code, Some(2));
    assert!(
        text.starts_with("Mimicway cannot start: AUTH_ENABLED=true requires"),
        "{text}"
    );
}

#[test]
fn a_configuration_the_server_refuses_is_refused_without_quoting_it() {
    let data = empty_dir();
    std::fs::write(
        data.join("mock-config.yaml"),
        "groups: []\nservices: \"tok-secret-123\"\n",
    )
    .unwrap();
    let (text, code) = report(&[("DATA_PATH", data.to_str().unwrap())]);
    assert_eq!(code, Some(2), "{text}");
    assert!(
        text.contains("mock-config.yaml is not a configuration (line 2"),
        "{text}"
    );
    assert!(!text.contains("secret"), "{text}");
}

#[test]
fn a_target_the_relay_refuses_is_said_to_lead_nowhere() {
    let data = empty_dir();
    std::fs::write(
        data.join("mock-config.yaml"),
        "services:\n- name: orders\n  listen_path: ''\n  real_target_url: localhost:8080\n  is_mocked: false\n  rewrite_directory_urls: false\n  group_name: null\n  wsdl_mode: auto\n  rules: []\ngroups: []\n",
    )
    .unwrap();
    let (text, _) = report(&[("DATA_PATH", data.to_str().unwrap())]);
    assert!(
        text.contains("; now: nowhere for orders, its target being refused\n"),
        "{text}"
    );
}
