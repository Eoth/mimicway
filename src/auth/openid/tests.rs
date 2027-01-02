//! The client against a provider that these tests make lie, one lie at a time. Two judges written by others see what this
//! one cannot, since it was written by the same hand as the client: `oidc-provider` behind `openid.spec.js`, and the
//! conformance suite of the OpenID Foundation, run by hand (decision 8).
use super::*;
use crate::auth::test_provider::{Fake, Lies, REDIRECT, asked, settings};
use crate::auth::test_realm::SigningKey;
use crate::server::test_support::temp_data_dir;
use axum::http::StatusCode;
use serde_json::json;

fn alice(is_super_admin: bool) -> SignedIn {
    SignedIn {
        person: Person {
            username: "alice".into(),
            is_super_admin,
        },
        sub: "s-1".into(),
    }
}

#[tokio::test]
async fn the_browser_is_sent_with_a_challenge_a_state_and_a_nonce_and_comes_back_signed_in() {
    let fake = Fake::start().await;
    let client = fake.client(&[]);
    let start = client.start().await.unwrap();
    assert!(
        start
            .url
            .starts_with(&format!("{}/authorize?tenant=one&", fake.url))
    );
    let sent = asked(&start.url);
    for (name, value) in [
        ("tenant", "one"),
        ("response_type", "code"),
        ("client_id", "mimicway"),
        ("redirect_uri", REDIRECT),
        ("scope", "openid profile"),
        ("code_challenge_method", "S256"),
    ] {
        assert_eq!(sent[name], value, "{name}");
    }
    let signed_in = fake.sign_in(&client).await.unwrap();
    assert_eq!(signed_in, alice(false));
    let heard = fake.heard.lock().unwrap();
    let form = &heard.token_form;
    assert_eq!(form["grant_type"], "authorization_code");
    assert_eq!(form["code"], "good");
    assert_eq!(form["redirect_uri"], REDIRECT);
    assert_eq!(form["client_id"], "mimicway");
    assert_eq!(form["code_verifier"].len(), 43);
    assert_eq!(
        (&heard.token_authorization, form.get("client_secret")),
        (&None, None)
    );
    // Everything needed was in the ID token: nobody else was asked.
    assert_eq!(heard.userinfo_authorization, None);
    assert_eq!(heard.discoveries, 1);
}

#[tokio::test]
async fn two_sign_ins_share_nothing_that_the_provider_or_a_log_could_match() {
    let fake = Fake::start().await;
    let client = fake.client(&[]);
    let (one, two) = (client.start().await.unwrap(), client.start().await.unwrap());
    assert_ne!(one.attempt, two.attempt);
    let (first, second) = (asked(&one.url), asked(&two.url));
    for name in ["state", "nonce", "code_challenge"] {
        assert_ne!(first[name], second[name], "{name}");
        assert!(!one.attempt.contains(&first[name]), "{name}");
    }
}

#[tokio::test]
async fn a_return_that_this_browser_did_not_start_signs_nobody_in() {
    let fake = Fake::start().await;
    let client = fake.client(&[]);
    let (state, attempt) = fake.go(&client).await;
    let (other_state, other_attempt) = fake.go(&client).await;
    let (secret, at) = attempt.split_once('.').unwrap();
    let later = format!("{secret}.{}", at.parse::<u64>().unwrap() + 60);
    let padded = format!("{state}=");
    for (state, attempt) in [
        (&state, &other_attempt),
        (&other_state, &attempt),
        (&state, &later),
        (&state, &String::new()),
        (&String::new(), &attempt),
        (&String::new(), &String::new()),
        (&padded, &attempt),
    ] {
        let result = client.finish("good", state, attempt).await;
        assert!(
            matches!(result, Err(NotSignedIn::NoSuchAttempt)),
            "{state} {attempt}: {result:?}"
        );
    }
    // Nothing was asked of the provider for any of them.
    assert!(fake.heard.lock().unwrap().token_form.is_empty());
    // An attempt of the server before it restarted, or of another one.
    let restarted = fake.client(&[]);
    let result = restarted.finish("good", &state, &attempt).await;
    assert!(matches!(result, Err(NotSignedIn::NoSuchAttempt)));
}

