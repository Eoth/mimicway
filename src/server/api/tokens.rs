//! The API tokens (`auth::tokens`): listed, created, revoked. By a super-admin in person: a token, even an admin one,
//! never makes another, which would go on after the end of the first.
use super::{AppError, JsonBody};
use crate::auth::middleware::AuthUser;
use crate::auth::tokens::{ApiToken, MAX_DAYS, MAX_TOKENS, NotCreated, Scope};
use crate::i18n::tr;
use crate::server::AppState;
use crate::store::{ConfigChange, StoreError};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

const MAX_NAME: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Asked {
    name: String,
    scope: Scope,
    #[serde(default)]
    groups: Vec<String>,
    expires_in_days: u64,
}

/// The one time the secret is said.
#[derive(Serialize)]
pub(super) struct Created {
    #[serde(flatten)]
    token: ApiToken,
    secret: String,
}

fn check_rights(state: &AppState, user: &AuthUser) -> Result<(), AppError> {
    // Everyone is a super-admin then, and a token made by a passer-by would open the server once it is on.
    if !state.auth_config.enabled {
        return Err(AppError::Validation(tr(
            "API tokens need authentication, which is not enabled on this server.",
            &[],
        )));
    }
    match user.is_super_admin && user.token.is_none() {
        true => Ok(()),
        false => Err(AppError::Forbidden),
    }
}

/// Every token, those that expired too, without its secret: nobody has it any more.
pub(super) async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Result<Json<Vec<ApiToken>>, AppError> {
    check_rights(&state, &user)?;
    Ok(Json(state.api_tokens.list()))
}

pub(super) async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    JsonBody(asked): JsonBody<Asked>,
) -> Result<(StatusCode, Json<Created>), AppError> {
    check_rights(&state, &user)?;
    let config = state.store.snapshot().await;
    let groups = check(&asked, |name| config.groups.iter().any(|g| g.name == name))
        .map_err(AppError::Validation)?;
    let Asked {
        name,
        scope,
        expires_in_days,
        ..
    } = asked;
    let token = ApiToken::new(name, scope, groups, user.username, expires_in_days);
    let tokens = state.api_tokens.clone();
    let kept = token.clone();
    let created = tokio::task::spawn_blocking(move || tokens.create(kept)).await;
    let created = created.map_err(|_| AppError::Unavailable)?;
    let created = created.map_err(|e| AppError::Store(StoreError::Io(e.to_string())))?;
    let secret = created.map_err(|why| match why {
        NotCreated::NameTaken => AppError::Conflict(tr(
            "An API token named \"{0}\" already exists.",
            &[&token.name],
        )),
        NotCreated::TooMany => AppError::Validation(tr(
            "There are already {0} API tokens: revoke those that no longer serve.",
            &[&MAX_TOKENS],
        )),
    })?;
    // A group that went since it was read above was followed before the token named it.
    let config = state.store.snapshot().await;
    state.api_tokens.follow(&ConfigChange::Replaced(&config));
    tracing::info!(user = %token.created_by, token = %token.name, scope = ?token.scope, groups = ?token.groups, "API token created");
    Ok((StatusCode::CREATED, Json(Created { token, secret })))
}

pub(super) async fn revoke(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<StatusCode, AppError> {
    check_rights(&state, &user)?;
    let tokens = state.api_tokens.clone();
    let revoked = name.clone();
    let was_there = tokio::task::spawn_blocking(move || tokens.revoke(&revoked)).await;
    let was_there = was_there.map_err(|_| AppError::Unavailable)?;
    if !was_there.map_err(|e| AppError::Store(StoreError::Io(e.to_string())))? {
        return Err(AppError::NotFound);
    }
    tracing::info!(user = %user.username, token = %name, "API token revoked");
    Ok(StatusCode::NO_CONTENT)
}

/// The groups of the token asked for, each once, or what is wrong with it.
fn check(asked: &Asked, exists: impl Fn(&str) -> bool) -> Result<Vec<String>, String> {
    let letters = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if asked.name.is_empty() || asked.name.len() > MAX_NAME || !asked.name.chars().all(letters) {
        return Err(tr(
            "The name of an API token is made of 1 to {0} letters without accents, digits, hyphens and underscores.",
            &[&MAX_NAME],
        ));
    }
    if !(1..=MAX_DAYS).contains(&asked.expires_in_days) {
        return Err(tr("An API token lasts from 1 to {0} days.", &[&MAX_DAYS]));
    }
    let mut groups: Vec<String> = Vec::new();
    for group in &asked.groups {
        if !exists(group) {
            return Err(tr("The group \"{0}\" does not exist.", &[group]));
        }
        if !groups.contains(group) {
            groups.push(group.clone());
        }
    }
    match (asked.scope, groups.is_empty()) {
        (Scope::Admin, false) => Err(tr("An admin token opens every group: it names none.", &[])),
        (Scope::Read | Scope::Write, true) => Err(tr(
            "Choose at least one group: this API token would open nothing.",
            &[],
        )),
        _ => Ok(groups),
    }
}

#[cfg(test)]
mod tests;
