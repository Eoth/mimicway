// The judge of the relay in automatic mode: real servers on this machine, a directory and two backends, and Mimicway's
// real router in front, so that the verdict comes from the interception and the relay, not from the code that
// rewrites. The directory answers with a generated body whose parts are known in advance (an element per address,
// found back by its index, never by the scanner under test) and an address in `Location`. Each server reports the
// host and the path it was asked for. Then, for each address the backend wrote:
// - replaced: the new text is the address in Mimicway of a service in proxy mode of the directory's group, and a
//   request to it, through Mimicway, reaches the very server, host, path and query that a request to the address
//   itself reaches;
// - left as written: no address in Mimicway of such a service reaches it. Every way a service could reach it is
//   tried, each service's path followed by what comes after its target in the address, with and without the target's
//   trailing slash, which is all that a relay can build (`target_url`). The exceptions are the decision's own, known by
//   the generator that wrote them: a user name or password, an XML namespace, a `.` or `..` segment, an address longer
//   than `MAX_RELAY_ADDRESS_LEN`.
// Observation must keep the directory's own body, and say how many addresses were replaced. The paths and targets are
// the test's own constants: nothing of the code under test reads an address for the judge.
// The directory is observed in automatic mode, which also creates a proxy service in front of each address no service
// reaches (`server::automatic`), up to its bound: the services judged are those of the configuration once the
// directory has answered, read from the store, so that a created service is judged like the others. A service created
// for an address no server answers (no such host, `https`) is judged by asking it too: through Mimicway, no answer
// either.
//
// What it does not see: the conditions on the body that are not about addresses (compression, media type, signature,
// size, encoding), judged one by one below; a backend that answers in another way than with what it received; HTTP/2
// and TLS (an `https` address is judged only as one no server answers); a `Host` other than the address the test
// reached Mimicway at.
use super::*;
use crate::server::observation::{ObservationMode, ObservationState};
use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};
use axum::body::Body;
use axum::http::{Request, Response};
use proptest::prelude::*;
use proptest::test_runner::{TestCaseError, TestRunner};

const SEED: u64 = 0x7265_6c61_795f_6175;
const CASES: u32 = 128;