#[test]
fn an_attempt_lasts_a_quarter_of_an_hour() {
    let attempts = Attempts::new().unwrap();
    let attempt = attempts.open(1000).unwrap();
    let state = attempts.derived("state", &attempt);
    assert!(attempts.matches(&attempt, &state, 1000));
    assert!(attempts.matches(&attempt, &state, 1000 + ATTEMPT_SECONDS - 1));
    assert!(!attempts.matches(&attempt, &state, 1000 + ATTEMPT_SECONDS));
    // The nonce and the verifier of an attempt are no state of it.
    for what in ["nonce", "verifier"] {
        assert!(!attempts.matches(&attempt, &attempts.derived(what, &attempt), 1000));
    }
}

/// One lie of the ID token at a time (OpenID Connect Core, section 3.1.3.7), next to the truths that look like them.
#[tokio::test]
async fn an_id_token_that_lies_signs_nobody_in() {
    let fake = Fake::start().await;
    let client = fake.client(&[("OIDC_CLIENT_SECRET", "s3cret")]);
    let (past, future) = (now() - 3600, now() + 3600);
    let truths = [
        json!({}),
        json!({ "aud": ["mimicway"] }),
        json!({ "aud": ["other", "mimicway"], "azp": "mimicway" }),
        json!({ "azp": "mimicway" }),
        json!({ "iat": now() + 30 }),
        json!({ "iat": now() as f64 + 0.5 }),
        json!({ "nbf": now() }),
    ];
    for truth in truths {
        fake.lie(Lies {
            id_token: truth.clone(),
            ..Default::default()
        });
        let result = fake.sign_in(&client).await;
        assert_eq!(result.ok(), Some(alice(false)), "{truth}");
    }
    let lies = [
        json!({ "iss": "https://elsewhere.example.com" }),
        json!({ "iss": format!("{}/", fake.url) }),
        json!({ "iss": null }),
        json!({ "iss": 1 }),
        json!({ "aud": "other" }),
        json!({ "aud": null }),
        json!({ "aud": [] }),
        json!({ "aud": ["other"] }),
        json!({ "aud": { "mimicway": true } }),
        json!({ "aud": ["other", "mimicway"] }),
        json!({ "aud": ["other", "mimicway"], "azp": "other" }),
        json!({ "azp": "other" }),
        json!({ "azp": 1 }),
        json!({ "nonce": "another" }),
        json!({ "nonce": "" }),
        json!({ "nonce": null }),
        json!({ "nonce": 1 }),
        json!({ "iat": null }),
        json!({ "iat": "now" }),
        json!({ "iat": future }),
        json!({ "exp": past }),
        json!({ "exp": null }),
        json!({ "nbf": future }),
        json!({ "sub": null }),
        json!({ "sub": "" }),
        json!({ "sub": 1 }),
    ];
    for lie in lies {
        fake.lie(Lies {
            id_token: lie.clone(),
            ..Default::default()
        });
        let result = fake.sign_in(&client).await;
        assert!(
            matches!(result, Err(NotSignedIn::NotTrusted(_))),
            "{lie}: {result:?}"
        );
    }
}

#[tokio::test]
async fn an_id_token_that_the_provider_did_not_sign_signs_nobody_in() {
    let fake = Fake::start().await;
    let client = fake.client(&[("OIDC_CLIENT_SECRET", "s3cret")]);
    let claims = |nonce: &str| {
        json!({
            "iss": fake.url, "aud": "mimicway", "sub": "s-1", "nonce": nonce, "iat": now(),
            "exp": now() + 120, "preferred_username": "alice",
        })
    };
    let encoded = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
    let unsigned = |claims: &Value| {
        let header = encoded(&json!({ "alg": "none" }));
        format!("{header}.{}.", encoded(claims))
    };
    // With the client secret, as an application that asked for HS256 would receive it.
    let symmetric = |claims: &Value| {
        let key = jsonwebtoken::EncodingKey::from_secret(b"s3cret").unwrap();
        let header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256);
        jsonwebtoken::encode(&header, claims, &key).unwrap()
    };
    let impostor = SigningKey::generate("k1");
    let foreign = |claims: &Value| impostor.sign(claims);
    let own = |claims: &Value| fake.key.sign(claims);
    type Maker<'a> = (&'a str, &'a dyn Fn(&Value) -> String, bool);
    let makers: [Maker; 4] = [
        ("signed by the provider", &own, true),
        ("unsigned", &unsigned, false),
        ("signed with the client secret", &symmetric, false),
        ("signed by another key of the same name", &foreign, false),
    ];
    for (what, make, accepted) in makers {
        let (state, attempt) = fake.go(&client).await;
        let nonce = fake.heard.lock().unwrap().nonce.clone();
        fake.lie(Lies {
            raw_id_token: Some(make(&claims(&nonce))),
            ..Default::default()
        });
        let result = client.finish("good", &state, &attempt).await;
        assert_eq!(result.is_ok(), accepted, "{what}: {result:?}");
    }
}

