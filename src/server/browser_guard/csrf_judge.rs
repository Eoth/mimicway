//! Judge of the browser guard's cross-site write rule: tower-http's CSRF layer (`CsrfLayer`), an implementation of the
//! same scheme (Go 1.25's cross-origin protection) written by others, decides on the same generated requests to the
//! management API, with the same listed origins. The guard must refuse every request the layer refuses, and refuse
//! nothing the layer lets through; each case where they disagree belongs to one of the differences listed in
//! `Difference`, with its reason, or the test fails.
//!
//! Not judged here: the names the API answers to (DNS rebinding, `with_host_check`, off in this judge), the scope of
//! the rule to the management API (the layer has none: every path generated here is a management route), the CORS
//! layer, and an authority carrying user information (`user@host`), which the guard strips and the layer compares as
//! it is; no client that sends it is a browser.
use super::*;
use futures_util::FutureExt;
use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::convert::Infallible;
use tower::{Layer, ServiceExt, service_fn};
use tower_http::csrf::{CsrfLayer, ProtectionError};

static METHODS: [Method; 8] = [
    Method::GET,
    Method::HEAD,
    Method::OPTIONS,
    Method::POST,
    Method::PUT,
    Method::DELETE,
    Method::PATCH,
    Method::TRACE,
];
static PATHS: [&str; 4] = [
    "/api",
    "/api/services",
    "/API/groups/ab12c/services/x",
    "/api/rule-test",
];
// Names written twice in other cases: a browser serialises an origin's host in lower case, a `Host` keeps what the
// client wrote.
static NAMES: [&str; 7] = [
    "localhost",
    "LocalHost",
    "127.0.0.1",
    "[::1]",
    "mimicway.test",
    "Mimicway.Test",
    "evil.example",
];
static PORTS: [&str; 5] = ["", ":80", ":443", ":7342", ":8080"];
static SCHEMES: [&str; 5] = ["http", "https", "HTTP", "ftp", "chrome-extension"];
// What may follow an origin's authority; only the first is an origin, the others a URL no browser sends as one.
static SUFFIXES: [&str; 4] = ["", "/", "/x", "?q"];
static SITES: [&[u8]; 10] = [
    b"same-origin",
    b"none",
    b"cross-site",
    b"same-site",
    b"",
    b"Cross-Site",
    b"SAME-ORIGIN",
    b"cross_site",
    b"\xff",
    b"same-origin, cross-site",
];
// Valid origins, which both sides accept in their list.
static LISTED: [&str; 3] = [
    "http://localhost:5173",
    "https://ui.example.com",
    "http://mimicway.test:7342",
];

#[derive(Debug, Clone)]
struct Case {
    method: Method,
    path: &'static str,
    /// The authority of an absolute-form request target, or HTTP/2's `:authority`.
    target: Option<String>,
    host: Option<String>,
    origin: Option<Vec<u8>>,
    sec_fetch_site: Option<&'static [u8]>,
    listed: Vec<&'static str>,
}

fn authority() -> impl Strategy<Value = String> {
    (
        prop::sample::select(&NAMES[..]),
        prop::sample::select(&PORTS[..]),
    )
        .prop_map(|(n, p)| format!("{n}{p}"))
}

/// An origin drawn near the request's own authority most of the time, so that both verdicts come up often.
fn origin(own: String) -> impl Strategy<Value = Option<Vec<u8>>> {
    let scheme = prop::sample::select(&SCHEMES[..]);
    let suffix = prop::sample::select(&SUFFIXES[..]);
    // The same address with its default port written, or no longer written.
    let toggled = own
        .strip_suffix(":80")
        .or_else(|| own.strip_suffix(":443"))
        .map_or_else(|| format!("{own}:80"), str::to_string);
    let own_lower = own.to_ascii_lowercase();
    prop_oneof![
        4 => (scheme.clone(), Just(own_lower), suffix.clone()).prop_map(|(s, a, x)| Some(format!("{s}://{a}{x}").into_bytes())),
        2 => (scheme.clone(), Just(own), Just("")).prop_map(|(s, a, x)| Some(format!("{s}://{a}{x}").into_bytes())),
        2 => (scheme.clone(), Just(toggled), Just("")).prop_map(|(s, a, x)| Some(format!("{s}://{a}{x}").into_bytes())),
        2 => (scheme, authority(), suffix).prop_map(|(s, a, x)| Some(format!("{s}://{a}{x}").into_bytes())),
        2 => prop::sample::select(&LISTED[..]).prop_map(|o| Some(o.as_bytes().to_vec())),
        1 => Just(Some(b"null".to_vec())),
        1 => Just(Some(Vec::new())),
        2 => Just(None),
    ]
}