/// A server that reports what it received: its name, the `Host` it was asked for, then the path and query
/// (`B 127.0.0.1:4000 /x?q=1`). The directory, asked by `POST`, answers with the body it was sent, in the media type
/// of `x-type` and with the `Location` of `x-location`.
fn reporter(name: &'static str) -> axum::Router {
    axum::Router::new().fallback(move |req: Request<Body>| async move {
        let (parts, body) = req.into_parts();
        if name == "D" && parts.method == axum::http::Method::POST {
            let body = axum::body::to_bytes(body, usize::MAX)
                .await
                .unwrap_or_default();
            let mut resp = Response::builder().status(200);
            if let Some(t) = parts.headers.get("x-type") {
                resp = resp.header("content-type", t.clone());
            }
            if let Some(l) = parts.headers.get("x-location") {
                resp = resp.header("location", l.clone());
            }
            return resp.body(Body::from(body)).unwrap();
        }
        let host = parts
            .headers
            .get("host")
            .map(|h| String::from_utf8_lossy(h.as_bytes()).into_owned())
            .unwrap_or_default();
        Response::builder()
            .status(200)
            .header("content-type", "text/plain")
            .body(Body::from(format!("{name} {host} {}", parts.uri)))
            .unwrap()
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Origin {
    /// Backend A by its address.
    A,
    /// Backend A by the name `localhost`: another host for the services, the same server.
    ALocalhost,
    /// Backend A by `localhost`, written in capitals.
    ALoud,
    /// Backend A's address and port in `https`, which no server answers.
    AHttps,
    B,
    /// Backend B by its address written as one decimal number, which the URL standard reads as `127.0.0.1`.
    BDecimal,
    Directory,
    /// No server: an address left as written cannot be asked.
    Elsewhere,
    Mimicway,
}

#[derive(Debug, Clone)]
struct Named {
    origin: Origin,
    credentials: bool,
    /// The path, query and fragment, exactly as written after the origin.
    path: String,
    /// Whether the path holds a `.`, `..` or `%2e` segment.
    dotted: bool,
    /// After the address, inside its element: punctuation that ends a sentence, never part of the address.
    punctuation: &'static str,
}

impl Named {
    /// An exception of the decision: never replaced, whoever could reach it.
    fn never_replaced(&self) -> bool {
        self.credentials || self.dotted || self.path.len() > MAX_RELAY_ADDRESS_LEN
    }
}

#[derive(Debug, Clone)]
enum Part {
    Address(Named),
    /// The address of an XML namespace, which names a vocabulary and is never replaced.
    Namespace(Named),
}

fn arb_named() -> impl Strategy<Value = Named> {
    // Backend A is the origin of most targets: it is drawn most often.
    let origin = prop_oneof![
        3 => Just(Origin::A),
        2 => Just(Origin::ALocalhost),
        1 => Just(Origin::ALoud),
        1 => Just(Origin::AHttps),
        1 => Just(Origin::B),
        1 => Just(Origin::BDecimal),
        1 => Just(Origin::Directory),
        1 => Just(Origin::Elsewhere),
        1 => Just(Origin::Mimicway),
    ];
    // The targets of the services, and paths beside them: one segment more or less, a slash more or less, the part of
    // a target that another service takes, the targets of services the relay must not send to.
    let start = prop::sample::select(vec![
        "",
        "/soap/Orders",
        "/soap/Orders/hidden",
        "/soap/OrdersX",
        "/soap",
        "/v1",
        "/v1/",
        "/narrow/only",
        "/narrow/other",
        "/rules",
        "/outside",
        "/loose",
        "/shadow",
    ]);
    let segment = prop::sample::select(vec![
        "x", "a-b", "Orders", "%7E", "%2e", ".", "..", "\u{e9}", "only", "hidden",
    ]);
    (
        origin,
        prop::bool::weighted(0.12),
        start,
        prop::collection::vec(segment, 0..3),
        any::<bool>(),
        // Rare enough that the address of a target alone comes often: the cases at its edge (`/v1` for `/v1/`).
        prop::option::weighted(0.25, "[a-z]{1,3}=[0-9]{1,2}"),
        prop::option::weighted(0.15, "[a-z]{1,3}"),
        prop::sample::select(vec!["", "", "", ".", ","]),
        prop::bool::weighted(0.05),
    )
        .prop_map(
            |(origin, credentials, start, segments, slash, query, fragment, punctuation, long)| {
                let mut path = start.to_string();
                let dotted = segments.iter().any(|s| matches!(*s, "." | ".." | "%2e"));
                let last_is_dots = segments.last().is_some_and(|s| matches!(*s, "." | ".."));
                for s in segments {
                    path.push('/');
                    path.push_str(s);
                }
                if long {
                    path.push('/');
                    path.push_str(&"y".repeat(MAX_RELAY_ADDRESS_LEN));
                }
                // An address that ends with a dot ends a sentence there: the dot is not part of it.
                if slash || (last_is_dots && !long) {
                    path.push('/');
                }
                if let Some(q) = query {
                    path.push('?');
                    path.push_str(&q);
                }
                if let Some(f) = fragment {
                    path.push('#');
                    path.push_str(&f);
                }
                Named {
                    origin,
                    credentials: credentials && origin != Origin::Mimicway,
                    path,
                    dotted,
                    punctuation,
                }
            },
        )
}

fn arb_part() -> impl Strategy<Value = Part> {
    prop_oneof![
        6 => arb_named().prop_map(Part::Address),
        1 => arb_named().prop_map(Part::Namespace),
    ]
}

/// A service of the judge's configuration: its path in Mimicway, the origin and path of its target, and whether the
/// relay of the directory may send the application to it (in proxy mode, in the directory's group).
struct Judged {
    prefix: String,
    origin: String,
    target_path: String,
    relays: bool,
    /// Created by automatic mode.
    created: bool,
}

struct Setup {
    client: reqwest::Client,
    services: Vec<Judged>,
    a: String,
    b: String,
    directory: String,
    mimicway: String,
    observation: ObservationState,
    store: crate::store::MockStore,
    /// Every address the directory was made to write, as the URL parser reads it, without its query or fragment: what a
    /// service created by automatic mode may have as its target, and nothing else.
    written: std::sync::Mutex<Vec<url::Url>>,
}

impl Setup {
    async fn start() -> Self {
        let a = serve(reporter("A")).await;
        let b = serve(reporter("B")).await;
        let directory = serve(reporter("D")).await;
        let a_localhost = format!("http://localhost:{}", Self::port(&a));
        let judged = |prefix: &str, origin: &String, target_path: &str, relays| Judged {
            prefix: prefix.to_string(),
            origin: origin.clone(),
            target_path: target_path.to_string(),
            relays,
            created: false,
        };
        // The directory is in the group `Team`, code `team1`. `team1`, outside any group and named like that code,
        // is tried before `orders` and takes `/team1/orders/hidden/…` from it: a configuration edited by hand, which
        // the API would refuse. `ruled` is mocked, `outsider` in another group, `loose` in none: the relay never sends
        // the application to them, though their targets name backend A.
        let services = vec![
            judged("/team1/directory", &directory, "", true),
            judged("/team1", &a, "/shadow", false),
            judged("/team1/orders", &a, "/soap/Orders", true),
            judged("/team1/stock", &a_localhost, "/v1/", true),
            judged("/team1/narrow", &a, "/narrow", true),
            judged("/team1/whole", &b, "", true),
            judged("/team1/ruled", &a, "/rules", false),
            judged("/other/outsider", &a, "/outside", false),
            judged("/loose", &a, "/loose", false),
        ];
        let mock_rule = serde_json::json!({
            "name": "mocked", "method": "GET", "sub_path": null, "action": "mock", "script": null,
            "conditions": {"all_of": [], "any_of": []},
            "response": {"status": 200, "headers": [], "body": [{"type": "Literal", "value": "mocked"}]}
        });
        let service = |name: &str, group: Option<&str>, listen: &str, at: usize, mocked: bool| {
            let s = &services[at];
            serde_json::json!({
                "name": name, "listen_path": listen, "real_target_url": format!("{}{}", s.origin, s.target_path),
                "is_mocked": mocked, "rewrite_directory_urls": false, "group_name": group, "wsdl_mode": "auto",
                "rules": if mocked { vec![mock_rule.clone()] } else { vec![] }
            })
        };
        let config = serde_json::from_value(serde_json::json!({
            "services": [
                service("directory", Some("Team"), "", 0, false),
                service("team1", None, "orders/hidden", 1, false),
                service("orders", Some("Team"), "", 2, false),
                service("stock", Some("Team"), "/*", 3, false),
                service("narrow", Some("Team"), "/only", 4, false),
                service("whole", Some("Team"), "", 5, false),
                service("ruled", Some("Team"), "", 6, true),
                service("outsider", Some("Other"), "", 7, false),
                service("loose", None, "", 8, false),
            ],
            "groups": [{"name": "Team", "code": "team1"}, {"name": "Other", "code": "other"}]
        }))
        .unwrap();
        let data_dir = temp_data_dir("relay-judge");
        let state = test_state(&data_dir, config, auth_disabled()).await;
        state
            .observation
            .toggle
            .enable(Some("Team"), "directory", ObservationMode::Automatic);
        let observation = state.observation.clone();
        let store = state.store.clone();
        let mimicway = serve(crate::server::build_router(state, &data_dir)).await;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .unwrap();
        Self {
            client,
            services,
            a,
            b,
            directory,
            mimicway,
            observation,
            store,
            written: Default::default(),
        }
    }

    fn remember(&self, named: &Named) {
        if let Ok(mut url) = url::Url::parse(&self.address(named)) {
            url.set_query(None);
            url.set_fragment(None);
            self.written.lock().unwrap().push(url);
        }
    }

    /// The services the relay of the directory may send the application to now, created ones included: those in proxy
    /// mode of the group `Team` (code `team1`), read from the configuration as the API would give it.
    async fn relays(&self) -> Vec<Judged> {
        let config = self.store.snapshot().await;
        config
            .services
            .iter()
            .filter(|s| s.group_name.as_deref() == Some("Team") && !s.is_mocked)
            .map(|s| {
                let target = &s.real_target_url;
                let authority_end = target[target.find("://").unwrap() + 3..]
                    .find('/')
                    .map_or(target.len(), |i| i + target.find("://").unwrap() + 3);
                Judged {
                    prefix: format!("/team1/{}", s.name),
                    origin: target[..authority_end].to_string(),
                    target_path: target[authority_end..].to_string(),
                    relays: true,
                    created: s.automatic.is_some(),
                }
            })
            .collect()
    }

    fn port(base: &str) -> &str {
        base.rsplit(':').next().unwrap()
    }

    fn origin(&self, named: &Named) -> String {
        match named.origin {
            Origin::A => self.a.clone(),
            Origin::ALocalhost => format!("http://localhost:{}", Self::port(&self.a)),
            Origin::ALoud => format!("HTTP://LOCALHOST:{}", Self::port(&self.a)),
            Origin::AHttps => self.a.replacen("http://", "https://", 1),
            Origin::B => self.b.clone(),
            Origin::BDecimal => format!("http://2130706433:{}", Self::port(&self.b)),
            Origin::Directory => self.directory.clone(),
            Origin::Elsewhere => "http://elsewhere.invalid".to_string(),
            Origin::Mimicway => self.mimicway.clone(),
        }
    }

    fn address(&self, named: &Named) -> String {
        let origin = self.origin(named);
        let origin = if named.credentials {
            origin.replacen("://", "://user:pw@", 1)
        } else {
            origin
        };
        format!("{origin}{}", named.path)
    }

    /// What the server behind an address reports when asked; `None` for no server.
    async fn ask(&self, address: &str) -> Option<String> {
        let resp = self.client.get(address).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.text().await.ok()
    }

    /// Every address in Mimicway that a relay of a service the directory may send to could build towards `named`:
    /// each such service's path, then what follows its target in the address, with and without the target's trailing
    /// slash.
    fn ways_in(&self, named: &Named, relays: &[Judged]) -> Vec<String> {
        let Ok(url) = url::Url::parse(&self.address(named)) else {
            return Vec::new();
        };
        let mut ways = Vec::new();
        for s in relays.iter().filter(|s| s.relays) {
            if url::Url::parse(&s.origin).unwrap().origin() != url.origin() {
                continue;
            }
            for start in [s.target_path.as_str(), s.target_path.trim_end_matches('/')] {
                if let Some(rest) = named.path.strip_prefix(start) {
                    ways.push(format!("{}{}{rest}", self.mimicway, s.prefix));
                }
            }
        }
        ways
    }

    async fn check(&self, parts: &[Part], location: &Named) -> Result<(), TestCaseError> {
        let mut body = String::from("<lookup>");
        for (i, part) in parts.iter().enumerate() {
            match part {
                Part::Address(named) => body.push_str(&format!(
                    "<a i=\"{i}\">{}{}</a>",
                    self.address(named),
                    named.punctuation
                )),
                Part::Namespace(named) => body.push_str(&format!(
                    "<a i=\"{i}\"><n xmlns:o=\"{}\"/></a>",
                    self.address(named)
                )),
            }
        }
        body.push_str("</lookup>");
        // A header holds visible ASCII only.
        let location = Named {
            path: location.path.replace('\u{e9}', "%C3%A9"),
            ..location.clone()
        };
        let resp = self
            .client
            .post(format!("{}/team1/directory/lookup", self.mimicway))
            .header("x-type", "text/xml; charset=utf-8")
            .header("x-location", self.address(&location))
            .body(body.clone())
            .send()
            .await
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        let location_got = resp
            .headers()
            .get("location")
            .map(|v| v.to_str().unwrap().to_string());
        let length = resp.headers().get("content-length").cloned();
        let got = resp.text().await.unwrap();
        prop_assert_eq!(
            length.map(|l| l.to_str().unwrap().to_string()),
            Some(got.len().to_string())
        );
        // Read before the requests that judge the addresses, some of which go through the directory again.
        let kept = self.observation.store.calls(Some("Team"), "directory");
        let detail = self
            .observation
            .store
            .call(Some("Team"), "directory", kept[0].id)
            .unwrap();
        let response = detail.response.unwrap();
        for part in parts {
            if let Part::Address(named) = part {
                self.remember(named);
            }
        }
        self.remember(&location);
        let relays = self.relays().await;
        for created in relays.iter().filter(|r| r.created) {
            let target =
                url::Url::parse(&format!("{}{}", created.origin, created.target_path)).unwrap();
            prop_assert!(
                self.written.lock().unwrap().contains(&target),
                "{} was created for {target}, which the directory never wrote",
                created.prefix
            );
        }
        prop_assert!(
            self.services.iter().filter(|s| s.relays).all(|s| relays
                .iter()
                .any(|r| r.prefix == s.prefix
                    && r.origin == s.origin
                    && r.target_path == s.target_path)),
            "the services of the test are read back from the configuration"
        );

        let mut replaced = 0;
        for (i, part) in parts.iter().enumerate() {
            let open = format!("<a i=\"{i}\">");
            let start = got.find(&open).unwrap() + open.len();
            let element = &got[start..start + got[start..].find("</a>").unwrap()];
            match part {
                Part::Namespace(named) => {
                    let sent = format!("<n xmlns:o=\"{}\"/>", self.address(named));
                    prop_assert_eq!(element, sent.as_str(), "a namespace is never replaced");
                }
                Part::Address(named) => {
                    prop_assert!(element.ends_with(named.punctuation), "punctuation kept");
                    let address = &element[..element.len() - named.punctuation.len()];
                    replaced += self.judge(named, address, &relays).await?;
                }
            }
        }
        match location_got {
            Some(value) => replaced += self.judge(&location, &value, &relays).await?,
            None => prop_assert!(false, "Location lost"),
        }

        // Observation keeps the directory's own body, and says what the relay replaced.
        prop_assert_eq!(response.body.text, body);
        prop_assert_eq!(
            response.rewrite,
            Some(Rewrite {
                replaced,
                left_as_relayed: None
            })
        );
        Ok(())
    }

    /// Judges one address the backend wrote against what reached the application; returns 1 when it was replaced.
    async fn judge(
        &self,
        named: &Named,
        got: &str,
        relays: &[Judged],
    ) -> Result<usize, TestCaseError> {
        let sent = self.address(named);
        if got == sent {
            if named.never_replaced() {
                return Ok(0);
            }
            // No server answers it (no such host, `https`, or a path of Mimicway that no service serves): nothing
            // reaches it.
            let Some(direct) = self.ask(&sent).await else {
                return Ok(0);
            };
            let direct = Some(direct);
            for way in self.ways_in(named, relays) {
                prop_assert_ne!(
                    self.ask(&way).await,
                    direct.clone(),
                    "{} is left as written, though {} reaches it",
                    sent,
                    way
                );
            }
            return Ok(0);
        }
        prop_assert!(
            !named.never_replaced(),
            "{sent} is never replaced, got {got}"
        );
        let to_a_relay = relays.iter().filter(|s| s.relays).find(|s| {
            got.strip_prefix(&format!("{}{}", self.mimicway, s.prefix))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
        });
        prop_assert!(
            to_a_relay.is_some(),
            "{sent} replaced by {got}, not a service of the group in proxy mode"
        );
        let direct = self.ask(&sent).await;
        prop_assert!(
            direct.is_some() || to_a_relay.is_some_and(|s| s.created),
            "{sent}: no answer from its own server"
        );
        prop_assert_eq!(
            self.ask(got).await,
            direct,
            "{} replaced by {}, which does not reach it",
            sent,
            got
        );
        Ok(1)
    }
}

#[test]
fn each_address_a_service_reaches_is_replaced_by_one_that_reaches_it_through_mimicway() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let setup = rt.block_on(Setup::start());
    let strategy = (prop::collection::vec(arb_part(), 0..8), arb_named());
    let result = TestRunner::new(crate::test_seed::config(CASES, SEED))
        .run(&strategy, |(parts, location)| {
            rt.block_on(setup.check(&parts, &location))
        });
    if let Err(e) = result {
        panic!("{e}");
    }
    // The cases name more addresses than the bound, and every one reachable by a service of its own got one: the
    // created services were judged with the others.
    let created = rt
        .block_on(setup.relays())
        .iter()
        .filter(|s| s.created)
        .count();
    assert_eq!(
        created,
        crate::server::automatic::MAX_SERVICES_PER_OBSERVATION
    );
}

// The conditions on the body, one by one, on the function the relay calls: each holds the body as it came, says why,
// and still rewrites the address headers.

fn covers() -> Covers {
    let config: crate::models::MockConfig = serde_json::from_value(serde_json::json!({
        "services": [{ "name": "orders", "listen_path": "", "real_target_url": "http://orders.internal:8080/ws",
            "is_mocked": false, "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto",
            "rules": [] }],
        "groups": [],
    }))
    .unwrap();
    Covers::from_config(&config)
}

fn own() -> OwnBase {
    OwnBase("http://mimic.test:7342".into())
}

const BODY: &str = "<url>http://orders.internal:8080/ws/Get</url>";
const REWRITTEN: &str = "<url>http://mimic.test:7342/orders/Get</url>";

fn head(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        headers.append(
            axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_str(value).unwrap(),
        );
    }
    headers
}

fn rewrite(
    status: u16,
    pairs: &[(&str, &str)],
    body: &[u8],
) -> (Option<String>, Rewrite, HeaderMap) {
    let mut headers = head(pairs);
    let (new_body, rewrite) = rewrite_response(
        StatusCode::from_u16(status).unwrap(),
        &mut headers,
        Some(body),
        &covers(),
        Some(&own()),
        1024,
    );
    (
        new_body.map(|b| String::from_utf8(b).unwrap()),
        rewrite,
        headers,
    )
}

#[test]
fn a_text_body_is_rewritten_with_its_length_and_its_address_headers() {
    let (body, rewrite, headers) = rewrite(
        302,
        &[
            ("content-type", "application/soap+xml; charset=utf-8"),
            ("content-length", "45"),
            ("location", "http://orders.internal:8080/ws/Next?x=1"),
            ("etag", "\"v1\""),
            ("last-modified", "Sun, 01 Nov 2026 00:00:00 GMT"),
            ("cache-control", "max-age=3600"),
            ("cache-control", "public"),
            ("vary", "accept"),
        ],
        BODY.as_bytes(),
    );
    assert_eq!(body.as_deref(), Some(REWRITTEN));
    assert_eq!(
        rewrite,
        Rewrite {
            replaced: 2,
            left_as_relayed: None
        }
    );
    assert_eq!(headers["content-length"], REWRITTEN.len().to_string());
    assert_eq!(
        headers["location"],
        "http://mimic.test:7342/orders/Next?x=1"
    );
    // No cache keeps Mimicway's addresses once automatic mode stops, nor revalidates them against the backend's.
    assert_eq!(headers.get("etag"), None);
    assert_eq!(headers.get("last-modified"), None);
    let cache: Vec<_> = headers.get_all("cache-control").iter().collect();
    assert_eq!(cache, ["no-store"]);
    assert_eq!(headers["vary"], "accept");
}

#[test]
fn a_response_whose_headers_alone_were_rewritten_is_not_stored_either() {
    let (body, rewrite, headers) = rewrite(
        301,
        &[
            ("location", "http://orders.internal:8080/ws/Next"),
            ("cache-control", "max-age=31536000"),
            ("etag", "\"v1\""),
        ],
        b"moved",
    );
    assert_eq!(body, None);
    assert_eq!(rewrite.replaced, 1);
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(headers.get("etag"), None);
}

#[test]
fn a_response_with_nothing_to_replace_keeps_every_header_as_it_came() {
    let pairs = [
        ("content-type", "text/xml"),
        ("content-length", "39"),
        ("location", "http://elsewhere.test/ws/Get"),
    ];
    let (body, rewrite, headers) = rewrite(200, &pairs, b"<url>http://elsewhere.test/ws/Get</url>");
    assert_eq!(body, None);
    assert_eq!(rewrite, Rewrite::default());
    assert_eq!(headers, head(&pairs));
}

#[test]
fn each_body_that_cannot_be_rewritten_safely_is_left_as_it_came_and_says_why() {
    let signed = format!(
        "<e xmlns:ds=\"{XML_SIGNATURE_NAMESPACE}\"><url>http://orders.internal:8080/ws/Get</url></e>"
    );
    let many = "http://orders.internal:8080/ws/a ".repeat(MAX_RELAY_ADDRESSES + 1);
    /// What the case is, its status, its headers, its body, the reason expected.
    type Case<'a> = (
        &'a str,
        u16,
        Vec<(&'a str, &'a str)>,
        Vec<u8>,
        LeftAsRelayed,
    );
    let cases: Vec<Case> = vec![
        (
            "gzip",
            200,
            vec![("content-encoding", "gzip")],
            BODY.into(),
            LeftAsRelayed::Compressed,
        ),
        (
            "two encodings",
            200,
            vec![("content-encoding", "identity"), ("content-encoding", "br")],
            BODY.into(),
            LeftAsRelayed::Compressed,
        ),
        (
            "an image",
            200,
            vec![("content-type", "image/png")],
            BODY.into(),
            LeftAsRelayed::NotText,
        ),
        (
            "an archive",
            200,
            vec![("content-type", "application/octet-stream")],
            BODY.into(),
            LeftAsRelayed::NotText,
        ),
        (
            "not UTF-8",
            200,
            vec![("content-type", "text/xml")],
            [BODY.as_bytes(), b"\xff"].concat(),
            LeftAsRelayed::NotUtf8,
        ),
        ("206", 206, vec![], BODY.into(), LeftAsRelayed::Partial),
        (
            "a range",
            200,
            vec![("content-range", "bytes 0-44/90")],
            BODY.into(),
            LeftAsRelayed::Partial,
        ),
        (
            "a digest",
            200,
            vec![("content-digest", "sha-256=:x:")],
            BODY.into(),
            LeftAsRelayed::Signed,
        ),
        (
            "an MD5",
            200,
            vec![("content-md5", "x")],
            BODY.into(),
            LeftAsRelayed::Signed,
        ),
        (
            "an XML signature",
            200,
            vec![("content-type", "text/xml")],
            signed.into_bytes(),
            LeftAsRelayed::Signed,
        ),
        (
            "too many addresses",
            200,
            vec![],
            many.into_bytes(),
            LeftAsRelayed::TooManyAddresses,
        ),
    ];
    for (what, status, pairs, body, reason) in cases {
        let mut pairs = pairs;
        pairs.push(("location", "http://orders.internal:8080/ws/Next"));
        let (new_body, rewrite, headers) = rewrite(status, &pairs, &body);
        assert_eq!(new_body, None, "{what}");
        assert_eq!(
            rewrite,
            Rewrite {
                replaced: 1,
                left_as_relayed: Some(reason)
            },
            "{what}"
        );
        assert_eq!(
            headers["location"], "http://mimic.test:7342/orders/Next",
            "{what}"
        );
    }
}

