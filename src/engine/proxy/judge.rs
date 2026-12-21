// The judge of the relay: the backend itself, called directly. Each generated request (method, path and query with
// encoded characters, repeated headers, values with bytes beyond ASCII, bodies empty, binary, large or chunked, any
// status, a response sent whole or in chunks) goes to a local backend that answers with what it received, once
// directly and once through each way Mimicway relays: a service in proxy mode, the same service observed for
// suggestions in manual mode, and in automatic mode, and a mocked service whose rule says `proxy`. The relayed response
// must be the direct one, byte for byte,
// in its status, the values of each header in their order, and the body, which holds what the backend received. A
// second run sets `PROXY_ALLOWED_TARGETS` and names the backend `localhost`, which the list holds: the list's resolver
// and its direct connections must change nothing either. Automatic mode replaces only the addresses a service of
// Mimicway reaches (decision 4): some requests carry an address of another host, which the echo repeats in its body
// and in `Location`, and no service reaches any address the echo holds. Automatic mode creates no service in front of
// most of them (a whole origin, credentials, a `..` segment); in front of the one it would (`http://elsewhere.test/ws/
// Orders`), the run with `PROXY_ALLOWED_TARGETS` sees it refused by the list, and the runs without a list carry its
// `..` form instead. Automatic mode must change nothing here either, `content-length` and caching included, and the
// configuration must end as it started. Its replacements are judged by the tests of
// `server::suggestion::links::relay`, its creations by those of `server::automatic`.
//
// The only differences allowed come from `proxy.rs` and the router, never from a list of this test's own:
// - headers that `is_hop_by_hop` names, on both sides, which HTTP lets a proxy change (RFC 9110 §7.6.1);
// - on the request, what `forwarding_headers` adds after the caller's own, the hop mark of the relay's client included
//   (a caller's own `mimicway-hop` values, as another instance would send, pass on unchanged before it);
// - on the response, `SERVICE_RESPONSE_POLICY` and the CORS layer's `vary`, which the router appends to every service
//   response after the backend's values (what the layer adds is read from the layer itself, served alone); `content-length` is compared as matching the body or not, the relayed echo being longer by what the
//   relay adds.
//
// What it does not see: `OPTIONS`, which the CORS layer answers itself before any service, preflight or not; a request
// with an `Origin`, whose `access-control-*` headers the CORS layer sets over the backend's; the value of
// `content-length` on a response without content (HEAD, 204, 304); the order between headers of different names (not
// meaningful, RFC 9110 §5.3) and the case of header names (both sides are hyper, which writes them in lower case);
// HTTP/2, TLS and the `Expect: 100-continue` exchange; trailers; paths with `.` or `..` segments, which Mimicway
// refuses on purpose; a backend that fails, is slow or closes early (`tests` in `proxy.rs` cover the timeout); a WSDL
// request, relayed by the same `do_proxy` as a service in proxy mode.
use super::{forwarding_headers, is_hop_by_hop};
use crate::server::browser_guard::SERVICE_RESPONSE_POLICY;
use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Request, Response};
use proptest::prelude::*;
use proptest::test_runner::{TestCaseError, TestRunner};
use std::collections::BTreeMap;

const SEED: u64 = 0x6d69_6d69_6377_6179;
const CASES: u32 = 96;
const CASES_WITH_LIST: u32 = 32;
/// Set by the backend so that hyper does not stamp each response with the current second, which the direct and the
/// relayed calls may straddle.
const BACKEND_DATE: &str = "Sun, 01 Nov 2026 00:00:00 GMT";
const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];
const STATUSES: &[u16] = &[200, 201, 204, 301, 304, 400, 404, 418, 500, 503];
const PATH_CHARS: &str = "abcXYZ019-._~!$&'()*+,;=:@";
const QUERY_CHARS: &str = "abcXYZ019-._~!$'()*+,;:@/?";
/// Request headers; `x-resp-<name>` asks the backend to answer `<name>` with the same value.
const HEADERS: &[&str] = &[
    "x-a",
    "x-b",
    "accept",
    "authorization",
    "cookie",
    "content-type",
    "x-forwarded-for",
    "x-forwarded-host",
    "mimicway-hop",
    "keep-alive",
    "proxy-authorization",
    "x-resp-set-cookie",
    "x-resp-cache-control",
    "x-resp-etag",
    "x-resp-x-a",
    "x-resp-content-type",
    "x-resp-keep-alive",
    "x-resp-content-security-policy",
    "x-resp-vary",
];

