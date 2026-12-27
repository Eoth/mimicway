use super::*;
use crate::auth::keycloak::KeycloakClient;
use crate::auth::test_realm::{FakeRealm, PASSWORD};
use crate::models::MockConfig;
use crate::server::limits::Limits;
use crate::server::test_support::{auth_disabled, mock_service, temp_data_dir, test_state};
use proptest::prelude::*;
use reqwest::header::RETRY_AFTER;
use serde_json::json;

fn address(text: &str) -> Client {
    Client::Address(text.parse().unwrap())
}

/// The bucket the limit stands for, in whole numbers: it holds a minute of calls, counted in shares of a nanosecond,
/// and fills as time passes.
struct Bucket {
    held: u128,
    last: u128,
}

impl Bucket {
    fn take(&mut self, share: u128, size: u128, now: u128) -> bool {
        self.held = (self.held + now - self.last).min(size);
        self.last = now;
        let taken = self.held >= share;
        if taken {
            self.held -= share;
        }
        taken
    }
}

proptest! {
    #![proptest_config(crate::test_seed::config(512, 0x7261_7465_5f6c_696d))]

    // Two clients whose calls are interleaved are each judged as a bucket of their own judges them, and a refused
    // client that waits what it was told, and no less, gets its call.
    #[test]
    fn a_client_is_judged_as_a_bucket_of_its_own(
        calls in 1u32..40,
        steps in proptest::collection::vec((0usize..2, 0u64..8_000), 1..200),
    ) {
        let rate = Rate::per_minute(calls).unwrap();
        let (share, size) = (rate.share.as_nanos(), MINUTE.as_nanos());
        let clients = [address("192.0.2.1"), Client::User("alice".into())];
        let mut buckets = [Bucket { held: size, last: 0 }, Bucket { held: size, last: 0 }];
        let start = Instant::now();
        let mut elapsed = Duration::ZERO;
        for (who, pause) in steps {
            // Half of the calls follow the one before at once.
            elapsed += Duration::from_millis(pause.saturating_sub(4_000));
            let now = start + elapsed;
            let taken = rate.take(&clients[who], now);
            prop_assert_eq!(taken.is_ok(), buckets[who].take(share, size, elapsed.as_nanos()));
            if let Err(wait) = taken {
                let early = rate.take(&clients[who], now + wait - Duration::from_nanos(1));
                prop_assert_eq!(early, Err(Duration::from_nanos(1)));
                elapsed += wait;
                prop_assert!(rate.take(&clients[who], start + elapsed).is_ok());
                prop_assert!(buckets[who].take(share, size, elapsed.as_nanos()));
            }
        }
    }
}

#[test]
fn a_call_given_back_can_be_taken_again() {
    let rate = Rate::per_minute(2).unwrap();
    let (client, now) = (address("192.0.2.1"), Instant::now());
    for _ in 0..50 {
        rate.take(&client, now).unwrap();
        rate.give_back(&client);
    }
    rate.take(&client, now).unwrap();
    rate.take(&client, now).unwrap();
    assert_eq!(rate.take(&client, now), Err(Duration::from_secs(30)));
    rate.give_back(&address("192.0.2.2"));
    assert_eq!(
        rate.clients(),
        1,
        "nothing to give back to a client never seen"
    );
}

#[test]
fn a_flood_of_clients_stays_bounded_and_does_not_free_the_one_at_its_limit() {
    let rate = Rate::per_minute(10).unwrap();
    let (guesser, now) = (address("192.0.2.1"), Instant::now());
    for _ in 0..10 {
        rate.take(&guesser, now).unwrap();
    }
    for i in 0..3 * MAX_CLIENTS as u32 {
        rate.take(
            &Client::Address(IpAddr::V4((0x0a00_0000 + i).into())),
            now + Duration::from_nanos(i.into()),
        )
        .unwrap();
        assert!(rate.clients() <= MAX_CLIENTS);
    }
    assert!(rate.take(&guesser, now).is_err());
    // Everyone else is whole again a share of the minute later: only what still limits someone is kept.
    let later = now + Duration::from_secs(7);
    for i in 0..MAX_CLIENTS as u32 {
        rate.take(
            &Client::Address(IpAddr::V4((0x0b00_0000 + i).into())),
            later,
        )
        .unwrap();
    }
    assert!(rate.clients() <= MAX_CLIENTS);
}