#[test]
fn a_body_is_rewritten_up_to_its_bound_and_not_past_it() {
    let one = "http://orders.internal:8080/ws/a ";
    let grown = "http://mimic.test:7342/orders/a ";
    assert!(
        grown.len() <= one.len(),
        "the case below assumes a replacement no longer"
    );
    let body = one.repeat(10);
    let mut headers = HeaderMap::new();
    let at = |max| {
        rewrite_response(
            StatusCode::OK,
            &mut headers.clone(),
            Some(body.as_bytes()),
            &covers(),
            Some(&own()),
            max,
        )
    };
    assert!(
        at(grown.len() * 10).0.is_some(),
        "the rewritten body fits its bound exactly"
    );
    assert_eq!(
        at(grown.len() * 10 - 1).1.left_as_relayed,
        Some(LeftAsRelayed::TooLarge),
        "one byte past it"
    );
    let long = OwnBase(format!("http://{}", "m".repeat(200)));
    let (new_body, rewrite) = rewrite_response(
        StatusCode::OK,
        &mut headers,
        Some(body.as_bytes()),
        &covers(),
        Some(&long),
        body.len() + 10,
    );
    assert_eq!(new_body, None);
    assert_eq!(rewrite.left_as_relayed, Some(LeftAsRelayed::TooLarge));
}

