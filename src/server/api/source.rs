//! Where the configuration comes from: the store, or the files of `MOCKS_DIR` (`mock_files`), read again on demand for
//! a file system that does not tell its changes.
use super::{AppError, require_super_admin};
use crate::auth::middleware::AuthUser;
use crate::i18n::tr;
use crate::server::{AppState, mock_files};
use crate::store::FileProblem;
use axum::extract::State;
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Serialize;
use std::sync::atomic::Ordering;

#[derive(Serialize)]
pub(super) struct Source {
    /// The mocks come from files: every change of the configuration is refused.
    read_only: bool,
    /// For a super-admin: the directory, and what kept its last reading from being used.
    #[serde(skip_serializing_if = "Option::is_none")]
    directory: Option<String>,
    /// Whether a change of a file is seen by itself, or waits for `POST /api/config/reload`.
    #[serde(skip_serializing_if = "Option::is_none")]
    followed: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    problems: Vec<FileProblem>,
}

pub(super) async fn read(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Json<Source> {
    let source = state.store.source();
    let told = source.filter(|_| user.is_super_admin);
    Json(Source {
        read_only: source.is_some(),
        directory: told.map(|source| source.directory.display().to_string()),
        followed: told.map(|source| source.followed.load(Ordering::Relaxed)),
        problems: told.map(mock_files::problems_of).unwrap_or_default(),
    })
}

/// Reads the files again. Wrong files change nothing: the mocks stay those of the last good reading.
pub(super) async fn reload(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Result<StatusCode, AppError> {
    require_super_admin(&user)?;
    match mock_files::reload(&state.store).await {
        None => Err(AppError::Conflict(tr(
            "This Mimicway does not read its mocks from files (MOCKS_DIR).",
            &[],
        ))),
        Some(problems) if problems.is_empty() => Ok(StatusCode::NO_CONTENT),
        Some(problems) => Err(AppError::Validation(mock_files::listed(&problems))),
    }
}
