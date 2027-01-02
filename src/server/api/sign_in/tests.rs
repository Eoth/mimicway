//! The sign-in on the page of a provider, from the routes that the page calls to the rights that its session opens,
//! through the real router. What the client accepts from the provider is judged in `auth::openid::tests`.
use crate::auth::test_provider::{Fake, Lies, asked, settings};
use crate::auth::test_realm::{FakeRealm, PASSWORD};
use crate::auth::{AuthConfig, Provider};
use crate::models::{Group, MockConfig, Service};
use crate::server::AppState;
use crate::server::test_support::{mock_service, serve, temp_data_dir, test_state};
use reqwest::{Method, StatusCode, header};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn group(name: &str, code: &str, members: &[&str]) -> Group {
    Group {
        name: name.into(),
        code: code.into(),
        admins: Vec::new(),
        members: members.iter().map(|name| name.to_string()).collect(),
        tables: Default::default(),
        situations: Vec::new(),
    }
}

/// `alice` is a member of `team-a`, and nobody of `team-b`.
fn two_groups() -> MockConfig {
    let service = |name: &str, group: &str| Service {
        group_name: Some(group.into()),
        ..mock_service(name, name)
    };
    MockConfig {
        services: vec![service("billing", "team-a"), service("stock", "team-b")],
        groups: vec![
            group("team-a", "tmaaa", &["alice"]),
            group("team-b", "tmbbb", &[]),
        ],
    }
}

struct App {
    root: String,
    fake: Fake,
    client: reqwest::Client,
}

/// What came back from a call.
type Answer = (StatusCode, Value);

impl App {
    async fn start(more: &[(&str, &str)], super_admins: &[&str]) -> Self {
        Self::start_with(more, super_admins, |_| {}).await
    }

    async fn start_with(
        more: &[(&str, &str)],
        super_admins: &[&str],
        with: impl FnOnce(&mut AppState),
    ) -> Self {
        let fake = Fake::start().await;
        let auth_config = AuthConfig {
            enabled: true,
            provider: Some(Provider::OpenId(settings(&fake.url, more).unwrap())),
            super_admins: super_admins.iter().map(|name| name.to_string()).collect(),
            ..Default::default()
        };
        let data_dir = temp_data_dir("sign-in");
        let mut state = test_state(&data_dir, two_groups(), auth_config).await;
        with(&mut state);
        let root = serve(crate::server::build_router(state, &data_dir)).await;
        Self {
            root,
            fake,
            client: reqwest::Client::new(),
        }
    }