#[test]
fn without_a_host_nothing_is_replaced_headers_included() {
    let mut headers = head(&[("location", "http://orders.internal:8080/ws/Next")]);
    let (body, rewrite) = rewrite_response(
        StatusCode::OK,
        &mut headers,
        Some(BODY.as_bytes()),
        &covers(),
        None,
        1024,
    );
    assert_eq!(body, None);
    assert_eq!(rewrite.left_as_relayed, Some(LeftAsRelayed::NoHost));
    assert_eq!(headers["location"], "http://orders.internal:8080/ws/Next");
}

#[test]
fn a_body_the_relay_did_not_capture_keeps_its_bytes_and_its_headers_are_still_rewritten() {
    let mut headers = head(&[("location", "http://orders.internal:8080/ws/Next")]);
    let (body, rewrite) = rewrite_response(
        StatusCode::OK,
        &mut headers,
        None,
        &covers(),
        Some(&own()),
        1024,
    );
    assert_eq!(body, None);
    assert_eq!(
        rewrite,
        Rewrite {
            replaced: 1,
            left_as_relayed: None
        }
    );
    assert_eq!(headers["location"], "http://mimic.test:7342/orders/Next");
}

#[test]
fn mimicways_address_is_the_host_of_the_request_as_the_url_parser_writes_it_or_none() {
    let of = |pairs: &[(&str, &str)]| OwnBase::of_request(&head(pairs)).map(|o| o.0);
    assert_eq!(
        of(&[("host", "Mimic.Test:7342")]).as_deref(),
        Some("http://mimic.test:7342")
    );
    assert_eq!(
        of(&[("host", "mimic.test:80")]).as_deref(),
        Some("http://mimic.test")
    );
    assert_eq!(
        of(&[("host", "mimic.test:443"), ("x-forwarded-proto", "HTTPS")]).as_deref(),
        Some("https://mimic.test")
    );
    assert_eq!(
        of(&[("host", "mimic.test"), ("x-forwarded-proto", "ftp")]).as_deref(),
        Some("http://mimic.test")
    );
    assert_eq!(
        of(&[("host", "[::1]:7342")]).as_deref(),
        Some("http://[::1]:7342")
    );
    assert_eq!(
        of(&[("host", "mimic_server.internal-net:7342")]).as_deref(),
        Some("http://mimic_server.internal-net:7342"),
        "a container's name"
    );
    assert_eq!(
        of(&[("host", "XN--T-9FAB.test")]).as_deref(),
        Some("http://xn--t-9fab.test"),
        "an international name, as a client sends it"
    );
    assert_eq!(
        of(&[("host", "2130706433:7342")]).as_deref(),
        Some("http://127.0.0.1:7342")
    );
    for refused in [
        "",
        "user@mimic.test",
        "mimic.test/path",
        "mimic.test?q",
        "mimic.test#f",
        "mimic.test\\x",
        "mimic.test:99999",
        "mimic test",
        "\"><x",
        // Characters the URL parser keeps in a host name, which would end a JSON string or an XML attribute, or
        // start a new item, where the address is written.
        "a\"b",
        "a'b",
        "a`b",
        "a{b}",
        "a;b",
        "a,b",
        "a=b",
        "a(b)",
        "a&b",
        "a$b",
        "a!b",
        "a*b",
        "a+b",
        "a~b",
    ] {
        assert_eq!(of(&[("host", refused)]), None, "{refused:?}");
    }
    assert_eq!(of(&[]), None);
    let longest = format!("{}.test", "a".repeat(MAX_AUTHORITY - 5));
    assert!(of(&[("host", &longest)]).is_some());
    assert_eq!(of(&[("host", &format!("a{longest}"))]), None);
}