/// Addresses that no service of the judge reaches, carried by a request in `x-address` and `x-resp-location`. Automatic
/// mode creates no service in front of the last three (decision 4); in front of the first it tries, which only the run
/// with `PROXY_ALLOWED_TARGETS` refuses: the runs without a list send `ACTED_ON_WITHOUT_LIST` instead.
const ADDRESSES: &[&str] = &[
    ACTED_ON,
    "http://elsewhere.test/ws/../Orders",
    "https://other.invalid/",
    "http://user:pw@elsewhere.test/x?y=1",
];
const ACTED_ON: &str = "http://elsewhere.test/ws/Orders";
const ACTED_ON_WITHOUT_LIST: &str = "http://elsewhere.test/ws/./Orders";

type Fields = BTreeMap<String, Vec<String>>;

#[derive(Debug, Clone)]
enum BodyShape {
    Empty,
    Small(Vec<u8>),
    /// Expanded from a seed: a body of hundreds of KiB stored in the case would make shrinking slow.
    Large {
        len: usize,
        seed: u64,
    },
    Chunked(Vec<Vec<u8>>),
}

#[derive(Debug, Clone)]
struct Case {
    method: &'static str,
    target: String,
    headers: Vec<(&'static str, Vec<u8>)>,
    body: BodyShape,
    status: u16,
    chunked_response: bool,
    address: Option<&'static str>,
}

fn encoded(chars: &'static str) -> impl Strategy<Value = String> {
    let plain = prop::sample::select(chars.chars().collect::<Vec<_>>()).prop_map(String::from);
    let escape = any::<u8>().prop_map(|b| format!("%{b:02X}"));
    prop::collection::vec(prop_oneof![4 => plain, 1 => escape], 0..6).prop_map(|v| v.concat())
}

fn arb_target() -> impl Strategy<Value = String> {
    let segment = encoded(PATH_CHARS).prop_filter("dot segment", |s| {
        !crate::server::validation::has_dot_segment(s)
    });
    let pair = (encoded(QUERY_CHARS), prop::option::of(encoded(QUERY_CHARS)))
        .prop_map(|(k, v)| v.map_or(k.clone(), |v| format!("{k}={v}")));
    let query = prop::option::of(prop::collection::vec(pair, 0..4).prop_map(|p| p.join("&")));
    // No segment at all is the address of the service itself (`/relay`), relayed to its target as written.
    (prop::collection::vec(segment, 0..4), query).prop_map(|(segments, query)| {
        let path = if segments.is_empty() {
            String::new()
        } else {
            format!("/{}", segments.join("/"))
        };
        query.map_or(path.clone(), |q| format!("{path}?{q}"))
    })
}

fn arb_value() -> impl Strategy<Value = Vec<u8>> {
    let byte = prop_oneof![8 => 0x21u8..0x7f, 1 => Just(b' '), 1 => 0x80u8..=0xff];
    prop::collection::vec(byte, 1..12).prop_map(|mut v| {
        while v.last() == Some(&b' ') {
            v.pop();
        }
        while v.first() == Some(&b' ') {
            v.remove(0);
        }
        if v.is_empty() { b"v".to_vec() } else { v }
    })
}

fn arb_body() -> impl Strategy<Value = BodyShape> {
    let bytes = || prop::collection::vec(any::<u8>(), 1..64);
    prop_oneof![
        3 => Just(BodyShape::Empty),
        3 => bytes().prop_map(BodyShape::Small),
        1 => (64 * 1024..512 * 1024usize, any::<u64>()).prop_map(|(len, seed)| BodyShape::Large { len, seed }),
        2 => prop::collection::vec(bytes(), 0..4).prop_map(BodyShape::Chunked),
    ]
}

fn arb_case() -> impl Strategy<Value = Case> {
    (
        prop::sample::select(METHODS),
        arb_target(),
        prop::collection::vec((prop::sample::select(HEADERS), arb_value()), 0..8),
        arb_body(),
        prop::sample::select(STATUSES),
        any::<bool>(),
        prop::option::of(prop::sample::select(ADDRESSES)),
    )
        .prop_map(
            |(method, target, headers, body, status, chunked_response, address)| Case {
                method,
                target,
                headers,
                body,
                status,
                chunked_response,
                address,
            },
        )
}

/// Header values grouped by name, without the hop-by-hop ones, values in the order received. A value is written with
/// its bytes beyond ASCII escaped, which keeps it exact and readable in a failure.
fn fields(headers: &HeaderMap) -> Fields {
    let mut out = Fields::new();
    for (name, value) in headers {
        if !is_hop_by_hop(name.as_str()) {
            out.entry(name.as_str().to_string())
                .or_default()
                .push(value.as_bytes().escape_ascii().to_string());
        }
    }
    out
}

/// The backend: its body is what it received (method, target, headers, body), its status and headers what the request
/// asked for.
async fn echo(req: Request<Body>) -> Response<Body> {
    let (parts, body) = req.into_parts();
    let body = axum::body::to_bytes(body, usize::MAX)
        .await
        .unwrap_or_default();
    let mut out = format!("{}\n{}\n", parts.method, parts.uri).into_bytes();
    for (name, values) in fields(&parts.headers) {
        for value in values {
            out.extend_from_slice(format!("{name}\t{value}\n").as_bytes());
        }
    }
    out.push(b'\n');
    out.extend_from_slice(&body);

    let status = parts
        .headers
        .get("x-echo-status")
        .and_then(|v| v.to_str().ok()?.parse::<u16>().ok())
        .unwrap_or(200);
    let mut resp = Response::builder()
        .status(status)
        .header("date", BACKEND_DATE);
    for (name, value) in &parts.headers {
        if let Some(asked) = name.as_str().strip_prefix("x-resp-") {
            resp = resp.header(asked, value.clone());
        }
    }
    let body = if parts.headers.contains_key("x-echo-chunked") {
        let chunks: Vec<Result<Bytes, std::io::Error>> = out
            .chunks(out.len().div_ceil(3).max(1))
            .map(|c| Ok(Bytes::copy_from_slice(c)))
            .collect();
        Body::from_stream(futures_util::stream::iter(chunks))
    } else {
        Body::from(out)
    };
    resp.body(body).unwrap()
}

/// What the backend reported receiving, read back from its body.
#[derive(Clone, PartialEq)]
struct Received {
    request_line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Received {
    fn parse(body: &[u8]) -> Option<Self> {
        let end = body.windows(2).position(|w| w == b"\n\n")?;
        let head = std::str::from_utf8(&body[..end]).ok()?;
        let mut lines = head.lines();
        let request_line = format!("{} {}", lines.next()?, lines.next()?);
        let headers = lines
            .map(|l| {
                l.split_once('\t')
                    .map(|(n, v)| (n.to_string(), v.to_string()))
            })
            .collect::<Option<_>>()?;
        Some(Self {
            request_line,
            headers,
            body: body[end + 2..].to_vec(),
        })
    }
}

impl std::fmt::Debug for Received {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Received")
            .field("request_line", &self.request_line)
            .field("headers", &self.headers)
            .field("body", &Summary(&self.body))
            .finish()
    }
}

/// A body shown by its length and first bytes: a full dump of 500 KiB hides the difference.
struct Summary<'a>(&'a [u8]);

