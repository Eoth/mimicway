//! Where the UI's files come from.
//!
//! A release binary carries the built UI (embedded by build.rs), so that one file is a complete Mimicway.
//! `STATIC_DIR` serves a directory instead: for UI development, or a customized UI. A binary built without the UI
//! falls back to `./frontend/dist`, as it did before the UI was embedded.
use axum::body::Body;
use axum::http::header::{ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, VARY};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use std::path::PathBuf;

include!(concat!(env!("OUT_DIR"), "/embedded_ui.rs"));

/// Files as (path, content, gzip copy of the content if there is one) entries, sorted by path.
pub type FileTable = &'static [(&'static str, &'static [u8], Option<&'static [u8]>)];

#[derive(Debug, Clone)]
pub enum UiSource {
    Directory(PathBuf),
    Embedded(FileTable),
}

impl UiSource {
    /// `STATIC_DIR` when set, else the UI embedded in this binary, else `./frontend/dist`.
    pub fn from_env() -> Self {
        Self::choose(std::env::var("STATIC_DIR").ok(), EMBEDDED_UI)
    }

    fn choose(static_dir: Option<String>, embedded: FileTable) -> Self {
        match static_dir.filter(|dir| !dir.trim().is_empty()) {
            Some(dir) => UiSource::Directory(PathBuf::from(dir)),
            None if !embedded.is_empty() => UiSource::Embedded(embedded),
            None => UiSource::Directory(PathBuf::from("./frontend/dist")),
        }
    }

    /// For the startup log.
    pub fn describe(&self) -> String {
        match self {
            UiSource::Directory(dir) => format!("directory {}", dir.display()),
            UiSource::Embedded(files) => format!("embedded in the binary ({} files)", files.len()),
        }
    }
}

/// Answers a request for a UI file from `files`: `/` and directory paths give their `index.html`, other paths must
/// match a file exactly (so no path can lead outside the table). Fingerprinted files under `assets/` never change
/// under the same name and may be cached for good; anything else is revalidated, so a new release shows at once. A file
/// that has a gzip copy goes as this copy to a client that accepts it, and says that it depends on `Accept-Encoding`
/// either way, for the caches on the way.
pub fn serve(files: FileTable, method: &Method, uri: &Uri, headers: &HeaderMap) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() || path.ends_with('/') {
        format!("{path}index.html")
    } else {
        path.to_string()
    };
    let Ok(index) = files.binary_search_by(|(name, ..)| (*name).cmp(path.as_str())) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (_, content, compressed) = files[index];
    let copy = compressed.filter(|_| accepts_gzip(headers));
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(copy.unwrap_or(content))
    };
    let mut response = (
        [(CONTENT_TYPE, content_type(&path)), (CACHE_CONTROL, cache)],
        body,
    )
        .into_response();
    if compressed.is_some() {
        let vary = HeaderValue::from_static("accept-encoding");
        response.headers_mut().insert(VARY, vary);
    }
    if copy.is_some() {
        let gzip = HeaderValue::from_static("gzip");
        response.headers_mut().insert(CONTENT_ENCODING, gzip);
    }
    response
}

/// Whether the client takes gzip (RFC 9110, 12.5.3): named, or covered by `*` when it is not named, with a weight above
/// zero. Without the header, it is sent the plain file, which every client reads. A weight that cannot be read refuses.
fn accepts_gzip(headers: &HeaderMap) -> bool {
    let mut any = false;
    for value in headers.get_all(ACCEPT_ENCODING) {
        for element in value.to_str().unwrap_or_default().split(',') {
            let (coding, parameters) = element.split_once(';').unwrap_or((element, ""));
            let accepted = match parameters.trim().split_once('=') {
                None => parameters.trim().is_empty(),
                Some((name, weight)) => {
                    name.trim().eq_ignore_ascii_case("q")
                        && weight.trim().parse::<f32>().is_ok_and(|q| q > 0.0)
                }
            };
            let coding = coding.trim();
            if coding.eq_ignore_ascii_case("gzip") || coding.eq_ignore_ascii_case("x-gzip") {
                return accepted;
            }
            any |= coding == "*" && accepted;
        }
    }
    any
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests;