fn case() -> impl Strategy<Value = Case> {
    (authority(), authority(), any::<u8>()).prop_flat_map(|(own, other, form)| {
        // The authority the request names: in its target (1 in 8), in its target with another one in `Host`, which
        // both sides must ignore (1 in 16), or in `Host`; 1 in 16 names none.
        let (target, host) = match form % 16 {
            0 | 1 => (Some(own.clone()), None),
            2 => (None, None),
            3 => (Some(own.clone()), Some(other)),
            _ => (None, Some(own.clone())),
        };
        (
            prop::sample::select(&METHODS[..]),
            prop::sample::select(&PATHS[..]),
            origin(own),
            prop::option::weighted(0.6, prop::sample::select(&SITES[..])),
            prop::sample::subsequence(&LISTED[..], 0..=LISTED.len()),
            Just(target),
            Just(host),
        )
            .prop_map(
                |(method, path, origin, sec_fetch_site, listed, target, host)| Case {
                    method,
                    path,
                    target,
                    host,
                    origin,
                    sec_fetch_site,
                    listed,
                },
            )
    })
}

impl Case {
    fn request(&self) -> Request<Body> {
        let uri = match &self.target {
            Some(authority) => format!("http://{authority}{}", self.path),
            None => self.path.to_string(),
        };
        let mut request = Request::builder().method(self.method.clone()).uri(uri);
        if let Some(host) = &self.host {
            request = request.header("host", host.as_str());
        }
        if let Some(origin) = &self.origin {
            request = request.header(
                "origin",
                HeaderValue::from_bytes(origin).expect("generated origin"),
            );
        }
        if let Some(site) = self.sec_fetch_site {
            request = request.header(
                "sec-fetch-site",
                HeaderValue::from_bytes(site).expect("generated value"),
            );
        }
        request.body(Body::empty()).expect("generated request")
    }

    fn guard_refuses(&self) -> bool {
        let request = self.request();
        let guard = BrowserGuard::new(&self.listed.join(","));
        guard
            .refusal(request.method(), request.uri(), request.headers())
            .is_some()
    }

    fn layer_refuses(&self) -> bool {
        let mut layer = CsrfLayer::new();
        for origin in &self.listed {
            layer = layer.add_trusted_origin(origin).expect("valid origin");
        }
        let service = layer.layer(service_fn(|_: Request<Body>| async {
            Ok::<_, Infallible>(Response::new(Body::empty()))
        }));
        let response = service
            .oneshot(self.request())
            .now_or_never()
            .expect("the layer answers at once")
            .expect("infallible");
        response.extensions().get::<ProtectionError>().is_some()
    }

    /// The authority the request was sent to, as both sides read it: the target's, else `Host`.
    fn effective_host(&self) -> Option<&str> {
        self.target.as_deref().or(self.host.as_deref())
    }

    /// The origin's scheme and what follows `://`, when it is text.
    fn origin_parts(&self) -> Option<(&str, &str)> {
        std::str::from_utf8(self.origin.as_deref()?)
            .ok()?
            .split_once("://")
    }
}