    async fn call(&self, secret: &str, method: Method, path: &str, body: Option<Value>) -> Answer {
        let mut request = self
            .client
            .request(method, format!("{}/api{path}", self.root));
        if !secret.is_empty() {
            request = request.bearer_auth(secret);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let answer = request.send().await.unwrap();
        let unkept = answer.headers().get(header::CACHE_CONTROL).cloned();
        let status = answer.status();
        if path.starts_with("/auth/") && status == StatusCode::OK && path != "/auth/status" {
            assert_eq!(unkept.unwrap(), "no-store", "{path}");
        }
        (status, answer.json().await.unwrap_or(Value::Null))
    }

    async fn get(&self, secret: &str, path: &str) -> Answer {
        self.call(secret, Method::GET, path, None).await
    }

    /// As far as the page of the provider, and what the page of Mimicway then sends back.
    async fn go(&self) -> Value {
        let (status, start) = self
            .call("", Method::POST, "/auth/start", Some(json!({})))
            .await;
        assert_eq!(status, StatusCode::OK, "{start}");
        let sent = asked(start["url"].as_str().unwrap());
        self.fake.heard.lock().unwrap().nonce = sent["nonce"].clone();
        json!({ "code": "good", "state": sent["state"], "attempt": start["attempt"] })
    }

    /// The whole way, as whoever the claims say.
    async fn sign_in(&self, id_token: Value) -> Answer {
        self.fake.lie(Lies {
            id_token,
            ..Default::default()
        });
        let back = self.go().await;
        self.call("", Method::POST, "/auth/finish", Some(back))
            .await
    }

    async fn session(&self, id_token: Value) -> String {
        let (status, signed_in) = self.sign_in(id_token).await;
        assert_eq!(status, StatusCode::OK, "{signed_in}");
        signed_in["access_token"].as_str().unwrap().to_string()
    }
}

fn names(services: &Value) -> Vec<&str> {
    let services = services.as_array().unwrap().iter();
    services.map(|s| s["name"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn whoever_comes_back_from_the_provider_has_the_rights_of_their_name_until_they_sign_out() {
    let app = App::start(&[], &[]).await;
    let (_, status) = app.get("", "/auth/status").await;
    assert_eq!(
        (&status["enabled"], &status["provider"]),
        (&json!(true), &json!("127.0.0.1"))
    );
    let (status, signed_in) = app.sign_in(json!({})).await;
    assert_eq!(status, StatusCode::OK, "{signed_in}");
    assert_eq!(
        (&signed_in["username"], &signed_in["is_super_admin"]),
        (&json!("alice"), &json!(false))
    );
    assert_eq!(signed_in["expires_in"], 8 * 3600);
    let session = signed_in["access_token"].as_str().unwrap();

    let (status, services) = app.get(session, "/services").await;
    assert_eq!(
        (status, names(&services)),
        (StatusCode::OK, vec!["billing"])
    );
    let (status, _) = app.get(session, "/groups/team-b/services/stock").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .call(
            session,
            Method::PUT,
            "/config",
            Some(json!({"services": [], "groups": []})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let other = app.session(json!({})).await;
    let (status, _) = app.call(session, Method::POST, "/auth/logout", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, said) = app.get(session, "/services").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(said["error"], "Invalid or expired token.");
    // The one of another window stays.
    assert_eq!(app.get(&other, "/services").await.0, StatusCode::OK);
}

/// A token of the provider may have been made for another application, or for another use of this one.
#[tokio::test]
async fn no_token_of_the_provider_opens_the_api() {
    let app = App::start(&[], &["alice"]).await;
    app.session(json!({})).await;
    let claims = json!({
        "iss": app.fake.url, "aud": "mimicway", "sub": "s-1", "azp": "mimicway", "typ": "Bearer",
        "exp": u32::MAX, "preferred_username": "alice",
    });
    for token in [
        app.fake.key.sign(&claims),
        "at".into(),
        "mimicway-session_".into(),
    ] {
        assert_eq!(
            app.get(&token, "/services").await.0,
            StatusCode::UNAUTHORIZED
        );
    }
}

#[tokio::test]
async fn a_super_admin_is_named_here_or_by_a_group_of_the_provider() {
    let app = App::start(&[("OIDC_ADMIN_GROUPS", "ops")], &["root"]).await;
    for (claims, expected) in [
        (json!({ "preferred_username": "root" }), true),
        (
            json!({ "sub": "s-2", "preferred_username": "olivia", "groups": ["dev", "ops"] }),
            true,
        ),
        (
            json!({ "sub": "s-3", "preferred_username": "dave", "groups": ["dev", "OPS"] }),
            false,
        ),
    ] {
        let (status, signed_in) = app.sign_in(claims.clone()).await;
        assert_eq!(status, StatusCode::OK, "{claims}: {signed_in}");
        assert_eq!(signed_in["is_super_admin"], expected, "{claims}");
        let session = signed_in["access_token"].as_str().unwrap();
        let (_, services) = app.get(session, "/services").await;
        assert_eq!(
            names(&services).len(),
            if expected { 2 } else { 0 },
            "{claims}"
        );
    }
}

/// A name that opens something is its first account's; one that opens nothing may change hands, and then nothing of the
/// one before is left under it.
#[tokio::test]
async fn a_name_opens_nothing_to_a_second_account() {
    let app = App::start(&[], &["root"]).await;
    app.session(json!({})).await;
    let (status, said) = app.sign_in(json!({ "sub": "s-2" })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let said = said["error"].as_str().unwrap();
    assert!(
        said.contains("\"alice\" is the one of another account"),
        "{said}"
    );

    let dave = |sub: &str| json!({ "sub": sub, "preferred_username": "dave" });
    let before = app.session(dave("s-3")).await;
    let again = app.session(dave("s-3")).await;
    assert_eq!(app.get(&before, "/services").await.0, StatusCode::OK);
    let after = app.session(dave("s-4")).await;
    for ended in [&before, &again] {
        assert_eq!(
            app.get(ended, "/services").await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(app.get(&after, "/services").await.0, StatusCode::OK);
}

#[tokio::test]
async fn each_refusal_says_in_words_what_to_do_and_opens_nothing() {
    let app = App::start(
        &[
            ("OIDC_SIGN_IN_GROUPS", "testers"),
            ("OIDC_USERNAME_CLAIM", "email"),
        ],
        &[],
    )
    .await;
    let named = |more: Value| {
        let mut claims =
            json!({ "email": "a@example.com", "email_verified": true, "groups": ["testers"] });
        claims
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        claims
    };
    assert_eq!(app.sign_in(named(json!({}))).await.0, StatusCode::OK);
    for (lie, expected, words) in [
        (
            json!({ "nonce": "another" }),
            StatusCode::UNAUTHORIZED,
            "could not check the answer",
        ),
        (
            json!({ "groups": ["others"] }),
            StatusCode::FORBIDDEN,
            "not one of those",
        ),
        (
            json!({ "email": null }),
            StatusCode::FORBIDDEN,
            "(\"email\")",
        ),
        (
            json!({ "email": "a\nb" }),
            StatusCode::FORBIDDEN,
            "(\"email\")",
        ),
        (
            json!({ "email_verified": false }),
            StatusCode::FORBIDDEN,
            "is verified",
        ),
    ] {
        let (status, said) = app.sign_in(named(lie.clone())).await;
        assert_eq!(status, expected, "{lie}: {said}");
        let error = said["error"].as_str().unwrap();
        assert!(error.contains(words), "{lie}: {error}");
        assert_eq!(said.get("access_token"), None);
    }

    let back = app.go().await;
    let other = app.go().await;
    let mut crossed = back.clone();
    crossed["attempt"] = other["attempt"].clone();
    let (status, said) = app
        .call("", Method::POST, "/auth/finish", Some(crossed))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(
        said["error"]
            .as_str()
            .unwrap()
            .contains("in another window")
    );

    let unknown =
        json!({ "code": "a", "state": "b", "attempt": "c", "url": "https://elsewhere.example" });
    let (status, _) = app
        .call("", Method::POST, "/auth/finish", Some(unknown))
        .await;
    assert!(status.is_client_error(), "{status}");
}

#[tokio::test]
async fn a_provider_that_does_not_answer_is_not_a_refusal() {
    let app = App::start(&[], &[]).await;
    let discovery = json!({ "issuer": "https://elsewhere.example" });
    app.fake.lie(Lies {
        discovery,
        ..Default::default()
    });
    let (status, _) = app
        .call("", Method::POST, "/auth/start", Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

/// The body of a call comes as slowly as its sender wants, and the session was judged before it.
#[tokio::test]
async fn a_call_begun_before_the_sign_out_does_nothing_after_it() {
    let app = App::start(&[], &[]).await;
    let session = app.session(json!({})).await;
    let address = app.root.strip_prefix("http://").unwrap();
    let mut slow = tokio::net::TcpStream::connect(address).await.unwrap();
    let toggled = r#"{"is_mocked": false}"#;
    let head = format!(
        "PUT /api/groups/team-a/services/billing/toggle HTTP/1.1\r\nhost: a\r\nconnection: close\r\n\
content-type: application/json\r\nauthorization: Bearer {session}\r\ncontent-length: {}\r\n\r\n",
        toggled.len()
    );
    slow.write_all(head.as_bytes()).await.unwrap();
    // Long enough for the server to judge the headers; if it is not, the call is refused all the same.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    app.call(&session, Method::POST, "/auth/logout", None).await;
    slow.write_all(toggled.as_bytes()).await.unwrap();
    let mut answer = String::new();
    slow.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
    let again = app.session(json!({})).await;
    let (_, service) = app.get(&again, "/groups/team-a/services/billing").await;
    assert_eq!(service["is_mocked"], true);
}

/// The settings open one way in: the routes of the other answer no one.
#[tokio::test]
async fn only_the_way_in_that_is_set_up_answers() {
    let typed = json!({ "username": "alice", "password": PASSWORD });
    let app = App::start(&[], &[]).await;
    let realm = FakeRealm::start().await;
    for (route, body) in [
        ("/auth/login", typed.clone()),
        (
            "/auth/validate",
            json!({ "token": realm.token_for("alice") }),
        ),
    ] {
        let (status, said) = app.call("", Method::POST, route, Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{route}");
        assert!(
            said["error"]
                .as_str()
                .unwrap()
                .contains("No password is typed here")
        );
    }

    let data_dir = temp_data_dir("sign-in-password");
    let state = test_state(&data_dir, two_groups(), realm.auth_config(Vec::new())).await;
    let app = App {
        root: serve(crate::server::build_router(state, &data_dir)).await,
        ..app
    };
    let (_, status) = app.get("", "/auth/status").await;
    assert_eq!(status["provider"], Value::Null);
    let finish = json!({ "code": "a", "state": "b", "attempt": "c" });
    for (route, body) in [("/auth/start", json!({})), ("/auth/finish", finish)] {
        let (status, said) = app.call("", Method::POST, route, Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{route}");
        assert!(said["error"].as_str().unwrap().contains("with a password"));
    }
    let signed_in = app.client.post(format!("{}/api/auth/login", app.root));
    let signed_in = signed_in.json(&typed).send().await.unwrap();
    let signed_in: Value = signed_in.json().await.unwrap();
    let token = signed_in["access_token"].as_str().unwrap();
    assert_eq!(app.get(token, "/services").await.0, StatusCode::OK);
}

/// Each code tried costs a call to the provider: those it refuses count as wrong passwords do.
#[tokio::test]
async fn codes_that_the_provider_refuses_are_counted() {
    let app = App::start(&[], &[]).await;
    let refused = json!({ "error": "invalid_grant" });
    app.fake.lie(Lies {
        token_error: Some((StatusCode::BAD_REQUEST, refused)),
        ..Default::default()
    });
    let back = app.go().await;
    let mut answers = Vec::new();
    for _ in 0..12 {
        let finish = app.call("", Method::POST, "/auth/finish", Some(back.clone()));
        answers.push(finish.await.0.as_u16());
    }
    assert_eq!(answers, [[401; 10].as_slice(), &[429; 2]].concat());
    // Going to the provider is not a guess.
    app.go().await;
}
