//! Signing in: with a password typed here, which Keycloak judges (`auth::keycloak`), or on the page of the provider
//! (`auth::openid`, decision 8). The settings turn one of the two on, and the routes of the other then answer no one.
use super::{AppError, JsonBody};
use crate::auth::SignIn;
use crate::auth::accounts::Taken;
use crate::auth::keycloak::KeycloakClient;
use crate::auth::keys::AuthError;
use crate::auth::openid::{NotSignedIn, OpenIdClient, SignedIn, Start};
use crate::auth::sessions::{LIFE_MS, PREFIX, Person};
use crate::i18n::tr;
use crate::server::AppState;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
pub(super) struct Status {
    enabled: bool,
    show_reset_button: bool,
    /// The host of the provider whose page people sign in on; `null` when they type a password here.
    provider: Option<String>,
}

pub(super) async fn status(State(state): State<AppState>) -> Json<Status> {
    Json(Status {
        enabled: state.auth_config.enabled,
        show_reset_button: state.auth_config.show_reset_button,
        provider: match state.sign_in.as_deref() {
            Some(SignIn::Redirect(openid)) => Some(openid.settings().provider_host()),
            _ => None,
        },
    })
}

#[derive(Serialize)]
pub(super) struct LoggedIn {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
    username: String,
    is_super_admin: bool,
}

fn keycloak(state: &AppState) -> Result<&KeycloakClient, AppError> {
    match state.sign_in.as_deref() {
        Some(SignIn::Password(keycloak)) => Ok(keycloak),
        Some(SignIn::Redirect(_)) => Err(AppError::Validation(tr(
            "No password is typed here: people sign in on the page of their identity provider.",
            &[],
        ))),
        None => Err(no_provider(state)),
    }
}

fn openid(state: &AppState) -> Result<&OpenIdClient, AppError> {
    match state.sign_in.as_deref() {
        Some(SignIn::Redirect(openid)) => Ok(openid),
        Some(SignIn::Password(_)) => Err(AppError::Validation(tr(
            "People sign in here with a password: no page of an identity provider is configured.",
            &[],
        ))),
        None => Err(no_provider(state)),
    }
}

fn no_provider(state: &AppState) -> AppError {
    AppError::Validation(match state.auth_config.enabled {
        true => tr("Authentication is not configured.", &[]),
        false => tr("Authentication is not enabled.", &[]),
    })
}

#[derive(Deserialize)]
pub(super) struct Password {
    username: String,
    password: String,
}

pub(super) async fn login(
    State(state): State<AppState>,
    JsonBody(asked): JsonBody<Password>,
) -> Result<Json<LoggedIn>, AppError> {
    let keycloak = keycloak(&state)?;
    let tokens = keycloak
        .login(&asked.username, &asked.password)
        .await
        .map_err(|e| match e {
            AuthError::InvalidCredentials => AppError::Unauthorized,
            other => {
                tracing::warn!(error = %other, "login: Keycloak unavailable");
                AppError::Unavailable
            }
        })?;
    // The identity is the one Keycloak put in the token (it normalizes user names), checked the way every API
    // call will check it: a token refused here (wrong KEYCLOAK_ISSUER or client) would be refused right after.
    let username = keycloak
        .validate_token(&tokens.access_token)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "login: Keycloak issued a token that Mimicway refuses (check KEYCLOAK_ISSUER and KEYCLOAK_CLIENT_ID)");
            match e {
                AuthError::ProviderUnavailable(_) => AppError::Unavailable,
                _ => AppError::Unauthorized,
            }
        })?;
    Ok(Json(LoggedIn {
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        expires_in: tokens.expires_in,
        is_super_admin: state.auth_config.is_super_admin(&username),
        username,
    }))
}

#[derive(Deserialize)]
pub(super) struct Token {
    token: String,
}

pub(super) async fn validate_token(
    State(state): State<AppState>,
    JsonBody(asked): JsonBody<Token>,
) -> Result<Json<LoggedIn>, AppError> {
    let username = keycloak(&state)?.validate_token(&asked.token).await;
    let username = username.map_err(|e| match e {
        AuthError::ProviderUnavailable(_) => AppError::Unavailable,
        _ => AppError::Unauthorized,
    })?;
    Ok(Json(LoggedIn {
        access_token: asked.token,
        refresh_token: None,
        expires_in: 0,
        is_super_admin: state.auth_config.is_super_admin(&username),
        username,
    }))
}