impl std::fmt::Debug for Summary<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let head = &self.0[..self.0.len().min(48)];
        write!(
            f,
            "{} bytes {:?}",
            self.0.len(),
            String::from_utf8_lossy(head)
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Content {
    Echo(Received),
    /// A status without body (HEAD, 204, 304), or a body that is not an echo.
    Other(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
struct Observed {
    status: u16,
    /// `content-length` is replaced by whether it matches the body: the relayed echo is longer by what the relay adds.
    headers: Fields,
    content: Content,
}

struct Setup {
    client: reqwest::Client,
    /// The backend called directly: its origin, then the path the services' target carries.
    direct: String,
    mimicway: String,
    /// The values of `vary` that the router's CORS layer adds to a response, read from the layer itself.
    layer_vary: Vec<String>,
    store: crate::store::MockStore,
    listed: bool,
    /// The relay's client, whose keys give the hop mark of each relayed request.
    proxy: crate::engine::ProxyClient,
}

impl Setup {
    /// With `listed`, the services reach the backend through the name `localhost`, the only entry of the list. Their
    /// target is the backend's origin followed by `base_path` (`/ws/Orders`, an address a directory names, or nothing).
    async fn start(listed: bool, base_path: &str) -> Self {
        let backend = serve(axum::Router::new().fallback(echo)).await;
        let target = match listed {
            true => backend.replace("127.0.0.1", "localhost"),
            false => backend.clone(),
        } + base_path;
        let rules: Vec<_> = METHODS
            .iter()
            .map(|m| {
                serde_json::json!({
                    "name": format!("relay-{m}"), "method": m, "sub_path": null, "action": "proxy",
                    "script": null, "conditions": {"all_of": [], "any_of": []},
                    "response": {"status": 200, "headers": [], "body": []}
                })
            })
            .collect();
        let service = |name: &str, mocked: bool, rules: &[serde_json::Value]| {
            serde_json::json!({
                "name": name, "listen_path": "", "real_target_url": target, "is_mocked": mocked,
                "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "mock", "rules": rules
            })
        };
        let config = serde_json::from_value(serde_json::json!({
            "services": [
                service("relay", false, &[]), service("observed", false, &[]), service("automatic", false, &[]),
                service("ruled", true, &rules)
            ],
            "groups": []
        }))
        .unwrap();
        let data_dir = temp_data_dir("proxy-judge");
        let mut state = test_state(&data_dir, config, auth_disabled()).await;
        if listed {
            state.proxy = crate::engine::ProxyClient::restricted(
                crate::engine::AllowedTargets::parse("localhost").unwrap(),
            );
        }
        use crate::server::observation::ObservationMode;
        state
            .observation
            .toggle
            .enable(None, "observed", ObservationMode::Manual);
        state
            .observation
            .toggle
            .enable(None, "automatic", ObservationMode::Automatic);
        let store = state.store.clone();
        let proxy = state.proxy.clone();
        let mimicway = serve(crate::server::build_router(state, &data_dir)).await;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .unwrap();
        let layer_vary = Self::layer_vary(&client).await;
        Self {
            client,
            direct: backend + base_path,
            mimicway,
            layer_vary,
            store,
            listed,
            proxy,
        }
    }

    /// What the CORS layer of `build_router` (the default browser guard's) adds in `vary`, on a response that has
    /// none: the layer's own choice, which depends on its settings and on the tower-http version.
    async fn layer_vary(client: &reqwest::Client) -> Vec<String> {
        let guard = crate::server::browser_guard::BrowserGuard::new("");
        let bare = serve(
            axum::Router::new()
                .fallback(|| async {})
                .layer(guard.cors_layer()),
        )
        .await;
        let resp = client.get(format!("{bare}/svc/x")).send().await.unwrap();
        fields(resp.headers()).remove("vary").unwrap_or_default()
    }

    async fn send(&self, base: &str, case: &Case) -> Result<Observed, TestCaseError> {
        let method = reqwest::Method::from_bytes(case.method.as_bytes()).unwrap();
        let mut req = self
            .client
            .request(method, format!("{base}{}", case.target))
            .header("x-echo-status", case.status.to_string());
        if case.chunked_response {
            req = req.header("x-echo-chunked", "1");
        }
        if let Some(address) = case.address {
            let address = if address == ACTED_ON && !self.listed {
                ACTED_ON_WITHOUT_LIST
            } else {
                address
            };
            req = req
                .header("x-address", address)
                .header("x-resp-location", address);
        }
        for (name, value) in &case.headers {
            req = req.header(
                *name,
                reqwest::header::HeaderValue::from_bytes(value).unwrap(),
            );
        }
        req = match &case.body {
            BodyShape::Empty => req,
            BodyShape::Small(bytes) => req.body(bytes.clone()),
            BodyShape::Large { len, seed } => {
                let mut rng = fastrand::Rng::with_seed(*seed);
                req.body((0..*len).map(|_| rng.u8(..)).collect::<Vec<u8>>())
            }
            BodyShape::Chunked(chunks) => {
                let chunks: Vec<Result<Vec<u8>, std::io::Error>> =
                    chunks.iter().cloned().map(Ok).collect();
                req.body(reqwest::Body::wrap_stream(futures_util::stream::iter(
                    chunks,
                )))
            }
        };
        let resp = req
            .send()
            .await
            .map_err(|e| TestCaseError::fail(format!("{base}: {e}")))?;
        let status = resp.status().as_u16();
        let mut headers = fields(resp.headers());
        let body = resp
            .bytes()
            .await
            .map_err(|e| TestCaseError::fail(format!("{base}: body: {e}")))?;
        // A response without content by definition (RFC 9110 §8.6): the value describes no body sent, and hyper on the
        // backend side even writes one on a 204, which the observed relay, buffering an empty body, leaves out.
        if case.method == "HEAD" || matches!(status, 204 | 304) {
            headers.remove("content-length");
        }
        if let Some(lengths) = headers.get_mut("content-length") {
            for length in lengths {
                let matches = *length == body.len().to_string();
                *length = if matches { "=body" } else { "!=body" }.into();
            }
        }
        let content = match Received::parse(&body) {
            Some(received) => Content::Echo(received),
            None => Content::Other(body.to_vec()),
        };
        Ok(Observed {
            status,
            headers,
            content,
        })
    }

    /// The direct response, changed only as `proxy.rs` and the router say a relay may change it.
    fn expected_relayed(&self, mut direct: Observed, mark: &str) -> Observed {
        let headers = &mut direct.headers;
        let mut append =
            |name: &str, value: String| headers.entry(name.into()).or_default().push(value);
        append("content-security-policy", SERVICE_RESPONSE_POLICY.into());
        // The CORS layer's `vary`, appended after the backend's values, none of which it may drop or replace.
        for value in &self.layer_vary {
            append("vary", value.clone());
        }
        if let Content::Echo(received) = &mut direct.content {
            let host = self.mimicway.trim_start_matches("http://");
            let mut added: Vec<_> = forwarding_headers(host, mark)
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect();
            // The backend lists names in order; the added values come after the caller's values of the same name.
            for (name, value) in added.drain(..) {
                let at = received
                    .headers
                    .iter()
                    .rposition(|(n, _)| *n <= name)
                    .map_or(0, |i| i + 1);
                received.headers.insert(at, (name, value));
            }
        }
        direct
    }

    async fn check(&self, case: &Case) -> Result<(), TestCaseError> {
        // The backend's address for this request: the target joined to the path by one slash, the target alone, as
        // written, when nothing follows the service's name (`target_url`'s contract, which a target ending with a
        // slash makes visible: `/ws/` and `/` give `/ws/`, not `/ws//`).
        let direct = match case.target.starts_with('/') {
            true => self.direct.trim_end_matches('/'),
            false => self.direct.as_str(),
        };
        let url = format!("{direct}{}", case.target);
        let direct = self.send(direct, case).await?;
        prop_assert_eq!(
            direct.status,
            case.status,
            "the backend itself did not answer as asked"
        );
        for service in ["relay", "observed", "automatic", "ruled"] {
            // Each service marks what it relays with its own mark.
            let relaying = crate::engine::RelayingService {
                group: None,
                name: service.into(),
            };
            let mark = self.proxy.hop_mark(&relaying, case.method, &url);
            let expected = self.expected_relayed(direct.clone(), &mark);
            let relayed = self
                .send(&format!("{}/{service}", self.mimicway), case)
                .await?;
            prop_assert_eq!(&relayed, &expected, "through `{}`", service);
        }
        Ok(())
    }
}

fn judge(listed: bool, base_path: &str, cases: u32, seed: u64) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let setup = rt.block_on(Setup::start(listed, base_path));
    let config = crate::test_seed::config(cases, seed);
    let before = rt.block_on(setup.store.snapshot());
    let result = TestRunner::new(config).run(&arb_case(), |case| rt.block_on(setup.check(&case)));
    if let Err(e) = result {
        panic!("{e}");
    }
    // Automatic mode created no service. The rules it may save change nothing a service in proxy mode relays.
    let observation = rt.block_on(setup.store.snapshot());
    assert_eq!(observation.services.len(), before.services.len());
    assert!(observation.services.iter().all(|s| s.automatic.is_none()));
}

#[test]
fn every_relay_answers_what_the_backend_answers_directly() {
    judge(false, "/ws/Orders", CASES, SEED);
}

#[test]
fn every_relay_answers_what_the_backend_answers_for_a_target_that_is_an_origin_or_ends_with_a_slash()
 {
    judge(false, "", CASES_WITH_LIST, SEED ^ 2);
    judge(false, "/ws/", CASES_WITH_LIST, SEED ^ 3);
}

#[test]
fn every_relay_answers_the_same_when_the_list_holds_its_target() {
    judge(true, "", CASES_WITH_LIST, SEED ^ 1);
}

// ---------------------------------------------------------------------------------------------------------------
// A relay that comes back to its instance

/// The services of one instance, all relaying to `target(name)`: in proxy mode, observed in manual and in automatic
/// mode, and mocked with a `proxy` rule for each method, as the judge above.
async fn instance(
    listener: tokio::net::TcpListener,
    target: impl Fn(&str) -> String,
) -> (String, crate::server::request_log::RequestLog) {
    let rules: Vec<_> = METHODS
        .iter()
        .map(|m| {
            serde_json::json!({
                "name": format!("relay-{m}"), "method": m, "sub_path": null, "action": "proxy",
                "script": null, "conditions": {"all_of": [], "any_of": []},
                "response": {"status": 200, "headers": [], "body": []}
            })
        })
        .collect();
    let service = |name: &str, mocked: bool, rules: &[serde_json::Value]| {
        serde_json::json!({
            "name": name, "listen_path": "", "real_target_url": target(name), "is_mocked": mocked,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "mock", "rules": rules
        })
    };
    let config = serde_json::from_value(serde_json::json!({
        "services": [
            service("relay", false, &[]), service("observed", false, &[]), service("automatic", false, &[]),
            service("ruled", true, &rules)
        ],
        "groups": []
    }))
    .unwrap();
    let data_dir = temp_data_dir("relay-loop");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    use crate::server::observation::ObservationMode;
    state
        .observation
        .toggle
        .enable(None, "observed", ObservationMode::Manual);
    state
        .observation
        .toggle
        .enable(None, "automatic", ObservationMode::Automatic);
    let log = state.request_log.clone();
    let port = listener.local_addr().unwrap().port();
    let app = crate::server::build_router(state, &data_dir);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://127.0.0.1:{port}"), log)
}

/// A service whose target is its own instance under another address (`localhost` for `127.0.0.1`, as a bridge address
/// or a cluster's service name would be), each way Mimicway relays: the first hop back answers 508 with a body that
/// names the loop, and the caller gets it through the first relay. The target appends a segment, so that each hop
/// would send a longer path: the mark of what came back is recognised, not only a request repeated as it was.
#[tokio::test]
async fn a_relay_that_comes_back_to_its_instance_is_refused_at_the_first_hop_back() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (mimicway, log) = instance(listener, |name| {
        format!("http://localhost:{port}/{name}/again")
    })
    .await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for name in ["relay", "observed", "automatic", "ruled"] {
        for method in ["GET", "POST"] {
            let resp = client
                .request(method.parse().unwrap(), format!("{mimicway}/{name}/x?q=1"))
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status().as_u16(), 508, "{method} {name}");
            assert_eq!(
                resp.text().await.unwrap(),
                super::RELAY_LOOP,
                "{method} {name}"
            );
            // The relay that refused, then the first one, which handed its answer back.
            let recent = log.recent(2);
            assert_eq!(recent[0].status, 508, "{method} {name}");
            assert_eq!(recent[1].status, 508, "{method} {name}");
        }
    }
}

