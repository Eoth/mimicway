use crate::auth::keys::AuthError;
use crate::auth::sessions::Person;
use crate::auth::tokens::{self, ApiToken, ApiTokens, Scope};
use crate::auth::{AuthConfig, SignIn};
use crate::i18n::tr;
use crate::store::audit::{self, Who};
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::sync::Arc;

pub(super) const ANONYMOUS: &str = "anonymous";

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub username: String,
    pub is_super_admin: bool,
    /// The API token this is, rather than a person (`auth::tokens`): it alone says which groups are open.
    pub token: Option<ApiToken>,
}

impl AuthUser {
    pub fn anonymous() -> Self {
        Self {
            username: ANONYMOUS.into(),
            is_super_admin: true,
            token: None,
        }
    }

    /// The name is for the logs and the counts of calls: no right is ever read from it.
    fn of_token(token: ApiToken) -> Self {
        Self {
            username: format!("token:{}", token.name),
            is_super_admin: token.scope == Scope::Admin,
            token: Some(token),
        }
    }

    /// The same user now: `None` when it is an API token that opens nothing any more.
    pub(crate) fn still(self, api_tokens: &ApiTokens) -> Option<Self> {
        match &self.token {
            Some(token) => api_tokens.still(token).map(Self::of_token),
            None => Some(self),
        }
    }

    /// Whether a token named this user. A realm user called "anonymous" reads as no one, which only changes what its
    /// calls are counted under (`server::rate_limits`).
    pub(crate) fn signed_in(&self) -> bool {
        self.username != ANONYMOUS
    }
}

/// The routes that read although they are asked by POST, because the question is in a body. A route left out is refused
/// to a token that only reads.
const READ_BY_POST: [&str; 9] = [
    "/api/verify",
    "/api/rule-test",
    "/api/rule-explanation",
    "/api/rule-conflicts",
    "/api/config/compare",
    "/api/import/openapi",
    "/api/import/wsdl",
    "/api/script/validate",
    // Ends the session of a person, and does nothing to a token.
    "/api/auth/logout",
];

fn only_reads(method: &Method, path: &str) -> bool {
    method.is_safe() || (method == Method::POST && READ_BY_POST.contains(&path))
}

/// Unlike the token of a person, it says that it expired: whoever holds the secret is not told anything of use to
/// another, and the log of a CI job names what to do.
fn refused_token(why: tokens::Refused) -> Response {
    let said = match why {
        tokens::Refused::Unknown => tr("This API token does not exist, or was revoked.", &[]),
        tokens::Refused::Expired => tr("This API token has expired.", &[]),
    };
    let said = axum::Json(serde_json::json!({ "error": said }));
    (StatusCode::UNAUTHORIZED, said).into_response()
}

/// Judges an API token or a session again once the body of its call has come, which takes as long as the caller wants: a
/// token revoked meanwhile, or that lost a group, does nothing more, nor does a session that ended. What the call then
/// changes is its user's in the audit log.
pub async fn still_opens(
    State((api_tokens, sign_in)): State<(ApiTokens, Option<Arc<SignIn>>)>,
    mut req: Request<Body>,
    next: Next,
) -> Response {
    let user = req.extensions().get::<AuthUser>();
    if let Some(user) = user.filter(|user| user.signed_in()) {
        let secret = bearer(&req).unwrap_or_default();
        if user.token.is_some() {
            match api_tokens.check(&secret) {
                Ok(token) => drop(req.extensions_mut().insert(AuthUser::of_token(token))),
                Err(why) => return refused_token(why),
            }
        } else if let Some(SignIn::Redirect(openid)) = sign_in.as_deref()
            && openid.sessions.check(&secret).is_none()
        {
            return refused_person();
        }
    }
    if only_reads(req.method(), &format!("/api{}", req.uri().path())) {
        return next.run(req).await;
    }
    let who = req.extensions().get::<AuthUser>();
    let who = who.map_or(Who::Anonymous, |user| Who::of(user, sign_in.is_some()));
    let via = format!("{} /api{}", req.method(), req.uri().path());
    audit::acting(who, via, next.run(req)).await
}

