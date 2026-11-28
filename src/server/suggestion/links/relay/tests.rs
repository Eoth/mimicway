// The judge of the relay in automatic mode: real servers on this machine, a directory and two backends, and Mimicway's
// real router in front, so that the verdict comes from the interception and the relay, not from the code that
// rewrites. The directory answers with a generated body whose parts are known in advance (an element per address,
// found back by its index, never by the scanner under test) and an address in `Location`. Then, for each address the
// backend wrote:
// - replaced: the new text starts with Mimicway's address, and a request to it, through Mimicway, reaches the very
//   server, path and query that a request to the address itself reaches;
// - left as written: no address in Mimicway reaches it. Every way a service could reach it is tried, each service's
//   path followed by what comes after its target in the address, with and without the target's trailing slash, which
//   is all that a relay can build (`target_url`). The exceptions are the decision's own: an address with a user name or
//   password, an XML namespace, and an address with a `.` or `..` segment.
// Observation must keep the directory's own body, and say how many addresses were replaced.
//
// What it does not see: the conditions on the body that are not about addresses (compression, media type, signature,
// size, encoding), judged one by one below; a backend that answers in another way than with what it received; HTTP/2
// and TLS; a `Host` other than the address the test reached Mimicway at.
use super::*;
use crate::server::observation::{ObservationMode, ObservationState};
use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};
use axum::body::Body;
use axum::http::{Request, Response};
use proptest::prelude::*;
use proptest::test_runner::{TestCaseError, TestRunner};

const SEED: u64 = 0x7265_6c61_795f_6175;
const CASES: u32 = 128;