/// An answer that opens something is kept by no cache on the way.
type Unkept<T> = ([(header::HeaderName, &'static str); 1], Json<T>);

fn unkept<T>(answer: T) -> Unkept<T> {
    ([(header::CACHE_CONTROL, "no-store")], Json(answer))
}

/// Where the browser goes to sign in, and what it keeps meanwhile.
pub(super) async fn start(State(state): State<AppState>) -> Result<Unkept<Start>, AppError> {
    let start = openid(&state)?.start().await.map_err(|error| {
        tracing::warn!(%error, "nobody can sign in: the OpenID provider cannot be used");
        AppError::Unavailable
    })?;
    Ok(unkept(start))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Return {
    code: String,
    state: String,
    attempt: String,
}

/// Opens the session of whoever comes back from the provider.
pub(super) async fn finish(
    State(state): State<AppState>,
    JsonBody(back): JsonBody<Return>,
) -> Result<Unkept<LoggedIn>, AppError> {
    let openid = openid(&state)?;
    let found = openid.finish(&back.code, &back.state, &back.attempt).await;
    let SignedIn { mut person, sub } = found.map_err(refused)?;
    person.is_super_admin |= state.auth_config.is_super_admin(&person.username);

    let session = match open_session(&state, openid, person.clone(), sub).await {
        Ok(session) => session.ok_or(AppError::Unavailable)?,
        Err(Taken) => {
            tracing::warn!(user = %person.username, "sign-in refused: the name belongs to another account of the provider");
            return Err(AppError::NotSignedIn(
                StatusCode::FORBIDDEN,
                tr(
                    "The name \"{0}\" is the one of another account, which signed in here before you. If that person left, ask an administrator to take the name out of the groups, sign in, then have it added again.",
                    &[&person.username],
                ),
            ));
        }
    };
    tracing::info!(user = %person.username, super_admin = person.is_super_admin, "signed in");
    Ok(unkept(LoggedIn {
        access_token: session,
        refresh_token: None,
        expires_in: LIFE_MS / 1000,
        username: person.username,
        is_super_admin: person.is_super_admin,
    }))
}

/// The session of `person`, `None` when the system gives no random numbers. One at a time, and as one step: the groups are
/// read, the name taken, the sessions of the account that had it ended and this one opened, so that no name ever has the
/// sessions of two accounts.
async fn open_session(
    state: &AppState,
    openid: &OpenIdClient,
    person: Person,
    sub: String,
) -> Result<Option<String>, Taken> {
    let mut names = openid.accounts.lock().await;
    let config = state.store.snapshot().await;
    let (auth_config, sessions) = (state.auth_config.clone(), openid.sessions.clone());
    // To its end, even if the browser leaves meanwhile; and the disk may be slow.
    let opened = tokio::task::spawn_blocking(move || {
        let opening = auth_config.names_that_open(&config.groups);
        let signed_in = sessions.names();
        // A right that the provider gave opens something too, for as long as its session lasts.
        let held = |name: &str| opening.contains(name) || signed_in.get(name) == Some(&true);
        let in_use = |name: &str| held(name) || signed_in.contains_key(name);
        if !names.take(&person.username, &sub, held, in_use)? {
            sessions.end_all_of(&person.username);
        }
        let session = sessions.open(person);
        names.write();
        Ok(session)
    });
    opened.await.unwrap_or(Ok(None))
}

fn refused(why: NotSignedIn) -> AppError {
    tracing::warn!(?why, "sign-in refused");
    let (status, said) = match why {
        NotSignedIn::Unavailable(_) => return AppError::Unavailable,
        NotSignedIn::NoSuchAttempt | NotSignedIn::CodeRefused => (
            StatusCode::UNAUTHORIZED,
            tr(
                "This sign-in took too long, or was started in another window: sign in again.",
                &[],
            ),
        ),
        NotSignedIn::NotTrusted(_) => (
            StatusCode::UNAUTHORIZED,
            tr(
                "Mimicway could not check the answer of the identity provider. The log of the server says why.",
                &[],
            ),
        ),
        NotSignedIn::NotAllowed => (
            StatusCode::FORBIDDEN,
            tr(
                "Your account is not one of those that may use this Mimicway: ask whoever runs it.",
                &[],
            ),
        ),
        NotSignedIn::NoName(claim) => (
            StatusCode::FORBIDDEN,
            tr(
                "The identity provider does not give a name that Mimicway can use (\"{0}\"): ask whoever runs this Mimicway.",
                &[&claim],
            ),
        ),
        NotSignedIn::EmailNotVerified => (
            StatusCode::FORBIDDEN,
            tr(
                "The identity provider does not say that your e-mail address is verified: Mimicway cannot tell that it is yours.",
                &[],
            ),
        ),
    };
    AppError::NotSignedIn(status, said)
}

/// Ends the session of the page, here only: the provider still remembers the person.
pub(super) async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let sent = headers.get(header::AUTHORIZATION);
    let sent = sent.and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "));
    if let (Some(SignIn::Redirect(openid)), Some(secret)) = (state.sign_in.as_deref(), sent)
        && secret.starts_with(PREFIX)
    {
        openid.sessions.end(secret);
    }
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests;
