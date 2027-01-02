//! The API tokens (`auth::tokens`): listed, created, revoked. By a super-admin in person: a token, even an admin one,
//! never makes another, which would go on after the end of the first.
use super::{AppError, JsonBody};
use crate::auth::middleware::AuthUser;
use crate::auth::tokens::{ApiToken, MAX_DAYS, MAX_TOKENS, NotCreated, Scope};
use crate::i18n::tr;
use crate::models::MockConfig;
use crate::server::AppState;
use crate::store::StoreError;
use crate::store::audit;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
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
    // The token is added while no group can go: from then on it follows them (`ApiTokens::follow`).
    let add = |config: &MockConfig| {
        let groups = check(&asked, |name| config.groups.iter().any(|g| g.name == name))
            .map_err(AppError::Validation)?;
        let days = asked.expires_in_days;
        let token = ApiToken::new(asked.name, asked.scope, groups, user.username, days);
        let secret = state.api_tokens.add(token.clone());
        let secret = secret.map_err(|why| match why {
            NotCreated::NameTaken => AppError::Conflict(tr(
                "An API token named \"{0}\" already exists.",
                &[&token.name],
            )),
            NotCreated::TooMany => AppError::Validation(tr(
                "There are already {0} API tokens: revoke those that no longer serve.",
                &[&MAX_TOKENS],
            )),
            NotCreated::NoRandomNumbers => {
                AppError::Store(StoreError::Io("the system gives no random numbers".into()))
            }
        })?;
        Ok((token, secret))
    };
    let in_order = state.store.changing_outside().await;
    let (token, secret) = state.store.with_current(add).await?;
    // Goes on to its end, the entry in the audit log included, when the client leaves.
    let (tokens, store, new) = (state.api_tokens.clone(), state.store.clone(), token.clone());
    let keep = audit::as_now(async move {
        let _in_order = in_order;
        let kept = tokio::task::spawn_blocking(move || tokens.keep(&secret).map(|()| secret)).await;
        if let Ok(Ok(_)) = kept {
            store.record_token(None, Some(&new)).await;
        }
        kept
    });
    let written = tokio::spawn(keep)
        .await
        .map_err(|_| AppError::Unavailable)?;
    let written = written.map_err(|_| AppError::Unavailable)?;
    let secret = written.map_err(|e| AppError::Store(StoreError::Io(e.to_string())))?;
    tracing::info!(user = %token.created_by, token = %token.name, scope = ?token.scope, groups = ?token.groups, "API token created");
    Ok((StatusCode::CREATED, Json(Created { token, secret })))
}

pub(super) async fn revoke(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Response, AppError> {
    check_rights(&state, &user)?;
    let (tokens, store, revoked) = (state.api_tokens.clone(), state.store.clone(), name.clone());
    let revoke = audit::as_now(async move {
        let _in_order = store.changing_outside().await;
        let mut listed = tokens.list().into_iter();
        let was = listed.find(|one| one.name == revoked && !one.revoked);
        let was_there = tokio::task::spawn_blocking(move || tokens.revoke(&revoked)).await;
        // Refused from now on, even when the disk did not let it go.
        if !matches!(was_there, Ok(Ok(false))) {
            store.record_token(was.as_ref(), None).await;
        }
        was_there
    });
    let was_there = tokio::spawn(revoke)
        .await
        .map_err(|_| AppError::Unavailable)?;
    match was_there.map_err(|_| AppError::Unavailable)? {
        Ok(true) => {}
        Ok(false) => return Err(AppError::NotFound),
        Err(error) => {
            tracing::error!(%error, token = %name, "the API token revoked is still in the file");
            let said = tr(
                "The API token \"{0}\" is refused from now on, but the disk of the server did not let it go: it would open again after a restart. Revoke it once more when the disk is back.",
                &[&name],
            );
            let said = Json(serde_json::json!({ "error": said }));
            return Ok((StatusCode::INTERNAL_SERVER_ERROR, said).into_response());
        }
    }
    tracing::info!(user = %user.username, token = %name, "API token revoked");
    Ok(StatusCode::NO_CONTENT.into_response())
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