#[tokio::test]
async fn what_the_id_token_leaves_out_is_asked_once_and_believed_about_the_same_subject_only() {
    let fake = Fake::start().await;
    let groups = [("OIDC_ADMIN_GROUPS", "admins, ops")];
    let client = fake.client(&groups);
    // The groups are needed, and the ID token has the name only.
    fake.lie(Lies {
        userinfo: json!({ "preferred_username": "mallory", "groups": ["ops"] }),
        ..Default::default()
    });
    assert_eq!(fake.sign_in(&client).await.unwrap(), alice(true));
    let sent = fake.heard.lock().unwrap().userinfo_authorization.take();
    assert_eq!(sent.as_deref(), Some("Bearer at"));

    for sub in [json!("s-2"), json!(1), Value::Null] {
        fake.lie(Lies {
            userinfo: json!({ "groups": ["ops"], "sub": sub }),
            ..Default::default()
        });
        let result = fake.sign_in(&client).await;
        assert!(
            matches!(result, Err(NotSignedIn::NotTrusted(_))),
            "{sub}: {result:?}"
        );
    }
}

/// What the claims make of someone, by the settings.
#[test]
fn the_claims_name_someone_and_open_what_the_settings_say() {
    let person = |claims: Value, more: Value, given: &[(&str, &str)]| {
        let settings = settings("https://id.example.com", given).unwrap();
        let sources = [claims.as_object().unwrap(), more.as_object().unwrap()];
        match person_of(&sources, &settings) {
            Ok(person) => format!("{} {}", person.username, person.is_super_admin),
            Err(NotSignedIn::NoName(claim)) => format!("no name in {claim}"),
            Err(other) => format!("{other:?}"),
        }
    };
    let none = json!({});
    let admins = ("OIDC_ADMIN_GROUPS", "admins");
    let email = ("OIDC_USERNAME_CLAIM", "email");
    let cases = [
        (
            json!({ "preferred_username": "alice" }),
            none.clone(),
            vec![],
            "alice false",
        ),
        (
            none.clone(),
            json!({ "preferred_username": "alice" }),
            vec![],
            "alice false",
        ),
        (
            none.clone(),
            none.clone(),
            vec![],
            "no name in preferred_username",
        ),
        (
            json!({ "preferred_username": 7 }),
            none.clone(),
            vec![],
            "no name in preferred_username",
        ),
        (
            json!({ "upn": "a@b" }),
            none.clone(),
            vec![("OIDC_USERNAME_CLAIM", "upn")],
            "a@b false",
        ),
        // An address is a name once the provider says it is verified, in the same place.
        (
            json!({ "email": "a@b", "email_verified": true }),
            none.clone(),
            vec![email],
            "a@b false",
        ),
        (
            json!({ "email": "a@b", "email_verified": "true" }),
            none.clone(),
            vec![email],
            "a@b false",
        ),
        (
            json!({ "email": "a@b", "email_verified": false }),
            none.clone(),
            vec![email],
            "EmailNotVerified",
        ),
        (
            json!({ "email": "a@b" }),
            none.clone(),
            vec![email],
            "EmailNotVerified",
        ),
        (
            json!({ "email": "a@b" }),
            json!({ "email_verified": true }),
            vec![email],
            "EmailNotVerified",
        ),
        (
            json!({ "email": "a@b" }),
            json!({ "email": "c@d", "email_verified": true }),
            vec![email],
            "c@d false",
        ),
        // Groups: a list, one text, a path, a name that is an address; whole names only.
        (
            json!({ "preferred_username": "a", "groups": ["x", "admins"] }),
            none.clone(),
            vec![admins],
            "a true",
        ),
        (
            json!({ "preferred_username": "a", "groups": "admins" }),
            none.clone(),
            vec![admins],
            "a true",
        ),
        (
            json!({ "preferred_username": "a", "groups": ["admins2", "Admins"] }),
            none.clone(),
            vec![admins],
            "a false",
        ),
        (
            json!({ "preferred_username": "a", "groups": { "admins": 1 } }),
            none.clone(),
            vec![admins],
            "a false",
        ),
        (
            json!({ "preferred_username": "a", "groups": ["admins"] }),
            none.clone(),
            vec![],
            "a false",
        ),
        (
            json!({ "preferred_username": "a", "realm_access": { "roles": ["admins"] } }),
            none.clone(),
            vec![admins, ("OIDC_GROUPS_CLAIM", "/realm_access/roles")],
            "a true",
        ),
        (
            json!({ "preferred_username": "a", "https://example.com/groups": ["admins"] }),
            none.clone(),
            vec![admins, ("OIDC_GROUPS_CLAIM", "https://example.com/groups")],
            "a true",
        ),
        // Who may come in.
        (
            json!({ "preferred_username": "a", "groups": ["testers"] }),
            none.clone(),
            vec![("OIDC_SIGN_IN_GROUPS", "testers,ops"), admins],
            "a false",
        ),
        (
            json!({ "preferred_username": "a", "groups": ["admins"] }),
            none.clone(),
            vec![("OIDC_SIGN_IN_GROUPS", "testers"), admins],
            "NotAllowed",
        ),
        (
            json!({ "preferred_username": "a" }),
            none.clone(),
            vec![("OIDC_SIGN_IN_GROUPS", "testers")],
            "NotAllowed",
        ),
    ];
    for (claims, more, given, expected) in cases {
        let found = person(claims.clone(), more.clone(), &given);
        assert_eq!(found, expected, "{claims} {more} {given:?}");
    }
}

