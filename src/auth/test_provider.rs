//! An OpenID Connect provider that the tests make lie, one lie at a time: real signed tokens, over a real socket. Written
//! by the hand that wrote the client, so it shows what the client does with an answer, not that the answers are those of a
//! real provider: decision 8 names the judges that do.
use crate::auth::openid::{NotSignedIn, OpenIdClient, Settings, SignedIn, now};
use crate::auth::test_realm::SigningKey;
use crate::server::test_support::{serve, temp_data_dir};
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use url::Url;

pub(crate) const REDIRECT: &str = "https://mimicway.example.com/";

/// What the provider says beyond the truth: each object is merged over its answer, `null` taking a member out.
#[derive(Default)]
pub(crate) struct Lies {
    pub(crate) discovery: Value,
    pub(crate) id_token: Value,
    pub(crate) userinfo: Value,
    /// The whole ID token, instead of a signed one.
    pub(crate) raw_id_token: Option<String>,
    pub(crate) token_error: Option<(StatusCode, Value)>,
}

#[derive(Default)]
pub(crate) struct Heard {
    pub(crate) nonce: String,
    pub(crate) token_form: HashMap<String, String>,
    pub(crate) token_authorization: Option<String>,
    pub(crate) userinfo_authorization: Option<String>,
    pub(crate) discoveries: usize,
}

pub(crate) struct Fake {
    pub(crate) url: String,
    pub(crate) key: Arc<SigningKey>,
    pub(crate) lies: Arc<Mutex<Lies>>,
    pub(crate) heard: Arc<Mutex<Heard>>,
}

fn merged(mut truth: Value, lies: &Value) -> Value {
    for (name, lie) in lies.as_object().into_iter().flatten() {
        match lie {
            Value::Null => drop(truth.as_object_mut().unwrap().remove(name)),
            lie => truth[name] = lie.clone(),
        }
    }
    truth
}

impl Fake {
    pub(crate) async fn start() -> Self {
        let key = Arc::new(SigningKey::generate("k1"));
        let lies = Arc::new(Mutex::new(Lies::default()));
        let heard = Arc::new(Mutex::new(Heard::default()));
        let origin = Arc::new(std::sync::OnceLock::<String>::new());

        let (own, said, hears) = (origin.clone(), lies.clone(), heard.clone());
        let discovery = move || {
            hears.lock().unwrap().discoveries += 1;
            let url = own.get().unwrap();
            let truth = json!({
                "issuer": url,
                "authorization_endpoint": format!("{url}/authorize?tenant=one"),
                "token_endpoint": format!("{url}/token"),
                "jwks_uri": format!("{url}/keys"),
                "userinfo_endpoint": format!("{url}/userinfo"),
                "code_challenge_methods_supported": ["S256"],
            });
            let answer = merged(truth, &said.lock().unwrap().discovery);
            async move { Json(answer) }
        };
        let (own, said, hears, signer) = (origin.clone(), lies.clone(), heard.clone(), key.clone());
        let token = move |headers: HeaderMap, body: String| {
            let mut heard = hears.lock().unwrap();
            let form = url::form_urlencoded::parse(body.as_bytes());
            heard.token_form = form.into_owned().collect();
            let sent = headers.get(header::AUTHORIZATION);
            heard.token_authorization = sent.map(|v| v.to_str().unwrap().to_string());
            let lies = said.lock().unwrap();
            let truth = json!({
                "iss": own.get().unwrap(), "aud": "mimicway", "sub": "s-1", "nonce": heard.nonce,
                "iat": now(), "exp": now() + 120, "preferred_username": "alice",
            });
            let of_the_code = serde_json::from_str(&heard.token_form["code"]).unwrap_or_default();
            let claims = merged(merged(truth, &lies.id_token), &of_the_code);
            let signed = signer.sign(&claims);
            let id_token = lies.raw_id_token.clone().unwrap_or(signed);
            let answer = match &lies.token_error {
                Some((status, error)) => (*status, Json(error.clone())),
                None => {
                    let tokens = json!({ "id_token": id_token, "access_token": "at", "token_type": "Bearer" });
                    (StatusCode::OK, Json(tokens))
                }
            };
            async move { answer }
        };
        let (said, hears) = (lies.clone(), heard.clone());
        let userinfo = move |headers: HeaderMap| {
            let sent = headers.get(header::AUTHORIZATION);
            let sent = sent.map(|v| v.to_str().unwrap().to_string());
            hears.lock().unwrap().userinfo_authorization = sent;
            let answer = merged(json!({ "sub": "s-1" }), &said.lock().unwrap().userinfo);
            async move { Json(answer) }
        };
        let jwk = key.jwk.clone();
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/token", post(token))
            .route("/userinfo", get(userinfo))
            .route(
                "/keys",
                get(move || async move { Json(json!({ "keys": [jwk] })) }),
            );
        let url = serve(app).await;
        origin.set(url.clone()).unwrap();
        Self {
            url,
            key,
            lies,
            heard,
        }
    }

    pub(crate) fn settings(&self, more: &[(&str, &str)]) -> Settings {
        settings(&self.url, more).unwrap()
    }

    pub(crate) fn client(&self, more: &[(&str, &str)]) -> OpenIdClient {
        OpenIdClient::open(self.settings(more), &temp_data_dir("openid")).unwrap()
    }

    /// A code whose ID token says this besides, for sign-ins that are under way at the same time.
    pub(crate) fn code_for(claims: &Value) -> String {
        claims.to_string()
    }

    pub(crate) fn lie(&self, lies: Lies) {
        *self.lies.lock().unwrap() = lies;
    }

    /// The whole way: the browser goes to the provider and comes back with a code.
    pub(crate) async fn sign_in(&self, client: &OpenIdClient) -> Result<SignedIn, NotSignedIn> {
        let (state, attempt) = self.go(client).await;
        client.finish("good", &state, &attempt).await
    }

    /// As far as the page of the provider, which notes the nonce. Gives the state it sends back, and the attempt.
    pub(crate) async fn go(&self, client: &OpenIdClient) -> (String, String) {
        let start = client.start().await.unwrap();
        let asked = asked(&start.url);
        self.heard.lock().unwrap().nonce = asked["nonce"].clone();
        (asked["state"].clone(), start.attempt)
    }
}

pub(crate) fn settings(issuer: &str, more: &[(&str, &str)]) -> Result<Settings, String> {
    let mut pairs = HashMap::from([
        ("OIDC_ISSUER", issuer),
        ("OIDC_CLIENT_ID", "mimicway"),
        ("OIDC_REDIRECT_URI", REDIRECT),
    ]);
    pairs.extend(more.iter().copied());
    Settings::read(|name| pairs.get(name).map(|value| value.to_string()))
}

pub(crate) fn asked(url: &str) -> HashMap<String, String> {
    Url::parse(url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}