#[test]
fn a_service_whose_path_holds_other_characters_keeps_its_addresses_as_written() {
    let config: crate::models::MockConfig = serde_json::from_value(serde_json::json!({
        "services": [{ "name": "or\"ders", "listen_path": "", "real_target_url": "http://orders.internal:8080/ws",
            "is_mocked": false, "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto",
            "rules": [] }],
        "groups": [],
    }))
    .unwrap();
    let mut headers = HeaderMap::new();
    let (body, rewrite) = rewrite_response(
        StatusCode::OK,
        &mut headers,
        Some(BODY.as_bytes()),
        &Covers::from_config(&config),
        Some(&own()),
        1024,
    );
    assert!(safe_prefix("/team1/or-d_ers2"));
    assert_eq!((body, rewrite), (None, Rewrite::default()));
}

#[test]
fn the_media_types_read_are_text_xml_and_json() {
    let read = |t: &str| is_text(Some(&HeaderValue::from_str(t).unwrap()));
    for t in [
        "text/plain",
        "TEXT/HTML; charset=x",
        "application/xml",
        "application/soap+xml",
        "application/json",
        "application/hal+json",
        "text/xml;charset=utf-8",
    ] {
        assert!(read(t), "{t}");
    }
    for t in [
        "image/svg",
        "application/octet-stream",
        "multipart/related; type=\"application/xop+xml\"",
        "xml",
        "application/xmlx",
        "application/jsonp",
    ] {
        assert!(!read(t), "{t}");
    }
    assert!(is_text(None));
    assert!(!is_text(Some(
        &HeaderValue::from_bytes(b"text/\xff").unwrap()
    )));
}

