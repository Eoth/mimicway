//! The audit log (`store::audit`), read: page by page for the interface, whole to keep it elsewhere. For super-admins: an
//! entry may name the services of several groups.
use super::{AppError, require_super_admin};
use crate::auth::middleware::AuthUser;
use crate::server::AppState;
use crate::store::audit::Page;
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;

const USUAL_PAGE: usize = 50;
const LARGEST_PAGE: usize = 200;

#[derive(Deserialize)]
pub(super) struct Asked {
    /// The entries older than this number; the latest ones without it.
    before: Option<u64>,
    limit: Option<usize>,
}

pub(super) async fn page(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(asked): Query<Asked>,
) -> Result<Json<Page>, AppError> {
    require_super_admin(&user)?;
    let limit = asked.limit.unwrap_or(USUAL_PAGE).clamp(1, LARGEST_PAGE);
    let page = state.store.audit_page(asked.before, limit).await;
    Ok(Json(page.map_err(AppError::Store)?))
}

/// Every entry kept, the oldest first, one JSON object per line.
pub(super) async fn export(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Result<Response, AppError> {
    require_super_admin(&user)?;
    let lines = state.store.audit_lines().await.map_err(AppError::Store)?;
    let headers = [
        (header::CONTENT_TYPE, "application/x-ndjson"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"mimicway-audit.jsonl\"",
        ),
    ];
    Ok((headers, Body::from_stream(lines)).into_response())
}

#[cfg(test)]
mod tests;