#[test]
fn a_name_is_one_that_people_read_as_it_is() {
    for name in [
        "alice",
        "a@b.c",
        "Élodie Martin",
        "山田",
        "o'neil",
        "a/b",
        &"x".repeat(MAX_NAME),
    ] {
        assert!(is_a_name(name), "{name}");
    }
    let unseen = [
        "\u{200b}",
        "\u{202e}",
        "\u{feff}",
        "\n",
        "\u{0}",
        "\u{2028}",
        "\u{e0041}",
        "\u{3164}",
        "\u{fe0f}",
        "\u{34f}",
    ];
    for unseen in unseen {
        assert!(!is_a_name(&format!("ali{unseen}ce")), "{unseen:?}");
    }
    let long = "x".repeat(MAX_NAME + 1);
    for name in [
        "",
        " ",
        " alice",
        "alice\u{a0}",
        "token:ci",
        "anonymous",
        &long,
    ] {
        assert!(!is_a_name(name), "{name:?}");
    }
}

#[tokio::test]
async fn a_provider_that_names_itself_otherwise_or_leads_astray_is_not_used() {
    let fake = Fake::start().await;
    let secret = [("OIDC_CLIENT_SECRET", "s3cret")];
    type Case<'a> = (Value, &'a [(&'a str, &'a str)], Option<&'a str>);
    let cases: [Case; 12] = [
        (json!({}), &[], None),
        (
            json!({ "issuer": format!("{}/", fake.url) }),
            &[],
            Some("exactly"),
        ),
        (
            json!({ "issuer": "https://login.example.com/{tenantid}/v2.0" }),
            &[],
            Some("exactly"),
        ),
        (
            json!({ "token_endpoint": "http://id.example.com/token" }),
            &[],
            Some("https"),
        ),
        (
            json!({ "authorization_endpoint": "javascript:alert(1)" }),
            &[],
            Some("https"),
        ),
        (json!({ "jwks_uri": "keys" }), &[], Some("https")),
        (
            json!({ "userinfo_endpoint": "file:///etc/passwd" }),
            &[],
            Some("https"),
        ),
        (json!({ "userinfo_endpoint": null }), &[], None),
        (
            json!({ "token_endpoint": null }),
            &[],
            Some("cannot be read"),
        ),
        // Without a secret, PKCE is what the code is worth nothing without.
        (
            json!({ "code_challenge_methods_supported": null }),
            &[],
            Some("OIDC_CLIENT_SECRET"),
        ),
        (
            json!({ "code_challenge_methods_supported": ["plain"] }),
            &[],
            Some("OIDC_CLIENT_SECRET"),
        ),
        (
            json!({ "code_challenge_methods_supported": null }),
            &secret,
            None,
        ),
    ];
    for (lie, given, refused) in cases {
        fake.lie(Lies {
            discovery: lie.clone(),
            ..Default::default()
        });
        let result = fake.client(given).start().await;
        match (refused, &result) {
            (None, Ok(_)) => {}
            (Some(why), Err(AuthError::ProviderUnavailable(said))) if said.contains(why) => {}
            _ => panic!("{lie}: {result:?}"),
        }
    }
}