fn refused_person() -> Response {
    let said = tr("Invalid or expired token.", &[]);
    let said = axum::Json(serde_json::json!({ "error": said }));
    (StatusCode::UNAUTHORIZED, said).into_response()
}

fn bearer(req: &Request<Body>) -> Option<String> {
    let header = req.headers().get("authorization")?.to_str().ok()?;
    header.strip_prefix("Bearer ").map(String::from)
}

pub async fn auth_middleware(
    auth_config: AuthConfig,
    sign_in: Option<Arc<SignIn>>,
    api_tokens: ApiTokens,
    mut req: Request<Body>,
    next: Next,
) -> Response {
    let path = req.uri().path().to_string();

    let no_auth_paths = [
        "/api/health",
        "/api/auth/status",
        "/api/auth/login",
        "/api/auth/validate",
        "/api/auth/start",
        "/api/auth/finish",
    ];
    // Only the management API is protected. Every other path is either the SPA shell, which must load without a
    // token to show the login screen, or traffic of the mocked/proxied services: that traffic comes from the
    // applications under test, which hold no Mimicway token, and a token required here would then be forwarded
    // to the real backend by the proxy.
    if !crate::server::validation::is_management_api_route(&path)
        || no_auth_paths.iter().any(|p| path == *p)
    {
        req.extensions_mut().insert(AuthUser::anonymous());
        return next.run(req).await;
    }

    if !auth_config.enabled {
        req.extensions_mut().insert(AuthUser::anonymous());
        return next.run(req).await;
    }

    let Some(sign_in) = sign_in else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };

    let Some(token) = bearer(&req) else {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({"error": tr("Missing token.", &[])})),
        )
            .into_response();
    };

    if token.starts_with(tokens::PREFIX) {
        let token = match api_tokens.check(&token) {
            Ok(token) => token,
            Err(why) => return refused_token(why),
        };
        if token.scope == Scope::Read && !only_reads(req.method(), &path) {
            let said = tr("This API token only reads.", &[]);
            let said = axum::Json(serde_json::json!({ "error": said }));
            return (StatusCode::FORBIDDEN, said).into_response();
        }
        req.extensions_mut().insert(AuthUser::of_token(token));
        return next.run(req).await;
    }

    let person = match &*sign_in {
        SignIn::Password(keycloak) => {
            let username = keycloak.validate_token(&token).await;
            username.map(|username| Person {
                username,
                is_super_admin: false,
            })
        }
        // A session of Mimicway's own, never a token of the provider: one issued for another use would open the API.
        SignIn::Redirect(openid) => openid.sessions.check(&token).ok_or(AuthError::TokenExpired),
    };
    match person {
        Ok(person) => {
            let is_super_admin =
                person.is_super_admin || auth_config.is_super_admin(&person.username);
            req.extensions_mut().insert(AuthUser {
                username: person.username,
                is_super_admin,
                token: None,
            });
            next.run(req).await
        }
        // The details stay in the log: they would tell a caller how its token was judged, and expose
        // Keycloak's internal address when it is unreachable.
        Err(AuthError::ProviderUnavailable(detail)) => {
            tracing::warn!(error = %detail, "token not checked: provider unavailable");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                axum::Json(
                    serde_json::json!({"error": tr("Authentication service unavailable.", &[])}),
                ),
            )
                .into_response()
        }
        Err(e) => {
            tracing::debug!(error = %e, "token validation failed");
            refused_person()
        }
    }
}

