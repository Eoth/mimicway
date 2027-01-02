//! A fake Keycloak realm for tests: it publishes real signing keys (EC P-256, generated per test) on the realm's
//! `certs` endpoint and signs real access tokens with them. Its `userinfo` endpoint accepts any bearer token, as
//! Keycloak does for a token issued to any client of the realm, so that a validation falling back to it would be
//! caught by the tests. Its token endpoint signs in any user whose password is `PASSWORD`.
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

pub(crate) const REALM: &str = "test-realm";
pub(crate) const CLIENT_ID: &str = "mimicway";
pub(crate) const PASSWORD: &str = "right";

pub(crate) struct SigningKey {
    kid: String,
    key: EncodingKey,
    pub(crate) jwk: serde_json::Value,
}

impl SigningKey {
    pub(crate) fn generate(kid: &str) -> Self {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .unwrap();
        // Uncompressed point: 0x04 || x || y.
        let point = pair.public_key().as_ref();
        let jwk = serde_json::json!({
            "kty": "EC", "crv": "P-256", "use": "sig", "alg": "ES256", "kid": kid,
            "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
            "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
        });
        Self {
            kid: kid.to_string(),
            key: EncodingKey::from_ec_der(pkcs8.as_ref()),
            jwk,
        }
    }

    pub(crate) fn sign(&self, claims: &serde_json::Value) -> String {
        self.sign_with_header(Header::new(Algorithm::ES256), claims)
    }

    /// Signs with `header` as given, its `kid` set to this key's.
    pub(crate) fn sign_with_header(&self, header: Header, claims: &serde_json::Value) -> String {
        let header = Header {
            kid: Some(self.kid.clone()),
            ..header
        };
        jsonwebtoken::encode(&header, claims, &self.key).unwrap()
    }
}

pub(crate) struct FakeRealm {
    /// Keycloak's base URL (what `KEYCLOAK_URL` would hold).
    pub(crate) url: String,
    pub(crate) key: Arc<SigningKey>,
    published: Arc<RwLock<Vec<serde_json::Value>>>,
    pub(crate) certs_fetches: Arc<AtomicUsize>,
}

impl FakeRealm {
    pub(crate) async fn start() -> Self {
        let key = Arc::new(SigningKey::generate("k1"));
        let published = Arc::new(RwLock::new(vec![key.jwk.clone()]));
        let certs_fetches = Arc::new(AtomicUsize::new(0));
        let (keys, fetches) = (published.clone(), certs_fetches.clone());
        // Known once the realm listens.
        let issuer = Arc::new(OnceLock::<String>::new());
        let (signer, own_issuer) = (key.clone(), issuer.clone());
        let app = axum::Router::new()
            .route(
                &format!("/realms/{REALM}/protocol/openid-connect/token"),
                axum::routing::post(move |body: String| async move {
                    let form: std::collections::HashMap<_, _> =
                        url::form_urlencoded::parse(body.as_bytes())
                            .into_owned()
                            .collect();
                    if form["password"] != PASSWORD {
                        return Err(axum::http::StatusCode::UNAUTHORIZED);
                    }
                    let claims = claims(own_issuer.get().unwrap(), &form["username"]);
                    Ok(axum::Json(serde_json::json!({
                        "access_token": signer.sign(&claims), "expires_in": 300,
                    })))
                }),
            )
            .route(
                &format!("/realms/{REALM}/protocol/openid-connect/certs"),
                axum::routing::get(move || {
                    fetches.fetch_add(1, Ordering::SeqCst);
                    let keys = keys.read().unwrap().clone();
                    async move { axum::Json(serde_json::json!({ "keys": keys })) }
                }),
            )
            .route(
                &format!("/realms/{REALM}/protocol/openid-connect/userinfo"),
                axum::routing::get(|| async {
                    axum::Json(serde_json::json!({ "preferred_username": "anyone" }))
                }),
            );
        let url = crate::server::test_support::serve(app).await;
        issuer.set(issuer_of(&url)).unwrap();
        Self {
            url,
            key,
            published,
            certs_fetches,
        }
    }

    pub(crate) fn issuer(&self) -> String {
        issuer_of(&self.url)
    }

    /// Claims of a valid token issued by this realm to Mimicway's client, as Keycloak shapes them by default.
    pub(crate) fn claims(&self, username: &str) -> serde_json::Value {
        claims(&self.issuer(), username)
    }

    pub(crate) fn token_for(&self, username: &str) -> String {
        self.key.sign(&self.claims(username))
    }

    pub(crate) fn publish(&self, jwk: serde_json::Value) {
        self.published.write().unwrap().push(jwk);
    }

    pub(crate) fn auth_config(&self, super_admins: Vec<String>) -> crate::auth::AuthConfig {
        crate::auth::AuthConfig {
            enabled: true,
            provider: Some(crate::auth::Provider::Keycloak(self.settings()).into()),
            super_admins,
            ..Default::default()
        }
    }

    pub(crate) fn settings(&self) -> crate::auth::keycloak::Settings {
        crate::auth::keycloak::Settings {
            url: self.url.clone(),
            realm: REALM.into(),
            client_id: CLIENT_ID.into(),
            issuer: String::new(),
        }
    }
}

fn issuer_of(url: &str) -> String {
    format!("{url}/realms/{REALM}")
}

fn claims(issuer: &str, username: &str) -> serde_json::Value {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    serde_json::json!({
        "iss": issuer, "azp": CLIENT_ID, "aud": "account", "exp": now + 300, "iat": now,
        "preferred_username": username,
    })
}
