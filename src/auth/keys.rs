//! Tokens checked here, against the keys their issuer publishes (JWKS): signature with an asymmetric algorithm, issuer,
//! expiry. What a token is for is left to whoever asks (`auth::keycloak`, `auth::openid`).
use jsonwebtoken::jwk::{AlgorithmParameters, Jwk, PublicKeyUse};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

/// The asymmetric algorithms a provider can sign tokens with. HMAC and `none` are refused, so a token can never be
/// checked against a key that its sender could also hold.
const ACCEPTED_ALGORITHMS: &[Algorithm] = &[
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];
const JWKS_TTL: Duration = Duration::from_secs(300);
/// Minimum delay between two key-set fetches triggered by an unknown key id (what a key rotation looks like), and
/// between two fetches of a set found empty, so that tokens carrying made-up key ids cannot turn each request into
/// a call to the provider.
const JWKS_REFETCH_COOLDOWN: Duration = Duration::from_secs(30);
/// What is read of an answer of the provider: a key set, a discovery document or the claims of a person take a few
/// kilobytes.
const MAX_ANSWER: usize = 1024 * 1024;

#[derive(Debug)]
pub enum AuthError {
    InvalidCredentials,
    TokenExpired,
    TokenInvalid(String),
    ProviderUnavailable(String),
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuthError::InvalidCredentials => write!(f, "invalid credentials"),
            AuthError::TokenExpired => write!(f, "token expired"),
            AuthError::TokenInvalid(msg) => write!(f, "invalid token: {msg}"),
            AuthError::ProviderUnavailable(msg) => write!(f, "provider unavailable: {msg}"),
        }
    }
}

/// Bounded so that a slow or unreachable provider fails the request instead of holding it forever. No redirect is
/// followed: a 307 would send a password or a code again, to whatever address it names.
pub fn http_client() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
}

pub fn unavailable(error: reqwest::Error) -> AuthError {
    AuthError::ProviderUnavailable(error.to_string())
}

/// The body of an answer, refused past `MAX_ANSWER`.
pub async fn body_of(mut answer: reqwest::Response) -> Result<Vec<u8>, AuthError> {
    let mut body = Vec::new();
    while let Some(piece) = answer.chunk().await.map_err(unavailable)? {
        if body.len() + piece.len() > MAX_ANSWER {
            return Err(AuthError::ProviderUnavailable(format!(
                "an answer of more than {MAX_ANSWER} bytes"
            )));
        }
        body.extend_from_slice(&piece);
    }
    Ok(body)
}

/// What is wrong with the answer is said without a value of it, which may be a token.
pub async fn json_of<T: DeserializeOwned>(answer: reqwest::Response) -> Result<T, AuthError> {
    serde_json::from_slice(&body_of(answer).await?).map_err(|e| {
        let said = e.to_string();
        let missing = said.starts_with("missing field").then_some(said);
        AuthError::ProviderUnavailable(format!(
            "an answer that cannot be read: {}",
            missing.unwrap_or_else(|| {
                format!(
                    "not the JSON expected, at line {} column {}",
                    e.line(),
                    e.column()
                )
            })
        ))
    })
}

/// The keys published at one address, kept for a while.
#[derive(Clone)]
pub struct KeySet {
    http: reqwest::Client,
    cached: Arc<RwLock<Cached>>,
}

#[derive(Default)]
struct Cached {
    /// Where the keys were read: those of another address are never used.
    url: String,
    keys: Vec<Jwk>,
    fetched_at: Option<Instant>,
    refetched_for_unknown_key_at: Option<Instant>,
}

