use super::*;

#[test]
fn only_wildcard_listeners_need_a_substitute_host() {
    for (listener, host) in [
        ("0.0.0.0", "localhost"),
        ("::", "localhost"),
        ("127.0.0.1", "127.0.0.1"),
        ("::1", "[::1]"),
    ] {
        let addr = std::net::SocketAddr::new(listener.parse().unwrap(), 8123);
        assert_eq!(interface_url(addr), format!("http://{host}:8123/"));
    }
}

#[test]
fn log_filter_defaults_to_informational_messages() {
    assert_eq!(log_filter(None), ("mimicway=info".to_string(), false));
    assert_eq!(log_filter(Some("  ")), ("mimicway=info".to_string(), false));
}

#[test]
fn log_filter_keeps_any_other_value() {
    assert_eq!(
        log_filter(Some("mimicway=debug,tower_http=info")),
        ("mimicway=debug,tower_http=info".to_string(), false)
    );
}

#[test]
fn log_filter_reads_the_former_name_as_the_new_one() {
    assert_eq!(
        log_filter(Some("light_mock=debug")),
        ("mimicway=debug".to_string(), true)
    );
    assert_eq!(
        log_filter(Some("warn,light_mock::script=trace")),
        ("warn,mimicway::script=trace".to_string(), true)
    );
}

#[test]
fn any_other_argument_than_a_command_is_refused() {
    let asked = |args: &[&str]| command(args.iter().map(std::ffi::OsString::from));
    assert_eq!(asked(&[]), Ok(Command::Serve));
    assert_eq!(asked(&["report"]), Ok(Command::Report));
    assert_eq!(asked(&["schema"]), Ok(Command::Schema));
    assert_eq!(asked(&["validate", "a"]), Ok(Command::Validate("a".into())));
    for refused in [
        &["reprot"][..],
        &["--help"],
        &["report", "x"],
        &[""],
        &["schema", "x"],
        &["validate"],
        &["validate", ""],
        &["validate", "a", "b"],
    ] {
        assert!(asked(refused).is_err(), "{refused:?}");
    }
}
