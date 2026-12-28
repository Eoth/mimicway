// Property-based tests: the scanned bodies come from a real backend, possibly hostile. A body is generated as a sequence
// of parts whose fate is known in advance (an address a service covers, one it does not, Mimicway's own, a namespace
// declaration, plain text), so the expected answer is built next to it, independently of the scanner: rendered for a
// request that reached Mimicway, the rewritten rule must answer the observed body with exactly the covered addresses
// replaced, and nothing else changed.
use super::*;
use crate::engine::{TemplateContext, TemplateRenderer};
use proptest::prelude::*;
use std::collections::HashMap;

const MIMICWAY: &str = "mimic.test:7342";

#[derive(Debug, Clone)]
enum Part {
    Text(String),
    /// Covered by `orders` (group code `team`), whose target is the origin.
    Orders(String),
    /// Covered by `stock`, whose target is `/v1` on its origin.
    StockV1(String),
    /// On `stock`'s origin, outside its target.
    StockV2(String),
    Elsewhere(String),
    Own(String),
    Namespace(String),
}

impl Part {
    /// The part as the backend sent it, and as the rewritten rule must answer it.
    fn sent_and_expected(&self) -> (String, String) {
        let same = |s: String| (s.clone(), s);
        match self {
            Part::Text(t) => same(t.clone()),
            Part::Orders(p) => (
                format!("http://orders.internal:8080{p}"),
                format!("http://{MIMICWAY}/team/orders{p}"),
            ),
            // `stock`'s own address reaches `/v1/`: `/v1` alone, or with a query only, is not its to answer.
            Part::StockV1(p) if p.is_empty() || p.starts_with('?') => {
                same(format!("https://stock.internal/v1{p}"))
            }
            Part::StockV1(p) => (
                format!("https://stock.internal/v1{p}"),
                format!("http://{MIMICWAY}/stock{p}"),
            ),
            Part::StockV2(p) => same(format!("https://stock.internal/v2{p}")),
            Part::Elsewhere(p) => same(format!("http://elsewhere.test{p}")),
            Part::Own(p) => same(format!("http://{MIMICWAY}{p}")),
            Part::Namespace(p) => same(format!(r#"xmlns:o="http://orders.internal:8080{p}""#)),
        }
    }
}

fn arb_path() -> impl Strategy<Value = String> {
    ("(/[a-z0-9]{1,6}){0,3}", prop::option::of("[0-9]{1,3}")).prop_map(
        |(path, query)| match query {
            Some(q) => format!("{path}?q={q}"),
            None => path,
        },
    )
}

fn arb_part() -> impl Strategy<Value = Part> {
    prop_oneof![
        "[a-z0-9 /{}]{0,10}".prop_map(Part::Text),
        arb_path().prop_map(Part::Orders),
        arb_path().prop_map(Part::StockV1),
        arb_path().prop_map(Part::StockV2),
        arb_path().prop_map(Part::Elsewhere),
        arb_path().prop_map(Part::Own),
        arb_path().prop_map(Part::Namespace),
    ]
}

/// Parts joined by separators that end an address, as in JSON, XML or text.
fn arb_body() -> impl Strategy<Value = Vec<(char, Part)>> {
    prop::collection::vec(
        (
            prop::sample::select(vec![' ', '"', '<', '>', '\n']),
            arb_part(),
        ),
        0..12,
    )
}

fn covers() -> Covers {
    let config: MockConfig = serde_json::from_value(serde_json::json!({
        "services": [
            { "name": "orders", "listen_path": "", "real_target_url": "http://orders.internal:8080",
              "is_mocked": false, "rewrite_directory_urls": false, "group_name": "Team", "wsdl_mode": "auto",
              "rules": [] },
            { "name": "stock", "listen_path": "/*", "real_target_url": "https://stock.internal/v1/",
              "is_mocked": true, "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto",
              "rules": [] },
        ],
        "groups": [{ "name": "Team", "code": "team" }],
    }))
    .unwrap();
    Covers::from_config(&config)
}

fn render(response: &MockResponse) -> String {
    let empty = HashMap::new();
    let headers = HashMap::from([("Host".to_string(), MIMICWAY.to_string())]);
    let ctx = TemplateContext {
        row: None,
        state: crate::models::START,
        path_params: &empty,
        query_params: &empty,
        headers: &headers,
        request_body: b"",
        request_path: "",
        seq_counter: 0,
        script_result: None,
    };
    TemplateRenderer::render_body(&response.body, &[], &ctx)
}

fn literal(text: &str) -> MockResponse {
    MockResponse {
        status: 200,
        headers: vec![],
        body: vec![BodyFragment::Literal { value: text.into() }],
        chaos: None,
        events: None,
        file: None,
        callbacks: Vec::new(),
    }
}

/// Longer than the longest name taken from a segment.
const LONG_SEGMENT: &str = "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";

/// An address a directory may name: a few hosts (one written in capitals), segments that are names, reserved names,
/// dots, escapes, letters outside ASCII, a trailing slash, a query.
fn arb_named_address() -> impl Strategy<Value = String> {
    (
        prop::sample::select(vec![
            "http://soap.internal:8080",
            "https://Soap.Internal",
            "http://10.0.0.5:81",
        ]),
        prop::collection::vec(
            prop_oneof![
                // A segment often repeated, so that the same path comes with and without its final slash.
                2 => Just("ws".to_string()),
                3 => "[A-Za-z0-9_-]{1,8}",
                1 => prop::sample::select(vec![
                    ".",
                    "..",
                    "api",
                    "Auth",
                    "%7E",
                    "%zz",
                    "é",
                    "a.b",
                    LONG_SEGMENT
                ])
                .prop_map(str::to_string),
            ],
            0..4,
        ),
        any::<bool>(),
        prop::option::of("[a-z]{1,4}"),
    )
        .prop_map(|(origin, segments, slash, query)| {
            let mut address = origin.to_string();
            for segment in segments {
                address.push('/');
                address.push_str(&segment);
            }
            if slash {
                address.push('/');
            }
            if let Some(q) = query {
                address.push('?');
                address.push_str(&q);
            }
            address
        })
}

fn proxy_service(draft: &ServiceDraft) -> crate::models::Service {
    serde_json::from_value(serde_json::json!({
        "name": draft.name, "listen_path": "", "real_target_url": draft.real_target_url, "is_mocked": false,
        "rewrite_directory_urls": false, "group_name": draft.group_name, "wsdl_mode": "auto", "rules": [],
    }))
    .unwrap()
}

/// Where a covered address goes once relayed: what the proxy itself builds from the cover's target and the rest of the
/// address (`crate::engine::target_url`, the function `intercept.rs::do_proxy` calls), without the query.
fn relayed_to(covers: &Covers, address: &Address<'_>) -> Option<(String, String)> {
    let (cover, rest) = covers.find(address)?;
    let path = rest.find(['?', '#']).map_or(rest, |end| &rest[..end]);
    Some((
        cover.service.name.clone(),
        crate::engine::target_url(cover.target.as_str(), path, None),
    ))
}

proptest! {
    #![proptest_config(crate::test_seed::config(256, 0x6c69_6e6b_7275_6c65))]

    #[test]
    fn a_rewritten_rule_answers_the_observed_body_with_only_the_covered_addresses_replaced(parts in arb_body()) {
        let mut sent = String::new();
        let mut expected = String::new();
        let mut services = BTreeSet::new();
        for (separator, part) in &parts {
            let (s, e) = part.sent_and_expected();
            sent.push(*separator);
            sent.push_str(&s);
            expected.push(*separator);
            expected.push_str(&e);
            match part {
                Part::Orders(_) => { services.insert("orders"); }
                Part::StockV1(p) if !(p.is_empty() || p.starts_with('?')) => { services.insert("stock"); }
                _ => {}
            }
        }
        let mut response = literal(&sent);
        let redirected = redirect_response(&mut response, &covers(), None);
        prop_assert_eq!(render(&response), expected);
        let names: BTreeSet<&str> = redirected.iter().map(|s| s.name.as_str()).collect();
        prop_assert_eq!(names, services);
    }

    #[test]
    fn any_text_is_scanned_without_panic_and_answers_itself_when_nothing_is_covered(
        text in "(\\PC|http://|https://|xmlns=\"|orders.internal:8080|\\{\\{|\\.|:)*"
    ) {
        let mut response = literal(&text);
        let redirected = redirect_response(&mut response, &covers(), None);
        if redirected.is_empty() {
            prop_assert_eq!(render(&response), text);
        }
    }

    /// Each service offered in front of a backend passes the checks of the service form, under a name of its own; once
    /// saved, every address it was offered for is relayed by a service of Mimicway to the very address the directory
    /// named, whether the user keeps one service per address or one for the origin.
    #[test]
    fn the_services_offered_for_named_addresses_are_valid_and_reach_them(
        addresses in prop::collection::vec(arb_named_address(), 1..8),
    ) {
        let body = addresses.join(" ");
        let endpoints = [(
            ObservationKey {
                group_name: None,
                service_name: "directory".into(),
                method: "GET".into(),
                sub_path: "/lookup".into(),
                operation: None,
            },
            vec![ObservedExchange::new(
                HashMap::new(), HashMap::new(), b"", None, 200, HashMap::new(), body.as_bytes(),
                Some("text/plain".into()),
            )],
        )];
        let directory = ServiceDraft {
            name: "directory".into(),
            real_target_url: "http://directory.internal".into(),
            group_name: None,
        };
        let base: MockConfig = serde_json::from_value(serde_json::json!({ "services": [], "groups": [] })).unwrap();
        let taken = BTreeSet::from(["directory".to_string()]);
        let linked = linked_backends(&endpoints, &Covers::from_config(&base), None, &taken);

        let mut names = BTreeSet::from(["directory".to_string()]);
        for draft in linked.iter().flat_map(|b| b.draft.iter().chain(&b.address_drafts)) {
            let service = proxy_service(draft);
            let valid = crate::server::validation::validate_service(&service);
            prop_assert!(valid.is_ok(), "{:?}: {:?}", draft.name, valid.err().map(|e| e.message));
            prop_assert!(names.insert(draft.name.clone()), "{} offered twice", draft.name);
        }

        for per_address in [true, false] {
            let mut config = base.clone();
            config.services.push(proxy_service(&directory));
            for backend in &linked {
                if per_address && !backend.address_drafts.is_empty() {
                    config.services.extend(backend.address_drafts.iter().map(proxy_service));
                } else {
                    config.services.extend(backend.draft.iter().map(proxy_service));
                }
            }
            let covers = Covers::from_config(&config);
            for address in find_addresses(&body) {
                let rest = after_authority(address.text);
                let path = rest.find(['?', '#']).map_or(rest, |end| &rest[..end]);
                // `http://h` and `http://h/` are one address: a request always has a path.
                let named = format!(
                    "{}{}",
                    address.url.origin().ascii_serialization(),
                    if path.is_empty() { "/" } else { path }
                );
                let relayed = relayed_to(&covers, &address);
                let offered_for = linked
                    .iter()
                    .flat_map(|b| &b.address_drafts)
                    .any(|d| address_target(&address).is_some_and(|(t, _)| t == d.real_target_url));
                // A client resolves `.` and `..` before sending, Mimicway's address as well: no service reaches it.
                if crate::server::validation::has_dot_segment(path) {
                    prop_assert!(relayed.is_none(), "{}", address.text);
                } else if per_address && offered_for {
                    prop_assert_eq!(relayed.map(|(_, to)| to), Some(named.clone()), "{}", address.text);
                } else if !per_address && !address.url.username().is_empty() {
                    prop_assert!(relayed.is_none());
                } else if !per_address && address.url.password().is_none() {
                    prop_assert_eq!(relayed.map(|(_, to)| to), Some(named.clone()), "{}", address.text);
                }
            }
        }
    }
}