/// Two instances in a chain relay as before, each adding its mark after the one before; two instances that relay to
/// each other are refused when the request comes round to a service again: as it left it, or under another path that
/// the service would relay as it did the first time.
#[tokio::test]
async fn a_chain_of_two_instances_relays_and_a_round_between_them_is_refused() {
    let backend = serve(axum::Router::new().fallback(echo)).await;
    let behind = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (second, _) = instance(behind, |_| backend.clone()).await;
    let front = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (first, _) = instance(front, |name| format!("{second}/{name}")).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for name in ["relay", "observed", "automatic", "ruled"] {
        let resp = client
            .get(format!("{first}/{name}/x"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200, "{name}");
        let received = Received::parse(&resp.bytes().await.unwrap()).unwrap();
        assert_eq!(received.request_line, "GET /x", "{name}");
        let marks: Vec<_> = received
            .headers
            .iter()
            .filter(|(n, _)| n == crate::engine::HOP_HEADER)
            .map(|(_, v)| v.clone())
            .collect();
        assert_eq!(marks.len(), 2, "{name}: {marks:?}");
        assert_ne!(marks[0], marks[1], "{name}");
    }

    // Each instance's services relay to the other's service of the same name.
    let a = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let b = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (a_port, b_port) = (
        a.local_addr().unwrap().port(),
        b.local_addr().unwrap().port(),
    );
    let (a_url, _) = instance(a, |name| format!("http://localhost:{b_port}/{name}")).await;
    instance(b, |name| format!("http://localhost:{a_port}/{name}")).await;
    for name in ["relay", "observed", "automatic", "ruled"] {
        let resp = client
            .get(format!("{a_url}/{name}/x"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 508, "{name}");
        assert_eq!(resp.text().await.unwrap(), super::RELAY_LOOP, "{name}");
    }

    // The request goes round under paths that change from one service to the next (`/relay/x`, then `/observed/x`):
    // known when a service is about to send again what it sent before, by the mark of what it would send.
    let a = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let b = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (a_port, b_port) = (
        a.local_addr().unwrap().port(),
        b.local_addr().unwrap().port(),
    );
    let (a_url, _) = instance(a, |_| format!("http://localhost:{b_port}/relay")).await;
    instance(b, |_| format!("http://localhost:{a_port}/observed")).await;
    let resp = client.get(format!("{a_url}/relay/x")).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 508);
    assert_eq!(resp.text().await.unwrap(), super::RELAY_LOOP);
}

/// A backend that calls Mimicway in turn, at `{mimicway}{prefix}{its own path}`, passing on every header it received
/// (as a gateway or a service that forwards its caller's headers does), and answers what Mimicway answered.
async fn passing_on(mimicway: String, prefix: &'static str) -> String {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    serve(axum::Router::new().fallback(move |req: Request<Body>| {
        let (client, mimicway) = (client.clone(), mimicway.clone());
        async move {
            let (parts, body) = req.into_parts();
            let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
            let mut call = client.request(
                parts.method.clone(),
                format!("{mimicway}{prefix}{}", parts.uri),
            );
            for (name, value) in &parts.headers {
                if !matches!(name.as_str(), "host" | "content-length") {
                    call = call.header(name, value);
                }
            }
            let resp = call.body(body).send().await.unwrap();
            let status = resp.status();
            Response::builder()
                .status(status)
                .body(Body::from(resp.bytes().await.unwrap()))
                .unwrap()
        }
    }))
    .await
}