#[test]
fn an_issuer_on_the_network_never_leads_this_server_to_its_own_machine() {
    let document = |endpoint: &str| Discovery {
        issuer: "https://id.example.com".into(),
        authorization_endpoint: "https://id.example.com/a".into(),
        token_endpoint: endpoint.into(),
        jwks_uri: "https://keys.example.net/k".into(),
        userinfo_endpoint: None,
        token_endpoint_auth_methods_supported: None,
        code_challenge_methods_supported: Some(vec!["S256".into()]),
    };
    let settings = settings("https://id.example.com", &[]).unwrap();
    assert!(Provider::read(document("https://other.example.org/t"), &settings).is_ok());
    for local in [
        "http://localhost:8080/t",
        "http://127.0.0.1/t",
        "http://[::1]/t",
    ] {
        assert!(
            Provider::read(document(local), &settings).is_err(),
            "{local}"
        );
    }
}

#[tokio::test]
async fn the_client_secret_goes_where_the_provider_reads_it() {
    let fake = Fake::start().await;
    let given = [
        ("OIDC_CLIENT_ID", "mimi:way"),
        ("OIDC_CLIENT_SECRET", "s:3 c/é"),
    ];
    // The user of the header is encoded before it is joined to the secret (RFC 6749, section 2.3.1).
    let header = Some(format!(
        "Basic {}",
        STANDARD.encode("mimi%3Away:s%3A3+c%2F%C3%A9")
    ));
    for (methods, in_header) in [
        (Value::Null, true),
        (json!(["client_secret_post", "client_secret_basic"]), true),
        (json!(["private_key_jwt"]), true),
        (json!(["client_secret_post"]), false),
    ] {
        fake.lie(Lies {
            discovery: json!({ "token_endpoint_auth_methods_supported": methods }),
            id_token: json!({ "aud": "mimi:way" }),
            ..Default::default()
        });
        fake.sign_in(&fake.client(&given)).await.unwrap();
        let heard = fake.heard.lock().unwrap();
        let sent = heard.token_form.get("client_secret").map(String::as_str);
        assert_eq!(sent, (!in_header).then_some("s:3 c/é"), "{methods}");
        let expected = header.as_ref().filter(|_| in_header);
        assert_eq!(heard.token_authorization.as_ref(), expected, "{methods}");
    }
}

#[tokio::test]
async fn a_refusal_of_the_provider_is_told_from_its_failure() {
    let fake = Fake::start().await;
    let client = fake.client(&[]);
    let refusal = |status: StatusCode, error: Value| Lies {
        token_error: Some((status, error)),
        ..Default::default()
    };
    fake.lie(refusal(
        StatusCode::BAD_REQUEST,
        json!({ "error": "invalid_grant" }),
    ));
    let result = fake.sign_in(&client).await;
    assert!(
        matches!(result, Err(NotSignedIn::CodeRefused)),
        "{result:?}"
    );
    // A wrong secret is no fault of who signs in.
    for (status, error) in [
        (
            StatusCode::UNAUTHORIZED,
            json!({ "error": "invalid_client" }),
        ),
        (StatusCode::BAD_GATEWAY, json!("down")),
        (StatusCode::FOUND, json!({})),
        (StatusCode::OK, json!({ "access_token": "at" })),
    ] {
        fake.lie(refusal(status, error));
        let result = fake.sign_in(&client).await;
        assert!(
            matches!(result, Err(NotSignedIn::Unavailable(_))),
            "{status}: {result:?}"
        );
    }
    let (state, attempt) = fake.go(&client).await;
    for code in ["", &"x".repeat(MAX_CODE + 1)] {
        let result = client.finish(code, &state, &attempt).await;
        assert!(
            matches!(result, Err(NotSignedIn::CodeRefused)),
            "{result:?}"
        );
    }
}

