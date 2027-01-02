//! Keycloak client: password login (for the UI's login form) and local validation of access tokens.
//!
//! Tokens are only ever validated locally, against the realm's published keys (`auth::keys`), then for the client the
//! token was issued for. There is no fallback to Keycloak's `userinfo` endpoint: that endpoint accepts a token issued to
//! *any* client of the realm, so a fallback turns every local refusal (another client's token, for one) into an
//! acceptance, and it makes every invalid token cost a call to Keycloak.
use crate::auth::keys::{AuthError, KeySet, body_of, http_client, json_of, unavailable};
use serde::Deserialize;

/// The `KEYCLOAK_*` variables.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub url: String,
    pub realm: String,
    pub client_id: String,
    /// Expected `iss` of the tokens; empty means the realm URL derived from `url` (`KEYCLOAK_ISSUER`).
    pub issuer: String,
}

#[derive(Clone)]
pub struct KeycloakClient {
    http: reqwest::Client,
    settings: Settings,
    keys: KeySet,
}

#[derive(Debug, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: u64,
}

#[derive(Debug, Deserialize)]
struct KeycloakClaims {
    preferred_username: String,
    #[serde(default)]
    azp: Option<String>,
    #[serde(default)]
    aud: Option<Audience>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl KeycloakClaims {
    /// Keycloak names the client that requested a token in `azp` and lists in `aud` the clients it is meant for
    /// (often only `account`, unless an audience mapper is configured): either one naming this client will do.
    fn is_for(&self, client_id: &str) -> bool {
        let in_audience = match &self.aud {
            Some(Audience::One(aud)) => aud == client_id,
            Some(Audience::Many(auds)) => auds.iter().any(|a| a == client_id),
            None => false,
        };
        in_audience || self.azp.as_deref() == Some(client_id)
    }
}

impl KeycloakClient {
    pub fn new(settings: Settings) -> Self {
        let http = http_client().build().unwrap_or_default();
        Self {
            keys: KeySet::new(http.clone()),
            http,
            settings,
        }
    }

    pub fn realm_url(&self) -> String {
        format!(
            "{}/realms/{}",
            self.settings.url.trim_end_matches('/'),
            self.settings.realm
        )
    }

    fn token_url(&self) -> String {
        format!("{}/protocol/openid-connect/token", self.realm_url())
    }

    fn certs_url(&self) -> String {
        format!("{}/protocol/openid-connect/certs", self.realm_url())
    }

    /// `KEYCLOAK_ISSUER` when Keycloak issues tokens under another URL than the one Mimicway reaches it through
    /// (a public hostname in front of an in-cluster service, for instance); the realm URL otherwise.
    fn issuer(&self) -> String {
        if self.settings.issuer.is_empty() {
            self.realm_url()
        } else {
            self.settings.issuer.clone()
        }
    }

    pub async fn login(&self, username: &str, password: &str) -> Result<TokenResponse, AuthError> {
        let params = [
            ("grant_type", "password"),
            ("client_id", &self.settings.client_id),
            ("username", username),
            ("password", password),
        ];

        let res = self
            .http
            .post(self.token_url())
            .form(&params)
            .send()
            .await
            .map_err(unavailable)?;

        if res.status() == reqwest::StatusCode::UNAUTHORIZED
            || res.status() == reqwest::StatusCode::BAD_REQUEST
        {
            return Err(AuthError::InvalidCredentials);
        }

        if !res.status().is_success() {
            let status = res.status();
            let body = body_of(res).await.unwrap_or_default();
            let body = String::from_utf8_lossy(&body);
            return Err(AuthError::ProviderUnavailable(format!("{status}: {body}")));
        }

        json_of(res).await
    }

    pub async fn refresh(&self, refresh_token: &str) -> Result<TokenResponse, AuthError> {
        let params = [
            ("grant_type", "refresh_token"),
            ("client_id", &self.settings.client_id),
            ("refresh_token", refresh_token),
        ];

        let res = self
            .http
            .post(self.token_url())
            .form(&params)
            .send()
            .await
            .map_err(unavailable)?;

        if !res.status().is_success() {
            return Err(AuthError::TokenExpired);
        }

        json_of(res).await
    }

    /// The `preferred_username` of a valid access token issued by the realm to this client.
    pub async fn validate_token(&self, token: &str) -> Result<String, AuthError> {
        let claims: KeycloakClaims = self
            .keys
            .claims(token, &self.certs_url(), &self.issuer())
            .await?;
        if !claims.is_for(&self.settings.client_id) {
            return Err(AuthError::TokenInvalid(
                "issued for another client of the realm".into(),
            ));
        }
        Ok(claims.preferred_username)
    }
}

#[cfg(test)]
mod tests;