#[test]
fn an_address_longer_than_its_bound_is_left_as_written_unread() {
    let base = "http://orders.internal:8080/ws/";
    let at_bound = format!("{base}{}", "a".repeat(MAX_RELAY_ADDRESS_LEN - base.len()));
    let past = format!("{at_bound}a");
    let mut headers = HeaderMap::new();
    let mut rewrite_of = |body: &str| {
        rewrite_response(
            StatusCode::OK,
            &mut headers,
            Some(body.as_bytes()),
            &covers(),
            Some(&own()),
            1 << 20,
        )
    };
    let (body, rewrite) = rewrite_of(&format!("<u>{at_bound}</u>"));
    assert_eq!(rewrite.replaced, 1);
    assert!(
        body.unwrap()
            .starts_with(b"<u>http://mimic.test:7342/orders/aaa")
    );
    assert_eq!(
        rewrite_of(&format!("<u>{past}</u>")),
        (None, Rewrite::default())
    );
    // A run of address characters as long as the body is one address, left unread: no other address is found in it.
    let run = format!("<u>{}{base}x</u>", "http://x".repeat(MAX_RELAY_ADDRESS_LEN));
    assert_eq!(rewrite_of(&run), (None, Rewrite::default()));
}

#[test]
fn the_addresses_of_one_response_are_bounded_headers_first_then_body() {
    let one = "<http://orders.internal:8080/ws/a>";
    let link = |n: usize| vec![one; n].join(", ");
    let body_of = |n: usize| "<u>http://orders.internal:8080/ws/b</u>".repeat(n);
    let run = |links: usize, bodies: usize| {
        let mut headers = head(&[("link", &link(links))]);
        let before = headers.clone();
        let (body, rewrite) = rewrite_response(
            StatusCode::OK,
            &mut headers,
            Some(body_of(bodies).as_bytes()),
            &covers(),
            Some(&own()),
            usize::MAX,
        );
        (body.is_some(), rewrite, headers != before)
    };
    assert_eq!(
        run(MAX_RELAY_ADDRESSES + 1, 0),
        (
            false,
            Rewrite {
                replaced: 0,
                left_as_relayed: Some(LeftAsRelayed::TooManyAddresses)
            },
            false
        ),
        "headers past the bound: nothing is rewritten"
    );
    assert_eq!(
        run(600, 400),
        (
            true,
            Rewrite {
                replaced: 1000,
                left_as_relayed: None
            },
            true
        ),
        "a thousand together"
    );
    assert_eq!(
        run(600, 401),
        (
            false,
            Rewrite {
                replaced: 600,
                left_as_relayed: Some(LeftAsRelayed::TooManyAddresses)
            },
            true
        ),
        "the body gets what the headers left"
    );
}
