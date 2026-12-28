//! The files that rules answer with (`store::files`): one is sent here first, and a rule then names it by its SHA-256.
//! There is no list of them: who knows the name of a file read it in a rule, or has the file.
use super::AppError;
use crate::server::AppState;
use crate::server::faults::{self, Content};
use crate::store::Digest;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Kept {
    sha256: String,
}

/// Keeps a file for any signed-in user: each may create a group, and a rule in it.
pub(super) async fn keep(
    State(state): State<AppState>,
    bytes: Bytes,
) -> Result<(StatusCode, Json<Kept>), AppError> {
    let kept = state.store.keep_file(bytes).await;
    let sha256 = kept.map_err(AppError::Store)?.to_string();
    Ok((StatusCode::CREATED, Json(Kept { sha256 })))
}

pub(super) async fn read(
    State(state): State<AppState>,
    Path(sha256): Path<String>,
) -> Result<Response, AppError> {
    let digest = Digest::parse(&sha256).ok_or(AppError::NotFound)?;
    let found = state.store.stored_file(digest).await;
    let file = found.ok_or(AppError::NotFound)?;
    let length = file.length();
    let sent = faults::body(Content::File(file), None, None, None);
    let (body, _) = sent.ok_or(AppError::NotFound)?;
    // Never shown by the browser at the address of the interface: a file is what someone else sent.
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream".to_string()),
        (header::CONTENT_DISPOSITION, "attachment".to_string()),
        (header::CONTENT_LENGTH, length.to_string()),
    ];
    Ok((headers, body).into_response())
}

#[cfg(test)]
mod tests;