impl KeySet {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            cached: Arc::default(),
        }
    }

    /// The claims of a token that `issuer` signed with a key published at `url`, and that has not expired. The audience
    /// is left to the caller.
    pub async fn claims<C: DeserializeOwned>(
        &self,
        token: &str,
        url: &str,
        issuer: &str,
    ) -> Result<C, AuthError> {
        let header = jsonwebtoken::decode_header(token)
            .map_err(|e| AuthError::TokenInvalid(format!("malformed: {e}")))?;
        if !ACCEPTED_ALGORITHMS.contains(&header.alg) {
            return Err(AuthError::TokenInvalid(format!(
                "algorithm {:?} not accepted",
                header.alg
            )));
        }
        let key = self
            .verification_key(url, header.kid.as_deref(), header.alg)
            .await?;

        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[issuer]);
        // The library checks `iss` only when the token holds one: without this, a token of the same keys that names no
        // issuer would pass.
        validation.set_required_spec_claims(&["exp", "iss"]);
        validation.validate_aud = false;
        validation.validate_nbf = true;
        let data = decode::<C>(token, &key, &validation).map_err(|e| match e.kind() {
            jsonwebtoken::errors::ErrorKind::ExpiredSignature => AuthError::TokenExpired,
            _ => AuthError::TokenInvalid(e.to_string()),
        })?;
        Ok(data.claims)
    }

    async fn verification_key(
        &self,
        url: &str,
        kid: Option<&str>,
        alg: Algorithm,
    ) -> Result<DecodingKey, AuthError> {
        self.refresh(url, false).await?;
        if let Some(key) = self.find(kid, alg).await {
            return key;
        }
        if self.refresh(url, true).await?
            && let Some(key) = self.find(kid, alg).await
        {
            return key;
        }
        Err(AuthError::TokenInvalid(
            "no published key matches it".into(),
        ))
    }

    async fn find(
        &self,
        kid: Option<&str>,
        alg: Algorithm,
    ) -> Option<Result<DecodingKey, AuthError>> {
        let cached = self.cached.read().await;
        let jwk = match kid {
            Some(kid) => cached
                .keys
                .iter()
                .find(|k| k.common.key_id.as_deref() == Some(kid))?,
            None => cached.keys.iter().find(|k| key_fits(k, alg))?,
        };
        if !key_fits(jwk, alg) {
            return Some(Err(AuthError::TokenInvalid(
                "its key does not match its algorithm".into(),
            )));
        }
        Some(DecodingKey::from_jwk(jwk).map_err(|e| AuthError::TokenInvalid(e.to_string())))
    }

    /// Fetches the key set when the cached one is too old, or, when `unknown_key` is set, unless such a fetch already
    /// happened within the cooldown. Returns whether a fetch happened.
    async fn refresh(&self, url: &str, unknown_key: bool) -> Result<bool, AuthError> {
        {
            let cached = self.cached.read().await;
            let recent = |at: Option<Instant>, max_age| at.is_some_and(|t| t.elapsed() < max_age);
            let up_to_date = if unknown_key {
                recent(cached.refetched_for_unknown_key_at, JWKS_REFETCH_COOLDOWN)
            } else if cached.keys.is_empty() {
                recent(cached.fetched_at, JWKS_REFETCH_COOLDOWN)
            } else {
                recent(cached.fetched_at, JWKS_TTL)
            };
            if cached.url == url && up_to_date {
                return Ok(false);
            }
        }
        let keys = self.fetch(url).await?;
        let mut cached = self.cached.write().await;
        cached.url = url.into();
        cached.keys = keys;
        cached.fetched_at = Some(Instant::now());
        if unknown_key {
            cached.refetched_for_unknown_key_at = cached.fetched_at;
        }
        Ok(true)
    }

    pub(super) async fn fetch(&self, url: &str) -> Result<Vec<Jwk>, AuthError> {
        let answer = self.http.get(url).send().await.map_err(unavailable)?;
        if !answer.status().is_success() {
            return Err(AuthError::ProviderUnavailable(format!(
                "key set fetch failed: {}",
                answer.status()
            )));
        }
        let set: serde_json::Value = json_of(answer).await?;
        // One key per entry, skipping the ones this library cannot read (a new key type, an unknown algorithm):
        // a single unreadable key must not make every token of the provider unverifiable.
        let keys = set
            .get("keys")
            .and_then(|k| k.as_array())
            .map(|keys| {
                keys.iter()
                    .filter_map(|k| match serde_json::from_value::<Jwk>(k.clone()) {
                        Ok(jwk) => Some(jwk),
                        Err(e) => {
                            tracing::debug!(error = %e, "skipping an unreadable key of the published key set");
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(keys)
    }
}

/// A signing key of the right family for `alg`; encryption keys and symmetric keys never qualify.
fn key_fits(jwk: &Jwk, alg: Algorithm) -> bool {
    use Algorithm::*;
    let family = matches!(
        (&jwk.algorithm, alg),
        (
            AlgorithmParameters::RSA(_),
            RS256 | RS384 | RS512 | PS256 | PS384 | PS512
        ) | (AlgorithmParameters::EllipticCurve(_), ES256 | ES384)
            | (AlgorithmParameters::OctetKeyPair(_), EdDSA)
    );
    family && jwk.common.public_key_use != Some(PublicKeyUse::Encryption)
}