// Each branch of the middleware, through the real router on a real port, as it runs in production.
// Valid tokens are real JWTs signed by the fake realm of `auth::test_realm`, which publishes its keys like
// Keycloak does.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::test_realm::FakeRealm;
    use crate::auth::{Provider, keycloak};

    fn enabled_auth_config(keycloak_url: String, super_admins: Vec<String>) -> AuthConfig {
        AuthConfig {
            enabled: true,
            provider: Some(Arc::new(Provider::Keycloak(keycloak::Settings {
                url: keycloak_url,
                realm: "test-realm".into(),
                client_id: "mimicway".into(),
                issuer: String::new(),
            }))),
            super_admins,
            ..Default::default()
        }
    }

    /// Authentication on, and nobody to ask: a state that the settings never give.
    fn no_provider() -> AuthConfig {
        AuthConfig {
            enabled: true,
            ..Default::default()
        }
    }

    async fn spawn_test_app(auth_config: AuthConfig) -> String {
        spawn_test_app_with_config(auth_config, crate::models::MockConfig::empty()).await
    }

    async fn spawn_test_app_with_config(
        auth_config: AuthConfig,
        config: crate::models::MockConfig,
    ) -> String {
        let data_dir = crate::server::test_support::temp_data_dir("auth-mw-test");
        std::fs::create_dir_all(&data_dir).unwrap();
        let store = crate::store::MockStore::new(data_dir.join("mock-config.yaml")).unwrap();
        store.replace(config).await.unwrap();
        store.flush().await;

        #[cfg(feature = "messaging-kafka")]
        let messaging = crate::messaging::MessagingState {
            message_log: crate::messaging::message_log::MessageLog::new(),
            reply_topic: None,
            publisher: crate::messaging::consumer::Publisher::None,
        };
        #[cfg(feature = "tcp-mock")]
        let tcp_runtime =
            crate::tcp::TcpRuntime::load_and_spawn(&data_dir, crate::tcp::LOOPBACK).await;
        let sign_in = SignIn::open(&auth_config, &data_dir).unwrap();
        let state = crate::server::AppState {
            store,
            proxy: crate::engine::ProxyClient::new(),
            sequences: Default::default(),
            request_log: crate::server::request_log::RequestLog::new(),
            states: Default::default(),
            collections: Default::default(),
            situations: Default::default(),
            call_limits: Default::default(),
            callbacks: Default::default(),
            auth_config,
            sign_in,
            api_tokens: Default::default(),
            script_engine: crate::engine::script::ScriptEngine::new(),
            ping_cache: crate::server::ping::PingCache::new(),
            observation: crate::server::observation::ObservationState::new(),
            #[cfg(feature = "messaging-kafka")]
            messaging,
            #[cfg(feature = "tcp-mock")]
            tcp_runtime,
        };
        let app = crate::server::build_router(state, &data_dir);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://127.0.0.1:{port}/api")
    }

    #[tokio::test]
    async fn missing_token_rejected_on_protected_route() {
        // No Authorization header on a protected route: 401, without asking Keycloak anything.
        let realm = FakeRealm::start().await;
        let auth_config = realm.auth_config(vec![]);
        let base = spawn_test_app(auth_config).await;

        let client = reqwest::Client::new();
        let resp = client.get(format!("{base}/services")).send().await.unwrap();
        assert_eq!(resp.status().as_u16(), 401);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["error"], "Missing token.");
    }

    #[tokio::test]
    async fn non_bearer_scheme_treated_as_missing_token() {
        // Another scheme than Bearer (Basic, for instance) counts as no token.
        let realm = FakeRealm::start().await;
        let auth_config = realm.auth_config(vec![]);
        let base = spawn_test_app(auth_config).await;

        let client = reqwest::Client::new();
        let resp = client
            .get(format!("{base}/services"))
            .header("authorization", "Basic dXNlcjpwYXNz")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 401);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["error"], "Missing token.");
    }

    #[tokio::test]
    async fn invalid_token_rejected() {
        // An invalid token: 401, without saying why.
        let realm = FakeRealm::start().await;
        let auth_config = realm.auth_config(vec![]);
        let base = spawn_test_app(auth_config).await;

        let client = reqwest::Client::new();
        let resp = client
            .get(format!("{base}/services"))
            .header("authorization", "Bearer wrong-token")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 401);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["error"], "Invalid or expired token.");
    }

    #[tokio::test]
    async fn unreachable_keycloak_answers_503_without_internal_details() {
        let auth_config = enabled_auth_config("http://127.0.0.1:1".into(), vec![]);
        let base = spawn_test_app(auth_config).await;
        let token = crate::auth::test_realm::SigningKey::generate("k1")
            .sign(&serde_json::json!({"preferred_username": "alice"}));
        let resp = reqwest::Client::new()
            .get(format!("{base}/services"))
            .header("authorization", format!("Bearer {token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 503);
        assert!(!resp.text().await.unwrap().contains("127.0.0.1"));
    }

    #[tokio::test]
    async fn valid_token_injects_authuser_readable_by_next_handler() {
        // A valid token: the handlers receive the user it names (GET /api/auth/me echoes it back).
        let realm = FakeRealm::start().await;
        let auth_config = realm.auth_config(vec!["alice".into()]);
        let base = spawn_test_app(auth_config).await;

        let client = reqwest::Client::new();
        let resp = client
            .get(format!("{base}/auth/me"))
            .header(
                "authorization",
                format!("Bearer {}", realm.token_for("alice")),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["username"], "alice");
        assert_eq!(body["is_super_admin"], true);
    }

    #[tokio::test]
    async fn bypass_routes_accessible_without_any_token() {
        // The routes open without a token answer even with no Keycloak client at all, which proves they are let
        // through before anything depends on Keycloak (they would answer 500 otherwise).
        let auth_config = no_provider();
        let base = spawn_test_app(auth_config).await;
        let client = reqwest::Client::new();

        let health = client.get(format!("{base}/health")).send().await.unwrap();
        assert_eq!(
            health.status().as_u16(),
            200,
            "/api/health must not require a token"
        );

        let status = client
            .get(format!("{base}/auth/status"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            status.status().as_u16(),
            200,
            "/api/auth/status must not require a token"
        );

        // Login and validate reach their handler, which then fails for another reason (no Keycloak client): what
        // matters is the absence of the middleware's 401.
        let login = client
            .post(format!("{base}/auth/login"))
            .json(&serde_json::json!({"username": "u", "password": "p"}))
            .send()
            .await
            .unwrap();
        assert_eq!(
            login.status().as_u16(),
            400,
            "/api/auth/login must not require a token (it then fails on the missing Keycloak client, not on the token)"
        );

        let validate = client
            .post(format!("{base}/auth/validate"))
            .json(&serde_json::json!({"token": "whatever"}))
            .send()
            .await
            .unwrap();
        assert_eq!(
            validate.status().as_u16(),
            400,
            "/api/auth/validate must not require a token"
        );
    }

    #[tokio::test]
    async fn static_asset_routes_accessible_without_any_token() {
        // The UI's own files load without a token, or a browser would never get the login screen. The test serves
        // an empty directory, so the files answer 404: what matters is that the middleware does not answer 401.
        let auth_config = no_provider();
        let base = spawn_test_app(auth_config).await;
        let root = base.trim_end_matches("/api");
        let client = reqwest::Client::new();

        for path in ["/", "/index.html", "/assets/main.js", "/favicon.ico"] {
            let resp = client.get(format!("{root}{path}")).send().await.unwrap();
            assert_ne!(
                resp.status().as_u16(),
                401,
                "the UI file {path} must never require a token"
            );
        }
    }

    #[tokio::test]
    async fn static_asset_bypass_does_not_widen_api_protection() {
        // Letting the UI's files through never opens another /api route.
        let realm = FakeRealm::start().await;
        let auth_config = realm.auth_config(vec![]);
        let base = spawn_test_app(auth_config).await;
        let client = reqwest::Client::new();

        let resp = client.get(format!("{base}/services")).send().await.unwrap();
        assert_eq!(
            resp.status().as_u16(),
            401,
            "/api/services must stay protected although the UI files are open"
        );
    }

    #[tokio::test]
    async fn the_version_is_told_only_to_a_signed_in_caller() {
        // A version is of no use to an anonymous caller but for choosing an attack: unlike /api/health, which a
        // probe reads without a token and which therefore never names it, /api/version needs one.
        let realm = FakeRealm::start().await;
        let auth_config = realm.auth_config(vec![]);
        let base = spawn_test_app(auth_config).await;
        let client = reqwest::Client::new();

        let anonymous = client.get(format!("{base}/version")).send().await.unwrap();
        assert_eq!(anonymous.status().as_u16(), 401);
        assert!(
            !anonymous
                .text()
                .await
                .unwrap()
                .contains(env!("CARGO_PKG_VERSION"))
        );

        let health: serde_json::Value = client
            .get(format!("{base}/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(health.get("version").is_none());

        let signed_in = client
            .get(format!("{base}/version"))
            .header(
                "authorization",
                format!("Bearer {}", realm.token_for("alice")),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(signed_in.status().as_u16(), 200);
        let body: serde_json::Value = signed_in.json().await.unwrap();
        assert_eq!(
            body,
            serde_json::json!({ "version": env!("CARGO_PKG_VERSION") })
        );
    }

    #[tokio::test]
    async fn auth_disabled_injects_anonymous_super_admin() {
        // Authentication off: every route, /api/auth/me included, gets the anonymous super-admin.
        let base = spawn_test_app(AuthConfig::default()).await;
        let client = reqwest::Client::new();
        let resp = client.get(format!("{base}/auth/me")).send().await.unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["username"], "anonymous");
        assert_eq!(body["is_super_admin"], true);
    }

    #[tokio::test]
    async fn misconfigured_auth_without_keycloak_fails_closed() {
        // Authentication on but no Keycloak client (an inconsistent state): fail closed with 500, before even
        // looking for a token, rather than let the request through.
        let auth_config = no_provider();
        let base = spawn_test_app(auth_config).await;
        let client = reqwest::Client::new();
        let resp = client.get(format!("{base}/services")).send().await.unwrap();
        assert_eq!(resp.status().as_u16(), 500);
    }

    #[tokio::test]
    async fn mocked_service_traffic_needs_no_token_while_the_api_still_does() {
        // The applications under test call the mocks with their own credentials (or none): requiring a Mimicway
        // token there broke every mock as soon as authentication was enabled, and would have forwarded that token
        // to the real backend on proxied rules.
        let service: crate::models::Service = serde_json::from_value(serde_json::json!({
            "name": "orders", "listen_path": "", "real_target_url": "", "is_mocked": true,
            "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto",
            "rules": [{
                "name": "list", "method": "GET", "sub_path": null, "action": "mock",
                "script": null,
                "conditions": {"all_of": [], "any_of": []},
                "response": {"status": 200, "headers": [], "body": [{"type": "Literal", "value": "mocked"}]}
            }]
        }))
        .unwrap();
        let realm = FakeRealm::start().await;
        let auth_config = realm.auth_config(vec![]);
        let config = crate::models::MockConfig {
            services: vec![service],
            groups: vec![],
        };
        let base = spawn_test_app_with_config(auth_config, config).await;
        let root = base.trim_end_matches("/api");
        let client = reqwest::Client::new();

        let mocked = client
            .get(format!("{root}/orders/list"))
            .send()
            .await
            .unwrap();
        assert_eq!(mocked.status().as_u16(), 200);
        assert_eq!(mocked.text().await.unwrap(), "mocked");

        for api in ["/api/services", "/API/services"] {
            let resp = client.get(format!("{root}{api}")).send().await.unwrap();
            assert_ne!(resp.status().as_u16(), 200, "{api} must stay protected");
        }
    }
}