#[test]
fn past_the_bound_the_clients_that_used_the_least_are_forgotten() {
    let user = |i: usize| Client::User(i.to_string());
    let remembered = |rate: &Rate| {
        let clients = rate.whole_at.lock().unwrap();
        (0..20)
            .filter(|i| clients.contains_key(&user(*i)))
            .collect::<Vec<_>>()
    };
    let start = Instant::now();
    // Client i of the first eight makes i + 1 calls, one share of the minute each.
    let filled = || {
        let rate = Rate::remembering(10, 8).unwrap();
        for i in 0..8 {
            for _ in 0..=i {
                rate.take(&user(i), start).unwrap();
            }
        }
        rate
    };
    // At the bound, a known client makes no one leave.
    let rate = filled();
    rate.take(&user(0), start).unwrap();
    assert_eq!(remembered(&rate), (0..8).collect::<Vec<_>>());
    // A newcomer makes the four that used the least leave.
    let rate = filled();
    rate.take(&user(10), start).unwrap();
    assert_eq!(remembered(&rate), [4, 5, 6, 7, 10]);
    // There is room again: the next ones make no one leave.
    for i in 11..14 {
        rate.take(&user(i), start).unwrap();
    }
    assert_eq!(remembered(&rate), [4, 5, 6, 7, 10, 11, 12, 13]);
    assert_eq!(rate.clients(), 8);
    // Clients whose limit is whole again leave first, one whole at this very instant included; no one else has to.
    let rate = filled();
    rate.take(&user(10), start + rate.share * 5).unwrap();
    assert_eq!(remembered(&rate), [5, 6, 7, 10]);
}

#[test]
fn the_log_names_a_client_by_what_it_is_counted_under() {
    assert_eq!(address("192.0.2.7").to_string(), "192.0.2.7");
    assert_eq!(address("2001:db8::").to_string(), "2001:db8::/64");
    assert_eq!(Client::User("alice".into()).to_string(), "user alice");
    assert_eq!(Client::Unknown.to_string(), "unknown");
}

