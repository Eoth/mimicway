//! Settings read from environment variables.
//!
//! A setting is computed from a lookup, a function from a variable's name to its value: the server passes `env`, the
//! process environment, and tests pass `vars`, their own values. Tests never change the process environment: every
//! test thread shares it, so a value one test sets is seen by the tests running beside it. Changing it is `unsafe`
//! since edition 2024, and the crate forbids `unsafe` code in its tests as in the binary, so the compiler refuses a
//! test that tries.
use std::str::FromStr;

/// The lookup the server runs with: the process environment. A value that is not valid UTF-8 reads as unset.
pub fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// A number read through `lookup`, or `default` when the variable is unset or is not a number.
pub fn number<T: FromStr>(lookup: impl Fn(&str) -> Option<String>, name: &str, default: T) -> T {
    lookup(name)
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

/// The port Mimicway listens on: `PORT`, 7342 by default.
pub fn listen_port() -> u16 {
    number(env, "PORT", 7342)
}

/// Whether Mimicway listens on this machine only: `BIND_ADDRESS` unset or a loopback address (the server refuses to
/// start on a value that is not an address).
pub fn listens_on_this_machine_only() -> bool {
    listens_on_this_machine_only_in(env)
}

fn listens_on_this_machine_only_in(lookup: impl Fn(&str) -> Option<String>) -> bool {
    lookup("BIND_ADDRESS")
        .map(|raw| raw.trim().to_string())
        .filter(|raw| !raw.is_empty())
        .is_none_or(|raw| {
            raw.parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        })
}

/// Whether the environment names an HTTP proxy for an address of `scheme`, as the HTTP client of the relay reads the
/// variables when no `PROXY_ALLOWED_TARGETS` list is set: `HTTP_PROXY` for `http`, `HTTPS_PROXY` for `https`,
/// `ALL_PROXY` for both, in either case; `NO_PROXY=*` exempts every address. Another `NO_PROXY` exempts some hosts, which
/// this does not judge: such a host counts as going through the proxy.
pub fn http_proxy_named(scheme: &str) -> bool {
    http_proxy_named_in(env, scheme)
}

fn http_proxy_named_in(lookup: impl Fn(&str) -> Option<String>, scheme: &str) -> bool {
    let value = |name: &str| {
        [name.to_string(), name.to_ascii_lowercase()]
            .into_iter()
            .find_map(|n| lookup(&n).filter(|v| !v.trim().is_empty()))
    };
    let named = match scheme {
        "http" => value("HTTP_PROXY").is_some(),
        "https" => value("HTTPS_PROXY").is_some(),
        _ => false,
    } || value("ALL_PROXY").is_some();
    named && value("NO_PROXY").is_none_or(|v| v.trim() != "*")
}

/// A lookup that knows only `pairs`, for tests.
#[cfg(test)]
pub fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
    let values: std::collections::HashMap<String, String> = pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    move |name: &str| values.get(name).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_falls_back_to_its_default_when_unset_or_not_a_number() {
        assert_eq!(number(vars(&[]), "LIMIT", 7usize), 7);
        assert_eq!(number(vars(&[("LIMIT", "12")]), "LIMIT", 7usize), 12);
        assert_eq!(number(vars(&[("LIMIT", "twelve")]), "LIMIT", 7usize), 7);
        assert_eq!(number(vars(&[("LIMIT", "-1")]), "LIMIT", 7usize), 7);
    }

    #[test]
    fn a_test_lookup_knows_only_its_own_variables() {
        let lookup = vars(&[("PATH", "/only/here")]);
        assert_eq!(lookup("PATH").as_deref(), Some("/only/here"));
        assert_eq!(lookup("HOME"), None);
    }

    #[test]
    fn mimicway_listens_on_this_machine_only_unless_bind_address_names_another_address() {
        for (value, only) in [
            (None, true),
            (Some(""), true),
            (Some(" 127.0.0.1 "), true),
            (Some("::1"), true),
            (Some("0.0.0.0"), false),
            (Some("::"), false),
            (Some("192.168.1.5"), false),
        ] {
            let pairs: Vec<(&str, &str)> = value.map(|v| ("BIND_ADDRESS", v)).into_iter().collect();
            assert_eq!(
                listens_on_this_machine_only_in(vars(&pairs)),
                only,
                "{value:?}"
            );
        }
    }

    #[test]
    fn an_http_proxy_is_named_for_a_scheme_by_the_variables_the_http_client_reads() {
        let proxy = "http://proxy.corp:3128";
        assert!(!http_proxy_named_in(vars(&[]), "http"));
        assert!(!http_proxy_named_in(vars(&[("HTTP_PROXY", " ")]), "http"));
        for (name, http, https) in [
            ("HTTP_PROXY", true, false),
            ("http_proxy", true, false),
            ("HTTPS_PROXY", false, true),
            ("https_proxy", false, true),
            ("ALL_PROXY", true, true),
            ("all_proxy", true, true),
        ] {
            assert_eq!(
                http_proxy_named_in(vars(&[(name, proxy)]), "http"),
                http,
                "{name}"
            );
            assert_eq!(
                http_proxy_named_in(vars(&[(name, proxy)]), "https"),
                https,
                "{name}"
            );
        }
        assert!(!http_proxy_named_in(
            vars(&[("ALL_PROXY", proxy), ("NO_PROXY", "*")]),
            "http"
        ));
        assert!(!http_proxy_named_in(
            vars(&[("ALL_PROXY", proxy), ("no_proxy", " * ")]),
            "https"
        ));
        assert!(http_proxy_named_in(
            vars(&[("ALL_PROXY", proxy), ("NO_PROXY", "internal")]),
            "http"
        ));
    }
}
