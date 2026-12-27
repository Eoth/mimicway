//! The JSON body of a request to the management API, refused in words when it cannot be read: every error of the API is
//! `{ "error": … }` in the language of the request, and axum's own `Json` answers a refused body in plain English text,
//! which the interface cannot show.
//!
//! The statuses are axum's: 400 for text that is not JSON, 415 without the JSON content type, 422 for JSON of another
//! form than the one expected. The reason names the field, as its path from the root (`services[0].listen_path`); past
//! a missing field, it is worded by serde, in English.
use crate::i18n::tr;
use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequest, Request};
use axum::response::{IntoResponse, Response};
use serde::de::DeserializeOwned;

pub struct JsonBody<T>(pub T);

impl<T, S> FromRequest<S> for JsonBody<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => {
                let status = rejection.status();
                let body = serde_json::json!({ "error": reason(&rejection) });
                Err((status, Json(body)).into_response())
            }
        }
    }
}

fn reason(rejection: &JsonRejection) -> String {
    match rejection {
        JsonRejection::JsonDataError(_) => {
            let detail = detail(rejection);
            match missing_field(&detail) {
                Some(field) => tr("The field \"{0}\" is missing.", &[&field]),
                None => tr("This JSON does not have the expected form: {0}", &[&detail]),
            }
        }
        JsonRejection::JsonSyntaxError(_) => {
            tr("This is not valid JSON: {0}", &[&detail(rejection)])
        }
        JsonRejection::MissingJsonContentType(_) => tr(
            "Send this request with the header Content-Type: application/json.",
            &[],
        ),
        _ => tr(
            "The body of this request could not be read: {0}",
            &[&rejection.body_text()],
        ),
    }
}

/// What serde says, without the sentence axum puts before it, nor the position where the value ends: the path of the
/// field comes first, and the interface sends its JSON on one line.
fn detail(rejection: &JsonRejection) -> String {
    let text = rejection.body_text();
    text.split_once(": ")
        .map_or(text.as_str(), |(_, detail)| detail)
        .split(" at line ")
        .next()
        .unwrap_or_default()
        .to_string()
}

/// The path of the field that `services[0]: missing field `listen_path` at line 1 column 90` names.
fn missing_field(detail: &str) -> Option<String> {
    let (before, after) = detail.split_once("missing field `")?;
    let (field, _) = after.split_once('`')?;
    match before.strip_suffix(": ") {
        Some(parent) => Some(format!("{parent}.{field}")),
        None if before.is_empty() => Some(field.to_string()),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};

    async fn refused(body: &'static str, json: bool, language: &str) -> (u16, String) {
        let data_dir = temp_data_dir("json-body");
        let state = test_state(
            &data_dir,
            crate::models::MockConfig::empty(),
            auth_disabled(),
        )
        .await;
        let root = serve(crate::server::build_router(state, &data_dir)).await;
        let mut request = reqwest::Client::new()
            .put(format!("{root}/api/config"))
            .header("accept-language", language)
            .body(body);
        if json {
            request = request.header("content-type", "application/json");
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        let answer: serde_json::Value = response.json().await.unwrap();
        (status, answer["error"].as_str().unwrap().to_string())
    }

    #[tokio::test]
    async fn a_missing_field_is_named_by_its_path_in_the_language_of_the_request() {
        let body = r#"{"groups":[],"services":[{"name":"a"}]}"#;
        assert_eq!(
            refused(body, true, "en").await,
            (
                422,
                "The field \"services[0].listen_path\" is missing.".into()
            )
        );
        assert_eq!(
            refused(body, true, "fr").await,
            (
                422,
                "Le champ «\u{a0}services[0].listen_path\u{a0}» est absent.".into()
            )
        );
        assert_eq!(
            refused("{}", true, "en").await,
            (422, "The field \"services\" is missing.".into())
        );
    }

    #[tokio::test]
    async fn another_form_broken_json_and_another_content_type_say_so() {
        let (status, error) = refused(r#"{"services":3}"#, true, "en").await;
        assert_eq!(status, 422);
        assert!(
            error.starts_with("This JSON does not have the expected form: services: invalid type"),
            "{error}"
        );
        let (status, error) = refused("{", true, "fr").await;
        assert_eq!(status, 400);
        assert!(
            error.starts_with("Ce n'est pas du JSON valide\u{a0}: EOF"),
            "{error}"
        );
        let (status, error) = refused("{}", false, "en").await;
        assert_eq!(status, 415);
        assert!(error.contains("Content-Type: application/json"), "{error}");
    }
}