/// The ways the guard and the layer are allowed to disagree, each with its reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Difference {
    /// The guard accepts, the layer refuses: a `Sec-Fetch-Site` that is not one of the four lower-case values the
    /// Fetch standard defines (capitals, empty, a list, a byte outside ASCII). Browsers send only those four, and a
    /// page cannot set the header (it is a forbidden request header): such a request does not come from a browser,
    /// which is all the rule protects against. The guard refuses only the values that name another site, and judges
    /// by `Origin` a value it cannot read as text.
    UnknownSite,
    /// The guard accepts, the layer refuses: the origin's authority is the request's own, written in other case.
    /// Host names are case-insensitive; the layer compares bytes.
    OtherCase,
    /// The guard accepts, the layer refuses: the request names its authority with the default port of the origin's
    /// scheme (`Host: localhost:80` for `http://localhost`), the same address.
    DefaultPort,
    /// The guard refuses, the layer accepts: an empty `Origin`, which the layer takes for no `Origin` at all. Browsers
    /// never send it empty; the guard refuses what it cannot tell to be the request's own.
    EmptyOrigin,
    /// The guard refuses, the layer accepts: an `Origin` with a path or a query after its authority, which the layer
    /// parses as a URL whose authority is the request's own. No browser sends one; the guard refuses what is not an
    /// origin.
    NotAnOrigin,
}

const SITES_DEFINED: [&[u8]; 4] = [b"same-origin", b"none", b"cross-site", b"same-site"];

fn difference(case: &Case, guard_refuses: bool) -> Option<Difference> {
    let unknown_site = case
        .sec_fetch_site
        .is_some_and(|s| !SITES_DEFINED.contains(&s));
    let judged_by_origin = case.sec_fetch_site.is_none();
    let host = case.effective_host();
    if guard_refuses {
        if !judged_by_origin {
            return None;
        }
        if case.origin.as_deref() == Some(b"") {
            return Some(Difference::EmptyOrigin);
        }
        let (_, rest) = case.origin_parts()?;
        let authority = rest.split(['/', '?']).next().unwrap_or_default();
        return (authority != rest && Some(authority) == host).then_some(Difference::NotAnOrigin);
    }
    if unknown_site {
        return Some(Difference::UnknownSite);
    }
    if !judged_by_origin {
        return None;
    }
    let (scheme, authority) = case.origin_parts()?;
    let host = host?;
    // Both differences hold for an origin only: a scheme of the web, nothing after the authority.
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => ":80",
        "https" => ":443",
        _ => return None,
    };
    if authority != host && authority.eq_ignore_ascii_case(host) {
        return Some(Difference::OtherCase);
    }
    host.strip_suffix(default_port)
        .is_some_and(|bare| authority.eq_ignore_ascii_case(bare))
        .then_some(Difference::DefaultPort)
}

#[derive(Default, Debug)]
struct Tally {
    both_refuse: u32,
    both_accept_writes: u32,
    differences: BTreeMap<Difference, u32>,
}

#[test]
fn the_guard_refuses_the_cross_site_writes_tower_http_refuses_and_only_those() {
    for path in PATHS {
        assert!(
            is_management_api_route(path),
            "{path} is a management route"
        );
    }
    let tally = RefCell::new(Tally::default());
    let mut runner = TestRunner::new(crate::test_seed::config(4096, 0x6373_7266_6a75_6467));
    let result = runner.run(&case(), |case| {
        let guard = case.guard_refuses();
        let layer = case.layer_refuses();
        let mut tally = tally.borrow_mut();
        if guard == layer {
            if guard {
                tally.both_refuse += 1;
            } else if !is_safe_method(&case.method) {
                tally.both_accept_writes += 1;
            }
            return Ok(());
        }
        let Some(known) = difference(&case, guard) else {
            return Err(TestCaseError::fail(format!(
                "the guard {} and tower-http's CSRF layer {}, outside the listed differences",
                if guard { "refuses" } else { "accepts" },
                if layer { "refuses" } else { "accepts" },
            )));
        };
        *tally.differences.entry(known).or_default() += 1;
        Ok(())
    });
    if let Err(error) = result {
        panic!("{error}");
    }
    let tally = tally.into_inner();
    // The cases fall on both sides of the rule, and each listed difference is seen: one never met would be a reason
    // nobody checks (the counts hold for the written seed).
    assert!(tally.both_refuse >= 300, "{tally:?}");
    assert!(tally.both_accept_writes >= 300, "{tally:?}");
    for known in [
        Difference::UnknownSite,
        Difference::OtherCase,
        Difference::DefaultPort,
        Difference::EmptyOrigin,
        Difference::NotAnOrigin,
    ] {
        assert!(
            tally.differences.get(&known).is_some_and(|n| *n >= 3),
            "{known:?} seen too rarely: {tally:?}"
        );
    }
}