/// Services of one instance in a chain, through a backend that passes the marks on, relay: the second service is
/// reached with the very path the first one sent (`/orders/42`), or relays the very path the first one sent
/// (`/graphql`), and neither is the service that relayed it.
#[tokio::test]
async fn services_of_one_instance_in_a_chain_relay_through_a_backend_that_passes_the_marks_on() {
    let backend = serve(axum::Router::new().fallback(echo)).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mimicway = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let gateway = passing_on(mimicway.clone(), "").await;
    let shipping = passing_on(mimicway.clone(), "/shipping").await;
    let service = |name: &str, target: &str| {
        serde_json::json!({
            "name": name, "listen_path": "", "real_target_url": target, "is_mocked": false,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
        })
    };
    let config = serde_json::from_value(serde_json::json!({
        "services": [
            service("front", &gateway), service("orders", &backend),
            service("billing", &shipping), service("shipping", &backend)
        ],
        "groups": []
    }))
    .unwrap();
    let data_dir = temp_data_dir("relay-chain-one-instance");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let app = crate::server::build_router(state, &data_dir);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for (method, path, received) in [
        ("GET", "/front/orders/42", "GET /42"),
        ("POST", "/billing/graphql", "POST /graphql"),
    ] {
        let resp = client
            .request(method.parse().unwrap(), format!("{mimicway}{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200, "{path}");
        let echo = Received::parse(&resp.bytes().await.unwrap()).unwrap();
        assert_eq!(echo.request_line, received, "{path}");
        let marks = echo
            .headers
            .iter()
            .filter(|(n, _)| n == crate::engine::HOP_HEADER)
            .count();
        assert_eq!(marks, 2, "{path}");
    }
}

/// An instance whose services, in proxy mode and outside any group, are the given (name, target) pairs, each way a
/// relay goes: `way` is `relay`, `observed`, `automatic` or `ruled`, as in `instance`.
async fn instance_of(
    listener: tokio::net::TcpListener,
    way: &str,
    services: &[(String, String)],
) -> (String, crate::server::request_log::RequestLog) {
    use crate::server::observation::ObservationMode;
    let rule = serde_json::json!({
        "name": "relay", "method": "GET", "sub_path": null, "action": "proxy", "script": null,
        "conditions": {"all_of": [], "any_of": []},
        "response": {"status": 200, "headers": [], "body": []}
    });
    let ruled = way == "ruled";
    let rules = if ruled { vec![rule] } else { vec![] };
    let services_json: Vec<_> = services
        .iter()
        .map(|(name, target)| {
            serde_json::json!({
                "name": name, "listen_path": "", "real_target_url": target, "is_mocked": ruled,
                "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "mock", "rules": rules
            })
        })
        .collect();
    let config =
        serde_json::from_value(serde_json::json!({"services": services_json, "groups": []}))
            .unwrap();
    let data_dir = temp_data_dir("relay-round");
    let state = test_state(&data_dir, config, auth_disabled()).await;
    for (name, _) in services {
        match way {
            "observed" => state
                .observation
                .toggle
                .enable(None, name, ObservationMode::Manual),
            "automatic" => state
                .observation
                .toggle
                .enable(None, name, ObservationMode::Automatic),
            _ => {}
        }
    }
    let log = state.request_log.clone();
    let port = listener.local_addr().unwrap().port();
    let app = crate::server::build_router(state, &data_dir);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://127.0.0.1:{port}"), log)
}

/// Services whose targets lead to each other, each adding a segment, never see the same path twice. The round stops
/// after `MAX_HOPS` relays with a sentence that names the loop: between two and three services of one instance, each way
/// Mimicway relays, and between replicas, each with keys of its own (two instances of the same services, each sending
/// to the other, as a balancer that alternates does).
#[tokio::test]
async fn a_round_whose_path_grows_is_refused_after_a_bounded_number_of_relays() {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for way in ["relay", "observed", "automatic", "ruled"] {
        for services in [2, 3] {
            for replicas in [1, 2] {
                let mut listeners = Vec::new();
                for _ in 0..replicas {
                    listeners.push(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap());
                }
                let ports: Vec<_> = listeners
                    .iter()
                    .map(|l| l.local_addr().unwrap().port())
                    .collect();
                let mut started = Vec::new();
                for (i, listener) in listeners.into_iter().enumerate() {
                    let next = ports[(i + 1) % replicas];
                    let round: Vec<_> = (0..services)
                        .map(|s| {
                            let to = (s + 1) % services;
                            (format!("s{s}"), format!("http://localhost:{next}/s{to}/1"))
                        })
                        .collect();
                    started.push(instance_of(listener, way, &round).await);
                }
                let what = format!("{way}, {services} services, {replicas} replicas");
                let url = format!("{}/s0/x", started[0].0);
                let resp = client.get(url).send().await.unwrap();
                assert_eq!(resp.status().as_u16(), 508, "{what}");
                assert_eq!(resp.text().await.unwrap(), super::RELAY_TOO_LONG, "{what}");
                // The relays, then the one that refused.
                let calls: usize = started.iter().map(|(_, log)| log.recent(200).len()).sum();
                assert_eq!(calls, super::MAX_HOPS + 1, "{what}");
            }
        }
    }
}

/// A chain of as many services as a request may go through relays to its backend, each adding its mark; with one more,
/// the last is refused.
#[tokio::test]
async fn a_chain_of_services_relays_up_to_the_bound() {
    let backend = serve(axum::Router::new().fallback(echo)).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let chain: Vec<_> = (0..=super::MAX_HOPS)
        .map(|i| match i {
            0 => ("s0".to_owned(), backend.clone()),
            _ => (
                format!("s{i}"),
                format!("http://localhost:{port}/s{}", i - 1),
            ),
        })
        .collect();
    let (mimicway, _) = instance_of(listener, "relay", &chain).await;
    let call = |services: usize| client.get(format!("{mimicway}/s{}/x", services - 1)).send();

    let resp = call(super::MAX_HOPS).await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let received = Received::parse(&resp.bytes().await.unwrap()).unwrap();
    assert_eq!(received.request_line, "GET /x");
    let marks = received
        .headers
        .iter()
        .filter(|(n, _)| n == crate::engine::HOP_HEADER)
        .count();
    assert_eq!(marks, super::MAX_HOPS);

    let resp = call(super::MAX_HOPS + 1).await.unwrap();
    assert_eq!(resp.status().as_u16(), 508);
    assert_eq!(resp.text().await.unwrap(), super::RELAY_TOO_LONG);
}