#[test]
fn the_client_is_the_last_address_a_trusted_proxy_wrote() {
    let proxies = TrustedProxies::parse("10.0.0.0/8, 2001:db8:ffff::/48,,192.0.2.10 ").unwrap();
    // The peer, the X-Forwarded-For headers in their order, the client.
    let cases: &[(&str, &[&str], &str)] = &[
        // A peer that is no trusted proxy speaks for itself, whatever it claims.
        ("203.0.113.7", &[], "203.0.113.7"),
        ("203.0.113.7", &["198.51.100.1"], "203.0.113.7"),
        ("203.0.113.7", &["10.0.0.1"], "203.0.113.7"),
        ("10.0.0.1", &[], "10.0.0.1"),
        ("10.0.0.1", &["198.51.100.1"], "198.51.100.1"),
        ("::ffff:10.0.0.1", &["::ffff:198.51.100.1"], "198.51.100.1"),
        // What the client wrote itself comes first, and is not read.
        ("10.0.0.1", &["1.1.1.1, 198.51.100.1"], "198.51.100.1"),
        ("10.0.0.1", &["1.1.1.1", "198.51.100.1"], "198.51.100.1"),
        ("10.0.0.1", &["10.9.9.9, 198.51.100.1"], "198.51.100.1"),
        // A chain of trusted proxies.
        (
            "10.0.0.1",
            &["198.51.100.1, 192.0.2.10, 10.0.0.2"],
            "198.51.100.1",
        ),
        (
            "10.0.0.1",
            &["198.51.100.1", "192.0.2.10", "10.0.0.2"],
            "198.51.100.1",
        ),
        ("10.0.0.1", &["10.0.0.3, 10.0.0.2"], "10.0.0.3"),
        // An entry that cannot be read leaves the call to the last address known.
        ("10.0.0.1", &["198.51.100.1, unknown"], "10.0.0.1"),
        ("10.0.0.1", &["198.51.100.1, unknown, 10.0.0.2"], "10.0.0.2"),
        ("10.0.0.1", &[""], "10.0.0.1"),
        ("10.0.0.1", &["198.51.100.1,"], "10.0.0.1"),
        // With the port of the connection, as some proxies write it.
        ("10.0.0.1", &["198.51.100.1:51234"], "198.51.100.1"),
        ("10.0.0.1", &["[2001:db8::7]:51234"], "2001:db8::7"),
        ("10.0.0.1", &["[2001:db8::7]"], "2001:db8::7"),
        ("2001:db8:ffff::1", &["2001:db8::7"], "2001:db8::7"),
    ];
    for (peer, forwarded, client) in cases {
        let mut headers = HeaderMap::new();
        for value in *forwarded {
            headers.append("x-forwarded-for", HeaderValue::from_static(value));
        }
        assert_eq!(
            proxies.client(peer.parse().unwrap(), &headers),
            client.parse::<IpAddr>().unwrap(),
            "{peer} {forwarded:?}"
        );
    }
    for refused in ["ingress", "*.example.com", "10.0.0.1/8", "10.0.0.0/33"] {
        assert!(TrustedProxies::parse(refused).is_err(), "{refused}");
    }
}

#[test]
fn a_reverse_proxy_that_nobody_named_is_told_from_the_others() {
    let limits = RateLimits::default().with_proxies("10.0.0.1").unwrap();
    for (peer, forwarded, unnamed) in [
        (Some("192.0.2.1"), true, true),
        (Some("192.0.2.1"), false, false),
        (Some("10.0.0.1"), true, false),
        (Some("::ffff:10.0.0.1"), true, false),
        (None, true, false),
    ] {
        let mut req = Request::new(axum::body::Body::empty());
        if let Some(peer) = peer {
            req.extensions_mut().insert(Peer(peer.parse().unwrap()));
        }
        if forwarded {
            let value = HeaderValue::from_static("198.51.100.1");
            req.headers_mut().insert("x-forwarded-for", value);
        }
        let client = limits.address(&req);
        assert_eq!(
            limits.unnamed_proxy(&client, &req),
            unnamed,
            "{peer:?} {forwarded}"
        );
        assert!(!limits.unnamed_proxy(&Client::User("alice".into()), &req));
    }
}