#[tokio::test]
async fn a_provider_that_failed_is_left_alone_for_a_moment() {
    let fake = Fake::start().await;
    fake.lie(Lies {
        discovery: json!({ "issuer": "https://elsewhere.example.com" }),
        ..Default::default()
    });
    let client = fake.client(&[]);
    let (one, two) = tokio::join!(client.start(), client.start());
    assert!(one.is_err() && two.is_err() && client.start().await.is_err());
    assert_eq!(fake.heard.lock().unwrap().discoveries, 1);
}

#[test]
fn the_settings_are_refused_when_a_code_or_a_token_would_travel_in_clear() {
    let issuers = [
        ("https://id.example.com", true),
        ("https://id.example.com/realms/one", true),
        ("https://tenant.example.com/", true),
        ("http://localhost:8180/realms/one", true),
        ("http://127.0.0.1:8180", true),
        ("http://[::1]:8180", true),
        ("http://id.example.com", false),
        ("http://localhost.example.com", false),
        ("https://user@id.example.com", false),
        ("https://id.example.com?tenant=1", false),
        ("https://id.example.com#x", false),
        ("id.example.com", false),
        ("ftp://id.example.com", false),
    ];
    for (address, accepted) in issuers {
        assert_eq!(settings(address, &[]).is_ok(), accepted, "issuer {address}");
        let back = settings("https://id.example.com", &[("OIDC_REDIRECT_URI", address)]);
        assert_eq!(back.is_ok(), accepted, "redirect {address}");
    }
}

#[test]
fn the_scopes_always_hold_openid_and_ask_for_an_address_only_when_it_is_the_name() {
    let scopes = |given: &[(&str, &str)]| settings("https://id.example.com", given).unwrap().scopes;
    assert_eq!(scopes(&[]), "openid profile");
    assert_eq!(
        scopes(&[("OIDC_USERNAME_CLAIM", "email")]),
        "openid profile email"
    );
    assert_eq!(scopes(&[("OIDC_SCOPES", "openid groups")]), "openid groups");
    assert_eq!(
        scopes(&[("OIDC_SCOPES", "profile groups")]),
        "openid profile groups"
    );
}

/// A path could lead to an address whose verification nobody would ask for.
#[test]
fn the_name_is_a_claim_and_never_a_path() {
    for name in ["/email", "/user/email", "/"] {
        let given = [("OIDC_USERNAME_CLAIM", name)];
        let why = settings("https://id.example.com", &given).err().unwrap();
        assert!(why.contains("OIDC_USERNAME_CLAIM"), "{why}");
    }
}

/// The log says what is wrong with an answer that may hold a token, and nothing of what it holds.
#[tokio::test]
async fn an_answer_that_cannot_be_read_is_not_quoted() {
    let fake = Fake::start().await;
    for answer in [json!("eyJ-a-token"), json!({ "id_token": ["eyJ-a-token"] })] {
        fake.lie(Lies {
            token_error: Some((StatusCode::OK, answer.clone())),
            ..Default::default()
        });
        let said = fake.sign_in(&fake.client(&[])).await.unwrap_err();
        let said = format!("{said:?}");
        assert!(said.contains("cannot be read"), "{answer}: {said}");
        assert!(!said.contains("a-token"), "{answer}: {said}");
    }
}

#[test]
fn no_log_shows_the_client_secret() {
    let settings = settings(
        "https://id.example.com",
        &[("OIDC_CLIENT_SECRET", "s3cret")],
    );
    let shown = format!("{settings:?}");
    assert!(
        shown.contains("[secret]") && !shown.contains("s3cret"),
        "{shown}"
    );
}

#[test]
fn a_file_of_authorities_that_holds_none_stops_the_server() {
    let dir = temp_data_dir("openid-ca");
    let file = dir.join("ca.pem");
    for (content, why) in [
        (None, "cannot read"),
        (Some("no certificate"), "it holds none"),
    ] {
        if let Some(content) = content {
            std::fs::write(&file, content).unwrap();
        }
        let given = [("OIDC_CA_FILE", file.to_str().unwrap())];
        let settings = settings("https://id.example.com", &given).unwrap();
        let said = OpenIdClient::open(settings, &dir).err().unwrap();
        assert!(
            said.contains("OIDC_CA_FILE") && said.contains(why),
            "{said}"
        );
    }
}