/// A server that reports what it received: its name, then the path and query (`B /x?q=1`). The directory, asked by
/// `POST`, answers with the body it was sent, in the media type of `x-type` and with the `Location` of `x-location`.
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
        Response::builder()
            .status(200)
            .header("content-type", "text/plain")
            .body(Body::from(format!("{name} {}", parts.uri)))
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
    path: String,
    /// After the address, inside its element: punctuation that ends a sentence, never part of the address.
    punctuation: &'static str,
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
        1 => Just(Origin::B),
        1 => Just(Origin::BDecimal),
        1 => Just(Origin::Directory),
        1 => Just(Origin::Elsewhere),
        1 => Just(Origin::Mimicway),
    ];
    // The targets of the services, and paths beside them: one segment more or less, a slash more or less, the part of
    // a target that another service takes.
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
        "/other",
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
    )
        .prop_map(
            |(origin, credentials, start, segments, slash, query, fragment, punctuation)| {
                let mut path = start.to_string();
                let last_is_dots = segments.last().is_some_and(|s| matches!(*s, "." | ".."));
                for s in segments {
                    path.push('/');
                    path.push_str(s);
                }
                // An address that ends with a dot ends a sentence there: the dot is not part of it.
                if slash || last_is_dots {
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

struct Setup {
    client: reqwest::Client,
    /// Each service with a target: its path in Mimicway and its target.
    services: Vec<(String, String)>,
    a: String,
    b: String,
    directory: String,
    mimicway: String,
    observation: ObservationState,
}

impl Setup {
    async fn start() -> Self {
        let a = serve(reporter("A")).await;
        let b = serve(reporter("B")).await;
        let directory = serve(reporter("D")).await;
        let a_port = a.rsplit(':').next().unwrap().to_string();
        let proxy_rule = serde_json::json!({
            "name": "relay", "method": "GET", "sub_path": null, "action": "proxy", "script": null,
            "conditions": {"all_of": [], "any_of": []}, "response": {"status": 200, "headers": [], "body": []}
        });
        let service = |name: &str,
                       group: Option<&str>,
                       listen: &str,
                       target: String,
                       mocked: bool| {
            serde_json::json!({
                "name": name, "listen_path": listen, "real_target_url": target, "is_mocked": mocked,
                "rewrite_directory_urls": false, "group_name": group, "wsdl_mode": "auto",
                "rules": if mocked { vec![proxy_rule.clone()] } else { vec![] }
            })
        };
        // `team1`, named like the group's code and tried before `orders`, takes `/team1/orders/hidden/…` from it: a
        // configuration edited by hand, which the API would refuse, where an address `orders` covers is routed
        // elsewhere.
        let services = vec![
            ("/directory".to_string(), directory.clone()),
            ("/team1".to_string(), format!("{a}/shadow")),
            ("/team1/orders".to_string(), format!("{a}/soap/Orders")),
            (
                "/stock".to_string(),
                format!("http://localhost:{a_port}/v1/"),
            ),
            ("/narrow".to_string(), format!("{a}/narrow")),
            ("/whole".to_string(), b.clone()),
            ("/ruled".to_string(), format!("{a}/rules")),
        ];
        let config = serde_json::from_value(serde_json::json!({
            "services": [
                service("directory", None, "", services[0].1.clone(), false),
                service("team1", None, "orders/hidden", services[1].1.clone(), false),
                service("orders", Some("Team"), "", services[2].1.clone(), false),
                service("stock", None, "/*", services[3].1.clone(), false),
                service("narrow", None, "/only", services[4].1.clone(), false),
                service("whole", None, "", services[5].1.clone(), false),
                service("ruled", None, "", services[6].1.clone(), true),
            ],
            "groups": [{"name": "Team", "code": "team1"}]
        }))
        .unwrap();
        let data_dir = temp_data_dir("relay-judge");
        let state = test_state(&data_dir, config, auth_disabled()).await;
        state
            .observation
            .toggle
            .enable(None, "directory", ObservationMode::Automatic);
        let observation = state.observation.clone();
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
        }
    }

    fn port(base: &str) -> &str {
        base.rsplit(':').next().unwrap()
    }

    fn address(&self, named: &Named) -> String {
        let origin = match named.origin {
            Origin::A => self.a.clone(),
            Origin::ALocalhost => format!("http://localhost:{}", Self::port(&self.a)),
            Origin::ALoud => format!("HTTP://LOCALHOST:{}", Self::port(&self.a)),
            Origin::B => self.b.clone(),
            Origin::BDecimal => format!("http://2130706433:{}", Self::port(&self.b)),
            Origin::Directory => self.directory.clone(),
            Origin::Elsewhere => "http://elsewhere.invalid".to_string(),
            Origin::Mimicway => self.mimicway.clone(),
        };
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

    /// Every address in Mimicway that a relay could build towards `address`: each service's path, then what follows
    /// its target in the address, with and without the target's trailing slash.
    fn ways_in(&self, address: &str) -> Vec<String> {
        let mut ways = Vec::new();
        let Ok(url) = url::Url::parse(address) else {
            return ways;
        };
        let written = super::super::after_authority(address);
        for (prefix, target) in &self.services {
            if url::Url::parse(target).unwrap().origin() != url.origin() {
                continue;
            }
            let target_path = super::super::after_authority(target);
            for start in [target_path, target_path.trim_end_matches('/')] {
                if let Some(rest) = written.strip_prefix(start) {
                    ways.push(format!("{}{prefix}{rest}", self.mimicway));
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
        let location_sent = self.address(location).replace('\u{e9}', "%C3%A9");
        let resp = self
            .client
            .post(format!("{}/directory/lookup", self.mimicway))
            .header("x-type", "text/xml; charset=utf-8")
            .header("x-location", &location_sent)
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
        let kept = self.observation.store.calls(None, "directory");
        let detail = self
            .observation
            .store
            .call(None, "directory", kept[0].id)
            .unwrap();
        let response = detail.response.unwrap();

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
                    let address = element.strip_suffix(named.punctuation).unwrap_or(element);
                    prop_assert!(element.ends_with(named.punctuation), "punctuation kept");
                    replaced += self.judge(named, address).await?;
                }
            }
        }
        let location_named = Named {
            path: location.path.replace('\u{e9}', "%C3%A9"),
            ..location.clone()
        };
        match location_got {
            Some(value) => replaced += self.judge(&location_named, &value).await?,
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
    async fn judge(&self, named: &Named, got: &str) -> Result<usize, TestCaseError> {
        let sent = self.address(named);
        let exempt = named.credentials
            || crate::server::validation::has_dot_segment(
                named.path.split(['?', '#']).next().unwrap(),
            );
        if got == sent {
            if exempt {
                return Ok(0);
            }
            // No server answers it (no such host, or a path of Mimicway that no service serves): nothing reaches it.
            let Some(direct) = self.ask(&sent).await else {
                return Ok(0);
            };
            let direct = Some(direct);
            for way in self.ways_in(&sent) {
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
        prop_assert!(!exempt, "{sent} is never replaced, got {got}");
        prop_assert!(
            got.starts_with(&format!("{}/", self.mimicway)),
            "{sent} replaced by {got}, outside Mimicway"
        );
        let direct = self.ask(&sent).await;
        prop_assert!(direct.is_some(), "{sent}: no answer from its own server");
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
    assert_eq!(headers["etag"], "\"v1\"");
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