#[test]
fn an_ipv6_client_counts_by_its_64() {
    let counted = |text: &str| counted_as(text.parse().unwrap()).to_string();
    assert_eq!(counted("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2::");
    assert_eq!(counted("2001:db8:1:2:ffff::"), "2001:db8:1:2::");
    assert_eq!(counted("2001:db8:1:3::"), "2001:db8:1:3::");
    assert_eq!(counted("192.0.2.7"), "192.0.2.7");
}

#[test]
fn the_settings_give_the_limits_and_zero_lifts_them() {
    use crate::settings::vars;
    let described =
        |pairs: &[(&str, &str)]| RateLimits::from_lookup(vars(pairs)).unwrap().describe();
    assert_eq!(
        described(&[]),
        "per client and minute: 10 failed sign-ins, 1200 API calls that change something"
    );
    assert_eq!(
        described(&[
            ("LOGIN_FAILURES_PER_MINUTE", "7"),
            ("API_WRITES_PER_MINUTE", "0")
        ]),
        "per client and minute: 7 failed sign-ins, unlimited API calls that change something"
    );
}

struct App {
    root: String,
    realm: FakeRealm,
    client: reqwest::Client,
}

impl App {
    /// The production router behind `limits::serve`, as `main` runs it, with authentication; tests connect from
    /// 127.0.0.1, which stands for a trusted proxy so that each call can name its client.
    async fn start(rates: RateLimits) -> Self {
        let realm = FakeRealm::start().await;
        let config = realm.auth_config(vec!["root".into(), "alice".into()]);
        let mut state = test_state(&temp_data_dir("rates"), one_service(), config.clone()).await;
        state.keycloak = Some(KeycloakClient::new(config));
        Self {
            root: serve(state, rates.with_proxies("127.0.0.1").unwrap()).await,
            realm,
            client: reqwest::Client::new(),
        }
    }

    async fn login(&self, from: &str, password: &str) -> reqwest::Response {
        self.client
            .post(format!("{}/api/auth/login", self.root))
            .header("x-forwarded-for", from)
            .json(&json!({"username": "alice", "password": password}))
            .send()
            .await
            .unwrap()
    }

    async fn write(&self, from: &str, token: Option<&str>) -> reqwest::Response {
        let request = self
            .client
            .post(format!("{}/api/script/validate", self.root))
            .header("x-forwarded-for", from)
            .json(&json!({"script": "1"}));
        match token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
        .send()
        .await
        .unwrap()
    }
}

fn one_service() -> MockConfig {
    let mut service = mock_service("orders", "ok");
    service.rules[0].method = "POST".into();
    MockConfig {
        services: vec![service],
        groups: vec![],
    }
}

async fn serve(state: crate::server::AppState, rates: RateLimits) -> String {
    let limits = Limits::default().with_rates(rates);
    let app = crate::server::build_router_with(
        state,
        crate::server::ui_files::UiSource::Directory(temp_data_dir("rates-ui")),
        crate::server::browser_guard::BrowserGuard::new(""),
        limits.clone(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        crate::server::limits::serve(listener, app, &limits, std::future::pending()).await
    });
    format!("http://{addr}")
}

fn seconds_to_wait(response: &reqwest::Response) -> u64 {
    response.headers()[RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap()
}

#[tokio::test]
async fn repeated_failed_sign_ins_are_refused_with_the_time_to_wait() {
    let app = App::start(RateLimits::new(3, 0)).await;
    for _ in 0..3 {
        assert_eq!(app.login("198.51.100.1", "wrong").await.status(), 401);
    }
    let refused = app.login("198.51.100.1", "wrong").await;
    assert_eq!(refused.status(), 429);
    let wait = seconds_to_wait(&refused);
    assert!(
        (1..=20).contains(&wait),
        "a third of a minute at most: {wait}"
    );
    let body: serde_json::Value = refused.json().await.unwrap();
    assert_eq!(
        body["error"],
        format!("Too many failed sign-ins: try again in {wait} s.")
    );
    // The right password waits too, or the limit would tell a guesser it found it.
    assert_eq!(app.login("198.51.100.1", PASSWORD).await.status(), 429);
    // What the client writes itself in the header buys it nothing; another client is not concerned.
    let spoofed = app.login("203.0.113.9, 198.51.100.1", "wrong").await;
    assert_eq!(spoofed.status(), 429);
    assert_eq!(app.login("198.51.100.2", PASSWORD).await.status(), 200);
    // Whoever is signed in there goes on working.
    let token = app.realm.token_for("alice");
    let write = app.write("198.51.100.1", Some(&token)).await;
    assert_eq!(write.status(), 200);
}

#[tokio::test]
async fn guesses_sent_together_do_not_slip_past_the_limit() {
    let app = App::start(RateLimits::new(3, 0)).await;
    let answers =
        futures_util::future::join_all((0..30).map(|_| app.login("198.51.100.1", "wrong"))).await;
    let judged = answers.iter().filter(|a| a.status() == 401).count();
    assert_eq!(judged, 3);
    assert!(
        answers
            .iter()
            .all(|a| a.status() == 401 || a.status() == 429)
    );
}

#[tokio::test]
async fn a_sign_in_whose_body_is_awaited_holds_no_place() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let app = App::start(RateLimits::new(1, 0)).await;
    let authority = app.root.strip_prefix("http://").unwrap();
    let mut slow = tokio::net::TcpStream::connect(authority).await.unwrap();
    let body = r#"{"username":"alice","password":"wrong"}"#;
    let head = format!(
        "POST /api/auth/login HTTP/1.1\r\nhost: localhost\r\nx-forwarded-for: 198.51.100.1\r\nexpect: 100-continue\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    slow.write_all(head.as_bytes()).await.unwrap();
    // The server asks for the body once it reads it: the slow sign-in is then under way.
    let mut answer = [0u8; 25];
    slow.read_exact(&mut answer).await.unwrap();
    assert!(answer.starts_with(b"HTTP/1.1 100 Continue"));
    assert_eq!(app.login("198.51.100.1", PASSWORD).await.status(), 200);
    slow.write_all(body.as_bytes()).await.unwrap();
    let mut rest = String::new();
    slow.read_to_string(&mut rest).await.unwrap();
    assert!(rest.starts_with("HTTP/1.1 401"), "{rest}");
}

#[tokio::test]
async fn sign_ins_that_succeed_are_not_counted() {
    let app = App::start(RateLimits::new(2, 0)).await;
    for _ in 0..8 {
        assert_eq!(app.login("198.51.100.1", PASSWORD).await.status(), 200);
    }
}

#[tokio::test]
async fn changes_are_counted_per_signed_in_user_and_reads_are_not() {
    let app = App::start(RateLimits::new(0, 2)).await;
    let (root, alice) = (app.realm.token_for("root"), app.realm.token_for("alice"));
    // Calls without a valid token take nothing from anyone.
    for _ in 0..5 {
        assert_eq!(app.write("198.51.100.1", None).await.status(), 401);
    }
    for from in ["198.51.100.1", "198.51.100.2"] {
        assert_eq!(app.write(from, Some(&root)).await.status(), 200);
    }
    let refused = app.write("198.51.100.3", Some(&root)).await;
    assert_eq!(refused.status(), 429);
    assert!((1..=30).contains(&seconds_to_wait(&refused)));
    assert_eq!(app.write("198.51.100.3", Some(&alice)).await.status(), 200);
    for _ in 0..5 {
        let read = app
            .client
            .get(format!("{}/api/services", app.root))
            .bearer_auth(&root);
        assert_eq!(read.send().await.unwrap().status(), 200);
    }
}

#[tokio::test]
async fn without_authentication_changes_are_counted_per_address_and_services_never() {
    let state = test_state(&temp_data_dir("rates"), one_service(), auth_disabled()).await;
    let root = serve(state, RateLimits::new(1, 1)).await;
    let client = reqwest::Client::new();
    let ping = |from: &'static str| {
        client
            .post(format!("{root}/api/script/validate"))
            .header("x-forwarded-for", from)
            .json(&json!({"script": "1"}))
            .send()
    };
    assert_eq!(ping("198.51.100.1").await.unwrap().status(), 200);
    // No proxy is trusted here: the header is not read.
    let refused = ping("198.51.100.2").await.unwrap();
    assert_eq!(refused.status(), 429);
    // Behind a named proxy, two addresses are two clients.
    let state = test_state(&temp_data_dir("rates"), one_service(), auth_disabled()).await;
    let rates = RateLimits::new(1, 1).with_proxies("127.0.0.1").unwrap();
    let behind_proxy = serve(state, rates).await;
    for (from, status) in [
        ("198.51.100.1", 200),
        ("198.51.100.2", 200),
        ("198.51.100.1", 429),
    ] {
        let answer = client
            .post(format!("{behind_proxy}/api/script/validate"))
            .header("x-forwarded-for", from)
            .json(&json!({"script": "1"}))
            .send();
        assert_eq!(answer.await.unwrap().status(), status, "{from}");
    }
    for _ in 0..20 {
        let answer = client
            .post(format!("{root}/orders/1"))
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), 200, "a mocked service is never limited");
    }
}
