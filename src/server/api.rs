use crate::auth::middleware::AuthUser;
use crate::auth::{
    belongs_to, can_access_service, can_manage_group, can_write_in_group, visible_services,
};
use crate::engine::clock::{CLOCK, Clock};
use crate::engine::explanation::{Explanation, explain};
use crate::engine::matcher::{
    ConditionEvaluation, ConflictWinner, MatchEngine, OtherRuleConflictInput, RequestData,
    RuleConflictDraft, RuleTestInput,
};
use crate::engine::script::ScriptContext;
use crate::i18n::tr;
use crate::models::START;
use crate::models::{
    ConditionGroup, Group, MockConfig, Rule, RuleAction, Service, Situation, TablesInReach,
};
use crate::server::AppState;
use crate::server::callbacks::written_origins;
use crate::server::intercept::{build_effective_pattern, code_of};
use crate::server::json_body::JsonBody;
use crate::server::request_log::{Hits, LogEntry};
use crate::server::validation::{
    check_situations, check_state_name, check_tables, validate_backup_filename, validate_service,
};
use crate::server::verify::{self, Verdict};
use crate::store::ConfigChange;
use axum::Extension;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{delete as delete_route, get, post, put};
use axum::{Json, Router};
use std::collections::HashMap;
use std::sync::Arc;

mod comparison;
pub(super) use comparison::reason_of;
mod drift;
mod files;
mod recordings;
#[cfg(test)]
mod runtime_tests;
mod source;
mod tokens;
#[cfg(test)]
mod verify_tests;

pub fn routes() -> Router<AppState> {
    let router = Router::new()
        .route("/health", get(health))
        .route("/version", get(version))
        .route("/auth/status", get(auth_status))
        .route("/auth/login", post(login))
        .route("/auth/validate", post(validate_token))
        .route("/auth/me", get(get_me))
        .route("/tokens", get(tokens::list).post(tokens::create))
        .route("/tokens/{name}", delete_route(tokens::revoke))
        .route("/config", get(get_config).put(put_config))
        .route("/config/source", get(source::read))
        .route("/config/reload", post(source::reload))
        .route("/config/reset", delete_route(reset_config))
        .route("/config/backups", get(list_backups))
        .route("/config/restore/{filename}", post(restore_backup))
        .route("/services", get(list_services).post(create_service))
        .route(
            "/services/{name}",
            get(get_service).put(update_service).delete(delete_service),
        )
        .route("/services/{name}/toggle", put(toggle_service))
        .route("/services/{name}/ping", post(ping_service))
        .route("/services/{name}/rules/reorder", put(reorder_rules))
        .route(
            "/groups/{group}/services/{name}",
            get(get_service_grouped)
                .put(update_service_grouped)
                .delete(delete_service_grouped),
        )
        .route(
            "/groups/{group}/services/{name}/toggle",
            put(toggle_service_grouped),
        )
        .route(
            "/groups/{group}/services/{name}/ping",
            post(ping_service_grouped),
        )
        .route(
            "/groups/{group}/services/{name}/rules/reorder",
            put(reorder_rules_grouped),
        )
        .route("/script/validate", post(validate_script))
        .route("/rule-test", post(test_rule))
        .route("/rule-explanation", post(explain_answer))
        .route("/rule-conflicts", post(check_rule_conflicts))
        .route("/config/compare", post(compare_config))
        .route("/import/openapi", post(read_openapi))
        .route("/import/wsdl", post(read_wsdl))
        .route("/logs", get(get_logs).delete(clear_logs))
        .route("/verify", post(verify_calls))
        .route("/runtime/reset", post(reset_runtime))
        .route("/services/{name}/hits", get(get_hits))
        .route(
            "/groups/{group}/services/{name}/hits",
            get(get_hits_grouped),
        )
        .route("/services/{name}/state", get(get_state).put(set_state))
        .route(
            "/groups/{group}/services/{name}/state",
            get(get_state_grouped).put(set_state_grouped),
        )
        .route("/services/{name}/collections", get(get_collections))
        .route(
            "/services/{name}/collections/reset",
            post(reset_collections),
        )
        .route(
            "/groups/{group}/services/{name}/collections",
            get(get_collections_grouped),
        )
        .route(
            "/groups/{group}/services/{name}/collections/reset",
            post(reset_collections_grouped),
        )
        .route("/observation/status", get(get_observation_status))
        .route(
            "/services/{name}/observe",
            post(observe_service).delete(unobserve_service),
        )
        .route(
            "/groups/{group}/services/{name}/observe",
            post(observe_service_grouped).delete(unobserve_service_grouped),
        )
        .route("/services/{name}/observe/undo", post(undo_automatic))
        .route(
            "/groups/{group}/services/{name}/observe/undo",
            post(undo_automatic_grouped),
        )
        .route("/services/{name}/suggestions", get(get_service_suggestions))
        .route(
            "/groups/{group}/services/{name}/suggestions",
            get(get_service_suggestions_grouped),
        )
        .route("/services/{name}/linked-backends", get(get_linked_backends))
        .route(
            "/groups/{group}/services/{name}/linked-backends",
            get(get_linked_backends_grouped),
        )
        .route("/services/{name}/observed-calls", get(get_observed_calls))
        .route(
            "/services/{name}/observed-calls/{id}",
            get(get_observed_call),
        )
        .route(
            "/groups/{group}/services/{name}/observed-calls",
            get(get_observed_calls_grouped),
        )
        .route(
            "/groups/{group}/services/{name}/observed-calls/{id}",
            get(get_observed_call_grouped),
        )
        .route(
            "/services/{name}/recording",
            get(recordings::read)
                .post(recordings::start)
                .delete(recordings::discard),
        )
        .route(
            "/groups/{group}/services/{name}/recording",
            get(recordings::read)
                .post(recordings::start)
                .delete(recordings::discard),
        )
        .route("/services/{name}/recording/fields", put(recordings::choose))
        .route(
            "/groups/{group}/services/{name}/recording/fields",
            put(recordings::choose),
        )
        .route("/services/{name}/recording/save", post(recordings::save))
        .route("/services/{name}/drift", post(drift::compare))
        .route(
            "/groups/{group}/services/{name}/drift",
            post(drift::compare),
        )
        .route(
            "/groups/{group}/services/{name}/recording/save",
            post(recordings::save),
        )
        .route("/groups", get(list_groups).post(create_group))
        .route(
            "/groups/{name}",
            get(get_group).put(update_group).delete(delete_group),
        )
        .route("/groups/{name}/members", put(update_group_members))
        .route("/groups/{name}/tables", put(update_group_tables))
        .route("/groups/{name}/situations", put(update_group_situations))
        .route("/groups/{name}/situation", put(turn_situation_on))
        .route("/situations", get(situations_on))
        .route(
            "/files",
            post(files::keep).layer(axum::extract::DefaultBodyLimit::max(
                crate::store::MAX_FILE_BYTES,
            )),
        )
        .route("/files/{sha256}", get(files::read));

    #[cfg(feature = "messaging-kafka")]
    let router = router
        .route("/messaging/status", get(messaging_status))
        .route("/messaging/logs", get(get_messaging_logs))
        .route("/messaging/simulate", post(simulate_message));

    #[cfg(feature = "tcp-mock")]
    let router = router
        .route("/tcp/status", get(get_tcp_status))
        .route(
            "/tcp/services",
            get(list_tcp_services).post(create_tcp_service),
        )
        .route(
            "/tcp/services/{name}",
            put(update_tcp_service).delete(delete_tcp_service),
        );

    router
}

// --------------- Health ---------------

#[derive(serde::Serialize)]
struct HealthResponse {
    status: &'static str,
    write_queue: crate::store::WriteQueueStatus,
    disposable_data: bool,
}

/// Whether the server was started with `DISPOSABLE_DATA=true`, for tests that may wipe its data: the end-to-end suite
/// refuses to run against any other server, so that it never resets a configuration someone keeps.
fn disposable_data(lookup: impl Fn(&str) -> Option<String>) -> bool {
    lookup("DISPOSABLE_DATA").is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
}

async fn health(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        write_queue: state.store.writer_status(),
        disposable_data: disposable_data(crate::settings::env),
    })
}

// --------------- Version ---------------

#[derive(serde::Serialize)]
struct VersionResponse {
    version: &'static str,
}

/// The version of the server that answers, for the foot of the UI's pages and for whoever reports a problem. It is not
/// part of `/health`: that route is open, and a version is of no use to an anonymous caller but for choosing an
/// attack. This one needs a token when authentication is on, like every route the middleware does not name.
async fn version() -> Json<VersionResponse> {
    Json(VersionResponse {
        version: env!("CARGO_PKG_VERSION"),
    })
}

// --------------- Auth ---------------

#[derive(serde::Serialize)]
struct AuthStatusResponse {
    enabled: bool,
    show_reset_button: bool,
}

async fn auth_status(State(state): State<AppState>) -> Json<AuthStatusResponse> {
    Json(AuthStatusResponse {
        enabled: state.auth_config.enabled,
        show_reset_button: state.auth_config.show_reset_button,
    })
}

#[derive(serde::Deserialize)]
struct LoginRequest {
    username: String,
    password: String,
}

#[derive(serde::Serialize)]
struct LoginResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
    username: String,
    is_super_admin: bool,
}

async fn login(
    State(state): State<AppState>,
    JsonBody(req): JsonBody<LoginRequest>,
) -> Result<Json<LoginResponse>, AppError> {
    if !state.auth_config.enabled {
        return Err(AppError::Validation(tr(
            "Authentication is not enabled.",
            &[],
        )));
    }

    let kc = state
        .keycloak
        .as_ref()
        .ok_or_else(|| AppError::Validation(tr("Authentication is not configured.", &[])))?;

    use crate::auth::keycloak::AuthError;
    let tokens = kc
        .login(&req.username, &req.password)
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
    let username = kc
        .validate_token(&tokens.access_token)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "login: Keycloak issued a token that Mimicway refuses (check KEYCLOAK_ISSUER and KEYCLOAK_CLIENT_ID)");
            match e {
                AuthError::KeycloakUnavailable(_) => AppError::Unavailable,
                _ => AppError::Unauthorized,
            }
        })?;

    let is_super_admin = state.auth_config.is_super_admin(&username);

    Ok(Json(LoginResponse {
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        expires_in: tokens.expires_in,
        username,
        is_super_admin,
    }))
}

#[derive(serde::Deserialize)]
struct ValidateRequest {
    token: String,
}

async fn validate_token(
    State(state): State<AppState>,
    JsonBody(req): JsonBody<ValidateRequest>,
) -> Result<Json<LoginResponse>, AppError> {
    if !state.auth_config.enabled {
        return Err(AppError::Validation(tr(
            "Authentication is not enabled.",
            &[],
        )));
    }

    let kc = state
        .keycloak
        .as_ref()
        .ok_or_else(|| AppError::Validation(tr("Authentication is not configured.", &[])))?;

    let username = kc.validate_token(&req.token).await.map_err(|e| match e {
        crate::auth::keycloak::AuthError::KeycloakUnavailable(_) => AppError::Unavailable,
        _ => AppError::Unauthorized,
    })?;

    let is_super_admin = state.auth_config.is_super_admin(&username);

    Ok(Json(LoginResponse {
        access_token: req.token,
        refresh_token: None,
        expires_in: 0,
        username,
        is_super_admin,
    }))
}

#[derive(serde::Serialize)]
struct MeResponse {
    username: String,
    is_super_admin: bool,
    groups: Vec<UserGroupInfo>,
}

#[derive(serde::Serialize)]
struct UserGroupInfo {
    name: String,
    role: String,
}

async fn get_me(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Json<MeResponse> {
    let config = state.store.snapshot().await;
    let mut groups = Vec::new();

    for g in &config.groups {
        if can_write_in_group(&user, g) {
            groups.push(UserGroupInfo {
                name: g.name.clone(),
                role: "admin".into(),
            });
        } else if belongs_to(&user, g) {
            groups.push(UserGroupInfo {
                name: g.name.clone(),
                role: "member".into(),
            });
        }
    }

    Json(MeResponse {
        username: user.username,
        is_super_admin: user.is_super_admin,
        groups,
    })
}

// --------------- Config ---------------

/// With authentication, a user who is not a super-admin gets only the groups they belong to and the services they
/// can access, as the list endpoints do: the full configuration exposed every other team's mocks and targets.
async fn get_config(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Json<Arc<MockConfig>> {
    let config = state.store.snapshot().await;
    if !state.auth_config.enabled || user.is_super_admin {
        return Json(config);
    }
    Json(Arc::new(MockConfig {
        services: visible_services(&user, &config),
        groups: config
            .groups
            .iter()
            .filter(|g| belongs_to(&user, g))
            .cloned()
            .collect(),
    }))
}

async fn put_config(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    JsonBody(config): JsonBody<MockConfig>,
) -> Result<Json<Arc<MockConfig>>, AppError> {
    require_super_admin(&user)?;
    let config = check_imported_config(config)?;
    let current = state.store.snapshot().await;
    for service in &config.services {
        let stored = current
            .services
            .iter()
            .find(|s| service_matches(s, service.group_name.as_deref(), &service.name));
        check_target(&state, service, stored).await?;
    }
    state
        .store
        .replace_capped(config)
        .await
        .map_err(AppError::Store)?;
    Ok(Json(state.store.snapshot().await))
}

/// What merging `file` here would do (`comparison`). Nothing changes: any signed-in user may ask, and learns only what
/// the routes that create would answer them.
async fn compare_config(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    JsonBody(file): JsonBody<MockConfig>,
) -> Json<comparison::Comparison> {
    let current = state.store.snapshot().await;
    // Its own scope: what it borrows does not cross the lookups below.
    let mut answer = {
        let rights = comparison::Rights {
            creates_groups_as: may_create_group(&user).then_some(user.username.as_str()),
            create: &|cfg, group| check_service_scope(&state, &user, cfg, group),
            access: &|service| {
                !state.auth_config.enabled || can_access_service(&user, service, &current.groups)
            },
        };
        comparison::compare(&current, file.clone(), &rights)
    };
    // The targets are looked up last, and only for the services this user may create or change.
    for (verdict, service) in answer.services.iter_mut().zip(&file.services) {
        if matches!(
            verdict.state,
            comparison::State::New | comparison::State::Different
        ) {
            let stored = current
                .services
                .iter()
                .find(|s| service_matches(s, verdict.group_name.as_deref(), &verdict.name));
            if let Err(error) = check_target(&state, service, stored).await {
                verdict.state = comparison::State::Refused;
                verdict.reason = Some(comparison::reason_of(error));
            }
        }
    }
    Json(answer)
}

/// `config` as the API would hold it after creating its groups, then its services, one at a time: every rule of
/// `create_group` and `create_service` applies, so an import cannot bring in what they refuse (two services in one
/// slot, two groups with one name or URL code, an ungrouped service named like a group code). Without this, two
/// services of one name in one group were accepted: routing only ever reached the first, and the interface, which
/// lists services by name within their group, failed to render.
fn check_imported_config(config: MockConfig) -> Result<MockConfig, AppError> {
    let (checked, refused) = check_entries(config);
    match refused.into_iter().next() {
        None => Ok(checked),
        Some((_, error)) => Err(error),
    }
}

/// A group or a service of a configuration, by its place in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Entry {
    Group(usize),
    Service(usize),
}

/// The entries of `config` that can be together in one configuration, and why each of the others cannot: `config`
/// whole when none is refused.
pub(super) fn check_entries(mut config: MockConfig) -> (MockConfig, Vec<(Entry, AppError)>) {
    let mut refused = Vec::new();
    let mut usable = vec![true; config.services.len()];
    for (at, service) in config.services.iter_mut().enumerate() {
        trim_service_name(service);
        if let Err(e) = validate_service(service) {
            tracing::warn!(service = %service.name, field = %e.field, reason = %e.message, "config rejected: invalid service");
            refused.push((Entry::Service(at), AppError::Validation(e.message)));
            usable[at] = false;
        }
    }
    for (at, service) in config.services.iter().enumerate() {
        let group = service.group_name.as_deref();
        if let Some(group) = group.filter(|name| !config.groups.iter().any(|g| g.name == *name)) {
            let message = tr(
                "Service \"{0}\" refers to the group \"{1}\", which is not defined in this configuration.",
                &[&service.name, &group],
            );
            refused.push((Entry::Service(at), AppError::Validation(message)));
            usable[at] = false;
        }
    }

    // Codes generated before the checks, as before: a generated code then avoids every code the import sets itself.
    ensure_group_codes(&mut config.groups);
    let mut checked = MockConfig::empty();
    for (at, group) in config.groups.into_iter().enumerate() {
        match check_group_identity(&checked, group, None) {
            Ok(group) => checked.groups.push(group),
            Err(error) => refused.push((Entry::Group(at), error)),
        }
    }
    for (at, service) in config.services.into_iter().enumerate() {
        if !usable[at] {
            continue;
        }
        match check_service_slot(&checked, &service, None) {
            Ok(()) => checked.services.push(service),
            Err(error) => refused.push((Entry::Service(at), error)),
        }
    }
    (checked, refused)
}

/// What the configuration fuzz target accepts: the import of `PUT /api/config`, without the server around it.
#[cfg(any(fuzzing, test))]
pub(crate) fn accepted_import(config: MockConfig) -> Option<MockConfig> {
    check_imported_config(config).ok()
}

async fn reset_config(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Result<StatusCode, AppError> {
    require_super_admin(&user)?;

    tracing::info!(user = %user.username, "config reset: all services removed");
    state.store.reset().await.map_err(AppError::Store)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_backups(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Result<Json<Vec<crate::store::BackupInfo>>, AppError> {
    require_super_admin(&user)?;
    let backups = state.store.list_backups().await.map_err(AppError::Store)?;
    Ok(Json(backups))
}

async fn restore_backup(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(filename): Path<String>,
) -> Result<StatusCode, AppError> {
    require_super_admin(&user)?;

    if let Err(e) = validate_backup_filename(&filename) {
        tracing::warn!(filename = %filename, reason = %e.message, "restore rejected: invalid filename");
        return Err(AppError::Validation(e.message));
    }

    tracing::info!(user = %user.username, filename = %filename, "config restore requested");
    state
        .store
        .restore_from_backup(&filename)
        .await
        .map_err(|e| match e {
            crate::store::StoreError::NotFound(_) => AppError::NotFound,
            other => AppError::Store(other),
        })?;
    Ok(StatusCode::NO_CONTENT)
}

// --------------- Logs ---------------

#[derive(serde::Deserialize)]
struct LogsQuery {
    #[serde(default = "default_log_limit")]
    limit: usize,
}
fn default_log_limit() -> usize {
    50
}

/// Entries of the services the user can access only (all of them without authentication or for a super-admin):
/// captured requests carry other teams' traffic.
async fn get_logs(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<LogsQuery>,
) -> Json<Vec<Arc<LogEntry>>> {
    if !state.auth_config.enabled || user.is_super_admin {
        return Json(state.request_log.recent(q.limit));
    }
    let config = state.store.snapshot().await;
    let accessible = accessible_services(&config, &user);
    let (mut entries, _) = state
        .request_log
        .of_services(|group, name| accessible.contains(&(group, name)));
    entries.truncate(q.limit);
    Json(entries)
}

/// The services a user who is not a super-admin may see: their group, their name. Gathered before the log is locked,
/// since the requests being answered wait for it.
fn accessible_services<'a>(
    config: &'a MockConfig,
    user: &AuthUser,
) -> std::collections::HashSet<(Option<&'a str>, &'a str)> {
    let services = config.services.iter();
    services
        .filter(|s| can_access_service(user, s, &config.groups))
        .map(|s| (s.group_name.as_deref(), s.name.as_str()))
        .collect()
}

/// Clears the log and the counts of the services the user can access: another team keeps its own.
async fn clear_logs(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> StatusCode {
    if !state.auth_config.enabled || user.is_super_admin {
        state.request_log.clear(None);
        return StatusCode::NO_CONTENT;
    }
    let config = state.store.snapshot().await;
    let accessible = accessible_services(&config, &user);
    state.request_log.clear(Some(&accessible));
    StatusCode::NO_CONTENT
}

/// Between two tests: what the calls to the services the user can access left, their log and its counts, their states,
/// their collections, their call limits and `{{seq}}`, and the situations of their groups, is as before the first one.
/// The answer is what a check gives back to learn that nobody else has started again since.
async fn reset_runtime(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Json<StartedAgain> {
    let all = !state.auth_config.enabled || user.is_super_admin;
    let runtime = state.runtime();
    let reset = |config: &MockConfig| {
        if all {
            return runtime.follow(&ConfigChange::Replaced(config));
        }
        // As if they had gone: what is theirs is forgotten, and the others keep what they have.
        let (services, groups) = (config.services.iter(), config.groups.iter());
        let others = MockConfig {
            services: services
                .filter(|one| !can_access_service(&user, one, &config.groups))
                .cloned()
                .collect(),
            groups: groups
                .filter(|one| !belongs_to(&user, one))
                .cloned()
                .collect(),
        };
        runtime.follow(&ConfigChange::Edited {
            before: config,
            after: &others,
        });
    };
    // No change of the configuration comes in between.
    state.store.with_current(reset).await;
    // Read once the calls are forgotten: whoever forgets them later gets a later one.
    Json(StartedAgain {
        reset: state.request_log.time(),
    })
}

#[derive(serde::Serialize)]
struct StartedAgain {
    reset: u64,
}

/// Compares the logged calls with an expectation (`server::verify`). An expectation that is not met is an answer, with
/// `verified` at false, not an error: a refusal tells a check that is wrong, or a service that is not there.
async fn verify_calls(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    JsonBody(expectation): JsonBody<verify::Asked>,
) -> Result<Json<Verdict>, AppError> {
    let expectation = expectation.0;
    if let Some(refusal) = expectation.refusal() {
        return Err(AppError::Validation(refusal));
    }
    let judge = verify::JUDGES.acquire().await;
    let judge = judge.map_err(|_| AppError::Unavailable)?;
    // The judge goes with it, and comes back only if the client is still there.
    let compiled = tokio::task::spawn_blocking(move || {
        let wrong = expectation.wrong_expression();
        (judge, expectation, wrong)
    });
    let (judge, expectation, wrong) = compiled.await.map_err(|_| AppError::Unavailable)?;
    if let Some((pattern, reason)) = wrong {
        return Err(AppError::Validation(tr(
            "Invalid regular expression \"{0}\": {1}",
            &[&pattern, &reason],
        )));
    }
    // What may be read, and the log, are those of now: the check may have waited behind others.
    let user = user
        .still(&state.api_tokens)
        .ok_or(AppError::Unauthorized)?;
    let unrestricted = !state.auth_config.enabled || user.is_super_admin;
    let config = match &expectation.service {
        Some(name) => {
            let group = expectation.group.as_deref();
            // A name that is wrong is said in words: the reader is the log of a test.
            let readable = readable_service_config(&state, &user, group, name).await;
            readable.map_err(|error| match error {
                // Whether another team has it is not said.
                AppError::NotFound | AppError::Forbidden => AppError::Validation(tr(
                    "There is no service \"{0}\" here; one that belongs to a group is named with its \"group\".",
                    &[name],
                )),
                other => other,
            })?
        }
        None => state.store.snapshot().await,
    };
    let in_reach = |service: &&Service| match &expectation.service {
        Some(name) => service_matches(service, expectation.group.as_deref(), name),
        None => unrestricted || can_access_service(&user, service, &config.groups),
    };
    let in_reach: Vec<&Service> = config.services.iter().filter(in_reach).collect();
    let groups = config.groups.iter().rev();
    let groups: HashMap<&str, &Group> = groups.map(|g| (g.name.as_str(), g)).collect();
    let addresses = in_reach.iter().map(|service| {
        let group = service.group_name.as_deref();
        let code = code_of(group.and_then(|name| groups.get(name).copied()));
        build_effective_pattern(code, &service.name, &service.listen_path)
    });
    if let Some(refusal) = expectation.out_of_reach(addresses) {
        return Err(AppError::Validation(refusal));
    }
    let read = in_reach.iter();
    let read = read.map(|service| (service.group_name.as_deref(), service.name.as_str()));
    let read: std::collections::HashSet<(Option<&str>, &str)> = read.collect();
    let chosen = |group: Option<&str>, name: &str| read.contains(&(group, name));
    let (entries, dropped) = state.request_log.of_services(chosen);
    // Asked after the entries are read: none of them is of a later start.
    // A service that is gone is in reach of nobody, but whoever sees them all.
    let all = unrestricted && expectation.service.is_none();
    if let Some(reset) = expectation.reset
        && state
            .request_log
            .forgotten_since(reset, |group, name| all || chosen(group, name))
    {
        return Err(AppError::Conflict(tr(
            "Mimicway was started again since this test did it, by another test, an import or a cleared log: the calls made before are gone, and this check would mean nothing. Run the test files that share an instance one at a time.",
            &[],
        )));
    }
    let verdict = tokio::task::spawn_blocking(move || {
        // Kept until the end, even when the client goes away.
        let _judge = judge;
        let until = std::time::Instant::now() + verify::TIME_LIMIT;
        Verdict::of(&expectation, &entries, dropped, until)
    });
    let verdict = verdict.await.map_err(|_| AppError::Unavailable)?;
    let verdict = verdict.ok_or_else(|| {
        AppError::Validation(tr(
            "This check takes too long. Clear the log before the test (DELETE /api/logs), or name the path of the calls.",
            &[],
        ))
    })?;
    Ok(Json(verdict.said()))
}

async fn get_hits_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
) -> Result<Json<Hits>, AppError> {
    let config = readable_service_config(&state, &user, group.as_deref(), &name).await?;
    let mut services = config.services.iter();
    let service = services.find(|s| service_matches(s, group.as_deref(), &name));
    service
        .map(|service| Json(state.request_log.hits(service)))
        .ok_or(AppError::NotFound)
}

async fn get_hits(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<Hits>, AppError> {
    get_hits_impl(state, user, None, name).await
}

async fn get_hits_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<Json<Hits>, AppError> {
    get_hits_impl(state, user, Some(group), name).await
}

// --------------- State of a service (server::states) ---------------
// Same access rule as toggle and ping for both: setting it is reversible and changes no stored configuration.

#[derive(serde::Serialize)]
struct StateResponse {
    state: String,
    /// The states the rules name, the one a service starts in first.
    known: Vec<String>,
}

#[derive(serde::Deserialize)]
struct SetState {
    state: String,
}

async fn state_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
    to: Option<SetState>,
) -> Result<Json<StateResponse>, AppError> {
    let config = readable_service_config(&state, &user, group.as_deref(), &name).await?;
    let mut services = config.services.iter();
    let service = services
        .find(|s| service_matches(s, group.as_deref(), &name))
        .ok_or(AppError::NotFound)?;
    if let Some(SetState { state: to }) = to {
        check_state_name(&to).map_err(|e| AppError::Validation(e.message))?;
        state.states.set(service, &to);
    }
    let states = service.rules.iter().filter_map(|rule| rule.state.as_ref());
    let named = states.flat_map(|state| state.only_in.iter().chain(&state.go_to));
    let mut seen = std::collections::HashSet::new();
    let known = std::iter::once(START)
        .chain(named.map(String::as_str))
        .filter(|name| seen.insert(*name))
        .map(str::to_string)
        .collect();
    Ok(Json(StateResponse {
        state: state.states.current(service),
        known,
    }))
}

async fn get_state(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<StateResponse>, AppError> {
    state_impl(state, user, None, name, None).await
}

async fn get_state_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<Json<StateResponse>, AppError> {
    state_impl(state, user, Some(group), name, None).await
}

async fn set_state(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    JsonBody(to): JsonBody<SetState>,
) -> Result<Json<StateResponse>, AppError> {
    state_impl(state, user, None, name, Some(to)).await
}

async fn set_state_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
    JsonBody(to): JsonBody<SetState>,
) -> Result<Json<StateResponse>, AppError> {
    state_impl(state, user, Some(group), name, Some(to)).await
}

// --------------- Collections ---------------
// How many items the collections of a service hold (`server::collections`), and their return to the examples. Same
// access rule as the state: nothing of the configuration changes.

#[derive(serde::Serialize)]
struct CollectionCount {
    path: String,
    count: usize,
    #[serde(skip_serializing_if = "is_zero")]
    left_out: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

async fn collections_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
    reset: bool,
) -> Result<Json<Vec<CollectionCount>>, AppError> {
    let config = readable_service_config(&state, &user, group.as_deref(), &name).await?;
    let mut services = config.services.iter();
    let service = services
        .find(|s| service_matches(s, group.as_deref(), &name))
        .ok_or(AppError::NotFound)?;
    if reset {
        state.collections.reset(service);
    }
    let tables = TablesInReach::of(service, &config);
    let counts = state.collections.counts(service, &tables).into_iter();
    let paths = service.collections.iter().map(|c| c.path.clone());
    let all = paths.zip(counts);
    Ok(Json(
        all.map(|(path, held)| CollectionCount {
            path,
            count: held.items,
            left_out: held.left_out,
        })
        .collect(),
    ))
}

async fn get_collections(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<Vec<CollectionCount>>, AppError> {
    collections_impl(state, user, None, name, false).await
}

async fn get_collections_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<Json<Vec<CollectionCount>>, AppError> {
    collections_impl(state, user, Some(group), name, false).await
}

async fn reset_collections(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<Vec<CollectionCount>>, AppError> {
    collections_impl(state, user, None, name, true).await
}

async fn reset_collections_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<Json<Vec<CollectionCount>>, AppError> {
    collections_impl(state, user, Some(group), name, true).await
}

// --------------- Traffic observation (service-level proxy) ---------------
// Turned on and off by a user (automatic mode also turns it on for the services it creates, `server::automatic`), and
// only for a pure proxy (is_mocked=false), the one path that
// streams traffic without capturing it. In manual mode, same access rule as toggle and ping: a reversible action that
// changes no stored configuration. Automatic mode changes what the relay answers and creates services (decision 4):
// it asks for the right to create a service in the service's group, the check of `create_service`.

#[derive(serde::Serialize, serde::Deserialize)]
struct ObservationStatusEntry {
    group_name: Option<String>,
    service_name: String,
    mode: crate::server::observation::ObservationMode,
    /// In automatic mode: what it created and saved, its bounds and what it left out (`server::automatic`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    automatic: Option<crate::server::automatic::AutomaticStatus>,
}

/// The body of `POST …/observe`: none, or `{"mode": "manual"}`, is manual mode.
#[derive(serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ObserveRequest {
    #[serde(default)]
    mode: crate::server::observation::ObservationMode,
}

/// The mode a `POST …/observe` asks for: an empty body (the interface sends a JSON content type without one) is
/// manual mode; anything else must be an `ObserveRequest`.
fn observe_request(body: &[u8]) -> Result<crate::server::observation::ObservationMode, AppError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(crate::server::observation::ObservationMode::Manual);
    }
    // An object only: serde would also read a struct from an array (`[]`, `["automatic"]`).
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .filter(serde_json::Value::is_object)
        .and_then(|value| serde_json::from_value::<ObserveRequest>(value).ok())
        .map(|r| r.mode)
        .ok_or_else(|| {
            AppError::Validation(tr(
                "The body of this request must be empty or name a mode, \"manual\" or \"automatic\".",
                &[],
            ))
        })
}

async fn get_observation_status(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Json<Vec<ObservationStatusEntry>> {
    let config = state.store.snapshot().await;
    let entries = state
        .observation
        .toggle
        .active_services()
        .into_iter()
        .filter_map(|((group, name), watch)| {
            let svc = config
                .services
                .iter()
                .find(|s| service_matches(s, group.as_deref(), &name))?;
            if state.auth_config.enabled && !can_access_service(&user, svc, &config.groups) {
                return None;
            }
            let automatic =
                state
                    .observation
                    .automatic
                    .status(&config, group.as_deref(), &name, &watch);
            Some(ObservationStatusEntry {
                group_name: group,
                service_name: name,
                mode: watch.observed.mode,
                automatic,
            })
        })
        .collect();
    Json(entries)
}

/// Turns observation on in `mode`, or off for `None`.
async fn observe_service_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
    mode: Option<crate::server::observation::ObservationMode>,
) -> Result<StatusCode, AppError> {
    let config = state.store.snapshot().await;
    let svc = config
        .services
        .iter()
        .find(|s| service_matches(s, group.as_deref(), &name))
        .ok_or(AppError::NotFound)?;

    if state.auth_config.enabled && !can_access_service(&user, svc, &config.groups) {
        return Err(AppError::Forbidden);
    }

    if mode.is_some() && svc.is_mocked {
        return Err(AppError::Validation(tr(
            "Traffic observation only applies to a service that is a pure proxy (is_mocked=false).",
            &[],
        )));
    }
    if mode == Some(crate::server::observation::ObservationMode::Automatic) {
        state.store.check_writable().map_err(AppError::Store)?;
        check_service_scope(&state, &user, &config, svc.group_name.as_deref())?;
        // It goes on by itself, and would outlive the token.
        if user.token.is_some() && !user.is_super_admin {
            return Err(AppError::Validation(tr(
                "Automatic mode outlasts an API token: only a person turns it on, or an admin token.",
                &[],
            )));
        }
        if state
            .observation
            .recording
            .is_recording(group.as_deref(), &name)
        {
            return Err(AppError::Validation(tr(
                "This service is being recorded: save or discard the recording before you turn automatic mode on.",
                &[],
            )));
        }
    }

    if let Some(mode) = mode {
        let owner = state
            .auth_config
            .enabled
            .then(|| crate::server::observation::Owner {
                username: user.username.clone(),
                super_admin: user.is_super_admin,
            });
        let before = state.observation.toggle.watch(group.as_deref(), &name);
        state
            .observation
            .toggle
            .enable_by(group.as_deref(), &name, mode, owner);
        // A change that removed the service meanwhile went through `ObservationState::follow` before this switch was
        // on: looked up again now, so that a service created later under this identity never starts out observed.
        let config = state.store.snapshot().await;
        if !config
            .services
            .iter()
            .any(|s| service_matches(s, group.as_deref(), &name))
        {
            state.observation.stop(group.as_deref(), &name);
            return Err(AppError::NotFound);
        }
        // Likewise for the right automatic mode asked for: a change that took it away meanwhile went through `follow`
        // before this switch was on. A refusal leaves the observation as it was before this call.
        if mode == crate::server::observation::ObservationMode::Automatic
            && let Err(refused) = check_service_scope(&state, &user, &config, group.as_deref())
        {
            match before {
                Some(watch) => {
                    state
                        .observation
                        .toggle
                        .restore(group.as_deref(), &name, Some(watch))
                }
                None => state.observation.stop(group.as_deref(), &name),
            }
            return Err(refused);
        }
    } else {
        state.observation.stop(group.as_deref(), &name);
    }
    // Manual mode, or no observation, for this service: nothing more is created for its automatic observation, in the
    // services it created either.
    if mode != Some(crate::server::observation::ObservationMode::Automatic) {
        state
            .observation
            .toggle
            .demote_observation(&crate::models::ObservationRef {
                name: name.clone(),
                group_name: group.clone(),
            });
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn observe_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    body: axum::body::Bytes,
) -> Result<StatusCode, AppError> {
    let mode = observe_request(&body)?;
    observe_service_impl(state, user, None, name, Some(mode)).await
}

async fn observe_service_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> Result<StatusCode, AppError> {
    let mode = observe_request(&body)?;
    observe_service_impl(state, user, Some(group), name, Some(mode)).await
}

async fn unobserve_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<StatusCode, AppError> {
    observe_service_impl(state, user, None, name, None).await
}

async fn unobserve_service_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    observe_service_impl(state, user, Some(group), name, None).await
}

/// Undoes the automatic observation of a service: switches it, and the services it created, to manual mode, then removes
/// what it wrote and nobody changed (`automatic::undo`). Asks for the right automatic mode asks for, the right to create
/// a service in the service's group, read again under the store's lock. The service itself need not exist any more.
async fn undo_automatic_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
) -> Result<Json<crate::server::automatic::Undone>, AppError> {
    let config = state.store.snapshot().await;
    // The service may be gone, deleted or renamed: the marks of what its observation created still name it, and the
    // right asked for is the group's.
    if let Some(svc) = config
        .services
        .iter()
        .find(|s| service_matches(s, group.as_deref(), &name))
        && state.auth_config.enabled
        && !can_access_service(&user, svc, &config.groups)
    {
        return Err(AppError::Forbidden);
    }
    check_service_scope(&state, &user, &config, group.as_deref())?;
    // Nothing more is created or saved once the observation is in manual mode: each creation and each save reads the
    // mode again under the store's lock.
    let toggle = &state.observation.toggle;
    if toggle
        .observed(group.as_deref(), &name)
        .is_some_and(|o| o.mode == crate::server::observation::ObservationMode::Automatic)
    {
        toggle.enable_by(
            group.as_deref(),
            &name,
            crate::server::observation::ObservationMode::Manual,
            None,
        );
    }
    let root = crate::models::ObservationRef {
        name: name.clone(),
        group_name: group.clone(),
    };
    toggle.demote_observation(&root);
    let mut undone = Default::default();
    state
        .store
        .try_update(|cfg| {
            check_service_scope(&state, &user, cfg, group.as_deref())?;
            undone = crate::server::automatic::undo(cfg, &root);
            Ok::<(), AppError>(())
        })
        .await
        .map_err(AppError::Store)??;
    Ok(Json(undone))
}

async fn undo_automatic(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<crate::server::automatic::Undone>, AppError> {
    undo_automatic_impl(state, user, None, name).await
}

async fn undo_automatic_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<Json<crate::server::automatic::Undone>, AppError> {
    undo_automatic_impl(state, user, Some(group), name).await
}

/// The exchanges observed for a service, by endpoint.
type ObservedTraffic = Vec<(
    crate::server::observation::ObservationKey,
    Vec<crate::server::observation::ObservedExchange>,
)>;

/// The configuration, once the caller may see the service they read: the one check of every route that reads what the
/// server kept of its traffic (suggestions, linked backends, calls, counts).
async fn readable_service_config(
    state: &AppState,
    user: &AuthUser,
    group: Option<&str>,
    name: &str,
) -> Result<Arc<MockConfig>, AppError> {
    let config = state.store.snapshot().await;
    let svc = config
        .services
        .iter()
        .find(|s| service_matches(s, group, name))
        .ok_or(AppError::NotFound)?;

    if state.auth_config.enabled && !can_access_service(user, svc, &config.groups) {
        return Err(AppError::Forbidden);
    }
    Ok(config)
}

/// A service's observed traffic, with the configuration it was read from, once the caller may see the service.
async fn observed_endpoints(
    state: &AppState,
    user: &AuthUser,
    group: Option<&str>,
    name: &str,
) -> Result<(Arc<MockConfig>, ObservedTraffic), AppError> {
    let config = readable_service_config(state, user, group, name).await?;
    Ok((config, state.observation.endpoints(group, name)))
}

/// Computed from `ObservationStore` at each call, so there is no suggestion state to keep in sync. Routes with fewer
/// observations than `suggestion::min_samples()` are left out. The addresses of a backend that a service of the
/// configuration stands in front of are rewritten to that service (`suggestion::links`). The computation renders rules
/// and runs scripts (bounded: `suggestion::MAX_RENDERS`): it runs on a thread for blocking work, never on a worker of
/// the runtime that serves the requests. No personal value is in what it answers (`recording::suggested`), but in the
/// literal paths observed.
async fn get_service_suggestions_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
) -> Result<Json<Vec<crate::server::suggestion::EndpointSuggestion>>, AppError> {
    use crate::server::recording::suggested::{Cleaner, clean_all};
    use crate::server::suggestion::links;
    let (config, endpoints) = observed_endpoints(&state, &user, group.as_deref(), &name).await?;
    let seeds = state.observation.seeds.clone();
    let suggestions = tokio::task::spawn_blocking(move || {
        let cleaner = Cleaner::new(&endpoints, &seeds);
        let mut suggestions = crate::server::suggestion::suggest_to_clean(&endpoints, &cleaner);
        cleaner.drop_telling_scripts(&mut suggestions);
        links::redirect_suggestions(
            &mut suggestions,
            &links::Covers::from_config(&config),
            links::OwnAddress::latest(&endpoints).as_ref(),
        );
        clean_all(&cleaner, &mut suggestions, &endpoints);
        suggestions
    })
    .await
    .map_err(|_| AppError::Unavailable)?;
    Ok(Json(suggestions))
}

async fn get_service_suggestions(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<Vec<crate::server::suggestion::EndpointSuggestion>>, AppError> {
    get_service_suggestions_impl(state, user, None, name).await
}

async fn get_service_suggestions_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<Json<Vec<crate::server::suggestion::EndpointSuggestion>>, AppError> {
    get_service_suggestions_impl(state, user, Some(group), name).await
}

/// The backends that a service's observed responses point to, computed like the suggestions. A backend that no service
/// reaches comes with the proxy service a user could create in front of it, in the observed service's group, under a
/// name no service of that group has.
async fn get_linked_backends_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
) -> Result<Json<Vec<crate::server::suggestion::links::LinkedBackend>>, AppError> {
    use crate::server::suggestion::links;
    let (config, endpoints) = observed_endpoints(&state, &user, group.as_deref(), &name).await?;
    // An ungrouped service cannot be named like a group's code either (`check_service_slot`).
    let codes = config
        .groups
        .iter()
        .filter(|_| group.is_none())
        .map(|g| g.code.clone());
    let taken = config
        .services
        .iter()
        .filter(|s| s.group_name == group)
        .map(|s| s.name.clone())
        .chain(codes)
        .collect();
    Ok(Json(links::linked_backends(
        &endpoints,
        &links::Covers::from_config(&config),
        group.as_deref(),
        &taken,
    )))
}

async fn get_linked_backends(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<Vec<crate::server::suggestion::links::LinkedBackend>>, AppError> {
    get_linked_backends_impl(state, user, None, name).await
}

async fn get_linked_backends_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<Json<Vec<crate::server::suggestion::links::LinkedBackend>>, AppError> {
    get_linked_backends_impl(state, user, Some(group), name).await
}

/// The calls kept for a service, exchanges and failed relays, the most recent first: what was kept, as it was kept
/// (credentials redacted, bodies cut), never more.
async fn get_observed_calls_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
) -> Result<Json<Vec<crate::server::observation::calls::CallSummary>>, AppError> {
    readable_service_config(&state, &user, group.as_deref(), &name).await?;
    if !state.observation.toggle.is_enabled(group.as_deref(), &name) {
        return Ok(Json(Vec::new()));
    }
    Ok(Json(state.observation.store.calls(group.as_deref(), &name)))
}

async fn get_observed_calls(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<Vec<crate::server::observation::calls::CallSummary>>, AppError> {
    get_observed_calls_impl(state, user, None, name).await
}

async fn get_observed_calls_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<Json<Vec<crate::server::observation::calls::CallSummary>>, AppError> {
    get_observed_calls_impl(state, user, Some(group), name).await
}

/// One call kept for a service, whole; 404 when the service kept no call of that identifier (any more).
async fn get_observed_call_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
    id: u64,
) -> Result<Json<crate::server::observation::calls::CallDetail>, AppError> {
    readable_service_config(&state, &user, group.as_deref(), &name).await?;
    if !state.observation.toggle.is_enabled(group.as_deref(), &name) {
        return Err(AppError::NotFound);
    }
    state
        .observation
        .store
        .call(group.as_deref(), &name, id)
        .map(Json)
        .ok_or(AppError::NotFound)
}

async fn get_observed_call(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((name, id)): Path<(String, u64)>,
) -> Result<Json<crate::server::observation::calls::CallDetail>, AppError> {
    get_observed_call_impl(state, user, None, name, id).await
}

async fn get_observed_call_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name, id)): Path<(String, String, u64)>,
) -> Result<Json<crate::server::observation::calls::CallDetail>, AppError> {
    get_observed_call_impl(state, user, Some(group), name, id).await
}

// --------------- Messaging (Kafka) ---------------
// Only compiled with the "messaging-kafka" feature (see routes()).

#[cfg(feature = "messaging-kafka")]
#[derive(serde::Serialize)]
struct MessagingStatusResponse {
    /// Always true: the UI only needs to know that the route exists, which tells it the binary has the feature (a
    /// binary without it answers 404).
    available: bool,
}

#[cfg(feature = "messaging-kafka")]
async fn messaging_status() -> Json<MessagingStatusResponse> {
    Json(MessagingStatusResponse { available: true })
}

#[cfg(feature = "messaging-kafka")]
// Kafka is configured for the whole instance (brokers and topics come from the environment), not per group:
// its message log spans every team's services and a simulation publishes on the real reply topic. With
// authentication, both are reserved to super-admins.
async fn get_messaging_logs(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<LogsQuery>,
) -> Result<Json<Vec<crate::messaging::message_log::MessageLogEntry>>, AppError> {
    if state.auth_config.enabled {
        require_super_admin(&user)?;
    }
    Ok(Json(state.messaging.message_log.recent(q.limit)))
}

/// Runs a message through the same steps as the Kafka consumer (match, render, log, publish to the reply topic when
/// one is configured), without a Kafka producer: for testing messaging rules from the UI and in end-to-end tests.
#[cfg(feature = "messaging-kafka")]
#[derive(serde::Deserialize)]
struct SimulateMessageRequest {
    topic: String,
    #[serde(default)]
    headers: std::collections::HashMap<String, String>,
    payload: String,
}

#[cfg(feature = "messaging-kafka")]
async fn simulate_message(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    JsonBody(req): JsonBody<SimulateMessageRequest>,
) -> Result<StatusCode, AppError> {
    if state.auth_config.enabled {
        require_super_admin(&user)?;
    }
    crate::messaging::consumer::process_message(
        &state.store,
        &state.messaging.message_log,
        state.messaging.reply_topic.as_deref(),
        &state.messaging.publisher,
        &req.topic,
        req.payload.as_bytes(),
        req.headers,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// --------------- Raw TCP mocks ---------------
// Only compiled with the "tcp-mock" feature. TCP mocks are configured for the whole instance, not per group: like
// ungrouped services, with authentication on, they are reserved to super-admins, reading included, since the list shows
// their matchers and the bytes they answer and the status their ports and address. Changing them opens or closes
// network ports. A change is written to disk, then the affected listeners restart, without restarting the process.

#[cfg(feature = "tcp-mock")]
async fn get_tcp_status(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Result<Json<Vec<crate::tcp::TcpServiceStatus>>, AppError> {
    if state.auth_config.enabled {
        require_super_admin(&user)?;
    }
    Ok(Json(state.tcp_runtime.statuses().await))
}

#[cfg(feature = "tcp-mock")]
async fn list_tcp_services(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Result<Json<Vec<crate::tcp::config::TcpService>>, AppError> {
    if state.auth_config.enabled {
        require_super_admin(&user)?;
    }
    Ok(Json(state.tcp_runtime.snapshot_config().await.services))
}

#[cfg(feature = "tcp-mock")]
async fn create_tcp_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    JsonBody(mut service): JsonBody<crate::tcp::config::TcpService>,
) -> Result<(StatusCode, Json<crate::tcp::config::TcpService>), AppError> {
    if state.auth_config.enabled {
        require_super_admin(&user)?;
    }
    // Stored as checked: `svc ` would otherwise sit next to `svc`.
    service.name = service.name.trim().to_string();

    change_tcp_services(&state, |services| {
        check_tcp_service(&service, services)?;
        services.push(service.clone());
        Ok(())
    })
    .await?;
    Ok((StatusCode::CREATED, Json(service)))
}

#[cfg(feature = "tcp-mock")]
async fn update_tcp_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    JsonBody(mut service): JsonBody<crate::tcp::config::TcpService>,
) -> Result<Json<crate::tcp::config::TcpService>, AppError> {
    if state.auth_config.enabled {
        require_super_admin(&user)?;
    }
    service.name = service.name.trim().to_string();

    change_tcp_services(&state, |services| {
        let Some(idx) = services.iter().position(|s| s.name == name) else {
            return Err(AppError::NotFound);
        };
        // Leave the service being replaced out of the name and port checks, or a PUT that changes nothing would
        // conflict with itself.
        let others: Vec<_> = services
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != idx)
            .map(|(_, s)| s.clone())
            .collect();
        check_tcp_service(&service, &others)?;
        services[idx] = service.clone();
        Ok(())
    })
    .await?;
    Ok(Json(service))
}

#[cfg(feature = "tcp-mock")]
async fn delete_tcp_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<StatusCode, AppError> {
    if state.auth_config.enabled {
        require_super_admin(&user)?;
    }

    change_tcp_services(&state, |services| {
        let before = services.len();
        services.retain(|s| s.name != name);
        if services.len() == before {
            return Err(AppError::NotFound);
        }
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// Checks and applies a change of the TCP mocks under the runtime's lock, so that two changes at the same time never
// both pass a check against the same state (see `TcpRuntime::try_update`).
#[cfg(feature = "tcp-mock")]
async fn change_tcp_services(
    state: &AppState,
    change: impl FnOnce(&mut Vec<crate::tcp::config::TcpService>) -> Result<(), AppError>,
) -> Result<(), AppError> {
    state
        .tcp_runtime
        .try_update(|config| change(&mut config.services))
        .await
        .map_err(|e| AppError::Validation(e.to_string()))?
}

#[cfg(feature = "tcp-mock")]
fn check_tcp_service(
    service: &crate::tcp::config::TcpService,
    others: &[crate::tcp::config::TcpService],
) -> Result<(), AppError> {
    crate::tcp::validation::validate_tcp_service(service, others).map_err(|e| {
        tracing::warn!(service = %service.name, field = %e.field, reason = %e.message, "tcp service rejected");
        AppError::Validation(e.message)
    })
}

// --------------- Services ---------------

async fn list_services(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Json<Vec<Service>> {
    let config = state.store.snapshot().await;
    Json(visible_services(&user, &config))
}

// A service is identified by its group and its name: two groups may each hold a service of the same name, and the
// ungrouped services (`group` = None) form one more such namespace.
fn service_matches(s: &Service, group: Option<&str>, name: &str) -> bool {
    s.name == name && s.group_name.as_deref() == group
}

async fn get_service_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
) -> Result<Json<Service>, AppError> {
    let config = state.store.snapshot().await;
    let service = config
        .services
        .iter()
        .find(|s| service_matches(s, group.as_deref(), &name))
        .ok_or(AppError::NotFound)?;

    if state.auth_config.enabled && !can_access_service(&user, service, &config.groups) {
        return Err(AppError::Forbidden);
    }

    Ok(Json(service.clone()))
}

async fn get_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<Service>, AppError> {
    get_service_impl(state, user, None, name).await
}

async fn get_service_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<Json<Service>, AppError> {
    get_service_impl(state, user, Some(group), name).await
}

/// Whether `user` may put a service in `group`: anyone without authentication; with it, a super-admin anywhere
/// and a group admin in that group only. The ungrouped scope belongs to super-admins.
fn check_service_scope(
    state: &AppState,
    user: &AuthUser,
    cfg: &MockConfig,
    group: Option<&str>,
) -> Result<(), AppError> {
    if !state.auth_config.enabled || user.is_super_admin {
        return Ok(());
    }
    let Some(group) = group else {
        return Err(AppError::Forbidden);
    };
    match cfg.groups.iter().find(|g| g.name == group) {
        Some(g) if can_write_in_group(user, g) => Ok(()),
        Some(_) => Err(AppError::Forbidden),
        None => Err(unknown_group(group)),
    }
}

fn unknown_group(group: &str) -> AppError {
    AppError::Validation(tr("The group \"{0}\" does not exist.", &[&group]))
}

/// The name a service is stored and routed under. Validation reads the name trimmed, so a name kept with its spaces
/// was accepted next to its namesake: a second service that looks like the first, at another URL.
fn trim_service_name(service: &mut Service) {
    let trimmed = service.name.trim();
    if trimmed.len() != service.name.len() {
        service.name = trimmed.to_string();
    }
}

/// Whether `service` can take its (group, name) slot in `cfg`, the service currently at `replacing` excepted:
/// the group must exist, the name must be free in that group, and an ungrouped service cannot be named like a
/// group code, since `/{code}/...` would then route to two places.
pub(super) fn check_service_slot(
    cfg: &MockConfig,
    service: &Service,
    replacing: Option<(Option<&str>, &str)>,
) -> Result<(), AppError> {
    let group = service.group_name.as_deref();
    if let Some(group) = group
        && !cfg.groups.iter().any(|g| g.name == group)
    {
        return Err(unknown_group(group));
    }
    let taken = cfg.services.iter().any(|s| {
        service_matches(s, group, &service.name)
            && replacing.is_none_or(|(g, n)| !service_matches(s, g, n))
    });
    if taken {
        return Err(AppError::Conflict(tr(
            "A service named \"{0}\" already exists in this group.",
            &[&service.name],
        )));
    }
    if group.is_none()
        && let Some(g) = cfg
            .groups
            .iter()
            .find(|g| g.code.eq_ignore_ascii_case(&service.name))
    {
        return Err(AppError::Conflict(tr(
            "\"{0}\" is the URL code of the group \"{1}\": an ungrouped service cannot use it as its name.",
            &[&service.name, &g.name],
        )));
    }
    Ok(())
}

/// With `PROXY_ALLOWED_TARGETS` set, a target that enters the configuration (a new service, a changed target, an
/// address that a rule calls back whatever the request) is judged as a connection to it would be (decision 3). A target already stored for this service is not judged again: it is at
/// each connection anyway, and an edit of a rule is not refused for a target saved before the list.
pub(super) async fn check_target(
    state: &AppState,
    service: &Service,
    stored: Option<&Service>,
) -> Result<(), AppError> {
    let Some(targets) = state.proxy.allowed_targets() else {
        return Ok(());
    };
    let known = stored.map(written_origins).unwrap_or_default();
    let mut entering: Vec<String> = written_origins(service)
        .difference(&known)
        .cloned()
        .collect();
    let target = &service.real_target_url;
    if !target.trim().is_empty() && stored.is_none_or(|s| s.real_target_url != *target) {
        entering.push(target.clone());
    }
    for target in entering {
        targets.check(&target).await.map_err(|objection| {
            let message = objection.message();
            tracing::warn!(service = %service.name, reason = %message, "service rejected: target outside PROXY_ALLOWED_TARGETS");
            AppError::Validation(message)
        })?;
    }
    Ok(())
}

async fn create_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    JsonBody(mut service): JsonBody<Service>,
) -> Result<(StatusCode, Json<Service>), AppError> {
    trim_service_name(&mut service);
    crate::server::automatic::keep_written_marks(&mut service, None);
    if let Err(e) = validate_service(&service) {
        tracing::warn!(service = %service.name, field = %e.field, reason = %e.message, "service rejected");
        return Err(AppError::Validation(e.message));
    }
    // The right to create is checked again under the write lock; here it comes before the lookup of the target, which
    // would tell a user without that right where a name resolves.
    let current = state.store.snapshot().await;
    check_service_scope(&state, &user, &current, service.group_name.as_deref())?;
    check_target(&state, &service, None).await?;

    let updated = state
        .store
        .try_update(|cfg| {
            check_service_scope(&state, &user, cfg, service.group_name.as_deref())?;
            check_service_slot(cfg, &service, None)?;
            cfg.services.push(service.clone());
            Ok(())
        })
        .await
        .map_err(AppError::Store)??;

    updated
        .services
        .iter()
        .find(|s| service_matches(s, service.group_name.as_deref(), &service.name))
        .cloned()
        .map(|s| (StatusCode::CREATED, Json(s)))
        .ok_or(AppError::NotFound)
}

async fn update_service_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
    mut service: Service,
) -> Result<Json<Service>, AppError> {
    trim_service_name(&mut service);
    if let Err(e) = validate_service(&service) {
        tracing::warn!(service = %name, field = %e.field, reason = %e.message, "service rejected");
        return Err(AppError::Validation(e.message));
    }
    {
        // The rights are checked again under the write lock; here they come before the lookup of the target, which
        // would tell a user without them where a name resolves.
        let current = state.store.snapshot().await;
        let stored = current
            .services
            .iter()
            .find(|s| service_matches(s, group.as_deref(), &name))
            .ok_or(AppError::NotFound)?;
        if state.auth_config.enabled && !can_access_service(&user, stored, &current.groups) {
            return Err(AppError::Forbidden);
        }
        if service.group_name != stored.group_name {
            check_service_scope(&state, &user, &current, service.group_name.as_deref())?;
        }
        check_target(&state, &service, Some(stored)).await?;
    }

    let updated = state
        .store
        .try_update(|cfg| {
            let index = cfg
                .services
                .iter()
                .position(|s| service_matches(s, group.as_deref(), &name))
                .ok_or(AppError::NotFound)?;
            if state.auth_config.enabled
                && !can_access_service(&user, &cfg.services[index], &cfg.groups)
            {
                return Err(AppError::Forbidden);
            }
            // Moving a service needs the right to create it where it goes, or a group member could push
            // services into groups (and URL prefixes) they do not belong to.
            if service.group_name != cfg.services[index].group_name {
                check_service_scope(&state, &user, cfg, service.group_name.as_deref())?;
            }
            check_service_slot(cfg, &service, Some((group.as_deref(), &name)))?;
            let mut kept = service.clone();
            crate::server::automatic::keep_written_marks(&mut kept, Some(&cfg.services[index]));
            let before = std::mem::replace(&mut cfg.services[index], kept);
            crate::server::situations::follow_renames(cfg, &before, &service);
            Ok(())
        })
        .await
        .map_err(AppError::Store)??;

    updated
        .services
        .iter()
        .find(|s| service_matches(s, service.group_name.as_deref(), &service.name))
        .cloned()
        .map(Json)
        .ok_or(AppError::NotFound)
}

async fn update_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    JsonBody(service): JsonBody<Service>,
) -> Result<Json<Service>, AppError> {
    update_service_impl(state, user, None, name, service).await
}

async fn update_service_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
    JsonBody(service): JsonBody<Service>,
) -> Result<Json<Service>, AppError> {
    update_service_impl(state, user, Some(group), name, service).await
}

async fn delete_service_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
) -> Result<StatusCode, AppError> {
    if state.auth_config.enabled {
        require_super_admin(&user)?;
    }

    let updated = state
        .store
        .update(|cfg| {
            cfg.services
                .retain(|s| !service_matches(s, group.as_deref(), &name));
        })
        .await
        .map_err(AppError::Store)?;

    if updated
        .services
        .iter()
        .any(|s| service_matches(s, group.as_deref(), &name))
    {
        Err(AppError::NotFound)
    } else {
        Ok(StatusCode::NO_CONTENT)
    }
}

async fn delete_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<StatusCode, AppError> {
    delete_service_impl(state, user, None, name).await
}

async fn delete_service_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    delete_service_impl(state, user, Some(group), name).await
}

#[derive(serde::Deserialize)]
struct TogglePayload {
    is_mocked: bool,
}

async fn toggle_service_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
    payload: TogglePayload,
) -> Result<Json<Service>, AppError> {
    {
        let config = state.store.snapshot().await;
        let svc = config
            .services
            .iter()
            .find(|s| service_matches(s, group.as_deref(), &name))
            .ok_or(AppError::NotFound)?;

        if state.auth_config.enabled && !can_access_service(&user, svc, &config.groups) {
            return Err(AppError::Forbidden);
        }
    }

    let updated = state
        .store
        .update(|cfg| {
            if let Some(svc) = cfg
                .services
                .iter_mut()
                .find(|s| service_matches(s, group.as_deref(), &name))
            {
                svc.is_mocked = payload.is_mocked;
            }
        })
        .await
        .map_err(AppError::Store)?;

    updated
        .services
        .iter()
        .find(|s| service_matches(s, group.as_deref(), &name))
        .cloned()
        .map(Json)
        .ok_or(AppError::NotFound)
}

async fn toggle_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    JsonBody(payload): JsonBody<TogglePayload>,
) -> Result<Json<Service>, AppError> {
    toggle_service_impl(state, user, None, name, payload).await
}

async fn toggle_service_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
    JsonBody(payload): JsonBody<TogglePayload>,
) -> Result<Json<Service>, AppError> {
    toggle_service_impl(state, user, Some(group), name, payload).await
}

async fn ping_service_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
) -> Result<Json<crate::engine::PingStatus>, AppError> {
    let target_url = {
        let config = state.store.snapshot().await;
        let svc = config
            .services
            .iter()
            .find(|s| service_matches(s, group.as_deref(), &name))
            .ok_or(AppError::NotFound)?;

        if state.auth_config.enabled && !can_access_service(&user, svc, &config.groups) {
            return Err(AppError::Forbidden);
        }

        svc.real_target_url.clone()
    };

    // Keyed by group and name, like the services: two services of the same name in two groups have their own
    // targets. The unit separator cannot appear in a group or service name.
    let cache_key = format!("{}\u{1f}{name}", group.as_deref().unwrap_or(""));
    if let Some(cached) =
        state
            .ping_cache
            .get_fresh(&cache_key, &target_url, crate::server::ping::PING_TTL_MS)
    {
        return Ok(Json(cached));
    }

    let status = state.proxy.ping(&target_url).await;
    // A refusal opened no connection, so asking again costs nothing; its reason is in the language of who asked.
    if !status.refused {
        state
            .ping_cache
            .set(&cache_key, &target_url, status.clone());
    }
    Ok(Json(status))
}

async fn ping_service(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<crate::engine::PingStatus>, AppError> {
    ping_service_impl(state, user, None, name).await
}

async fn ping_service_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
) -> Result<Json<crate::engine::PingStatus>, AppError> {
    ping_service_impl(state, user, Some(group), name).await
}

#[derive(serde::Deserialize)]
struct ReorderPayload {
    order: Vec<String>,
}

async fn reorder_rules_impl(
    state: AppState,
    user: AuthUser,
    group: Option<String>,
    name: String,
    payload: ReorderPayload,
) -> Result<Json<Service>, AppError> {
    {
        let config = state.store.snapshot().await;
        let svc = config
            .services
            .iter()
            .find(|s| service_matches(s, group.as_deref(), &name))
            .ok_or(AppError::NotFound)?;

        if state.auth_config.enabled && !can_access_service(&user, svc, &config.groups) {
            return Err(AppError::Forbidden);
        }
    }

    let updated = state
        .store
        .update(|cfg| {
            if let Some(svc) = cfg
                .services
                .iter_mut()
                .find(|s| service_matches(s, group.as_deref(), &name))
            {
                let mut reordered = Vec::with_capacity(svc.rules.len());
                for rule_name in &payload.order {
                    if let Some(pos) = svc.rules.iter().position(|r| &r.name == rule_name) {
                        reordered.push(svc.rules.remove(pos));
                    }
                }
                reordered.append(&mut svc.rules);
                svc.rules = reordered;
            }
        })
        .await
        .map_err(AppError::Store)?;

    updated
        .services
        .iter()
        .find(|s| service_matches(s, group.as_deref(), &name))
        .cloned()
        .map(Json)
        .ok_or(AppError::NotFound)
}

async fn reorder_rules(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    JsonBody(payload): JsonBody<ReorderPayload>,
) -> Result<Json<Service>, AppError> {
    reorder_rules_impl(state, user, None, name, payload).await
}

async fn reorder_rules_grouped(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((group, name)): Path<(String, String)>,
    JsonBody(payload): JsonBody<ReorderPayload>,
) -> Result<Json<Service>, AppError> {
    reorder_rules_impl(state, user, Some(group), name, payload).await
}

// --------------- Groups ---------------

async fn list_groups(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Json<Vec<Group>> {
    let config = state.store.snapshot().await;
    if user.is_super_admin {
        return Json(config.groups.clone());
    }
    let visible: Vec<Group> = config
        .groups
        .iter()
        .filter(|g| belongs_to(&user, g))
        .cloned()
        .collect();
    Json(visible)
}

async fn get_group(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<Json<Group>, AppError> {
    let config = state.store.snapshot().await;
    let group = config
        .groups
        .iter()
        .find(|g| g.name == name)
        .ok_or(AppError::NotFound)?;

    if !can_read_group(&state, &user, group) {
        return Err(AppError::Forbidden);
    }

    Ok(Json(group.clone()))
}

fn can_read_group(state: &AppState, user: &AuthUser, group: &Group) -> bool {
    !state.auth_config.enabled || belongs_to(user, group)
}

/// Normalizes `group` (trimmed name, lowercase code, a generated code when none is given) and checks that it fits
/// in `cfg`, the group currently named `replacing` excepted: a name a browser can address and a 5-character alphanumeric code,
/// both unique, a code whose address is not an internal route (`/api…` would reach none of its services), and a code
/// that no ungrouped service uses as its name (`/{code}/...` would route to both).
fn check_group_identity(
    cfg: &MockConfig,
    mut group: Group,
    replacing: Option<&str>,
) -> Result<Group, AppError> {
    group.name = group.name.trim().to_string();
    if group.name.is_empty() {
        return Err(AppError::Validation(tr("The group name is required.", &[])));
    }
    // The name is a segment of the group's address, and a browser resolves these two before it sends the request,
    // encoded or not: the interface could neither open, rename nor delete the group.
    if group.name == "." || group.name == ".." {
        return Err(AppError::Validation(tr(
            "A group cannot be named \"{0}\": a browser could not open its address. Choose another name.",
            &[&group.name],
        )));
    }
    let others: Vec<&Group> = cfg
        .groups
        .iter()
        .filter(|g| Some(g.name.as_str()) != replacing)
        .collect();
    if others
        .iter()
        .any(|g| g.name.eq_ignore_ascii_case(&group.name))
    {
        return Err(AppError::Conflict(tr(
            "A group named \"{0}\" already exists.",
            &[&group.name],
        )));
    }
    check_tables(&group.tables).map_err(|e| AppError::Validation(e.message))?;
    check_situations(&group.situations).map_err(|e| AppError::Validation(e.message))?;
    group.code = if group.code.trim().is_empty() {
        let existing: Vec<String> = cfg.groups.iter().map(|g| g.code.clone()).collect();
        crate::server::codegen::generate_code(&group.name, &existing)
    } else {
        group.code.trim().to_lowercase()
    };
    if group.code.len() != 5 || !group.code.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        return Err(AppError::Validation(tr(
            "A group code is exactly 5 letters or digits.",
            &[],
        )));
    }
    if crate::server::validation::is_internal_group_code(&group.code) {
        return Err(AppError::Validation(tr(
            "The code \"{0}\" cannot be used: the services of the group would be reached at \"/{0}/...\", and Mimicway keeps the addresses that start with \"/api\" for itself. Choose another code.",
            &[&group.code],
        )));
    }
    if others
        .iter()
        .any(|g| g.code.eq_ignore_ascii_case(&group.code))
    {
        return Err(AppError::Conflict(tr(
            "The code \"{0}\" is already used by another group.",
            &[&group.code],
        )));
    }
    if let Some(s) = cfg
        .services
        .iter()
        .find(|s| s.group_name.is_none() && s.name.eq_ignore_ascii_case(&group.code))
    {
        return Err(AppError::Conflict(tr(
            "The code \"{0}\" is the name of the ungrouped service \"{1}\": choose another code.",
            &[&group.code, &s.name],
        )));
    }
    Ok(group)
}

/// Anyone who signed in, and an admin token: another one works in the groups it names.
fn may_create_group(user: &AuthUser) -> bool {
    user.token.is_none() || user.is_super_admin
}

async fn create_group(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    JsonBody(mut group): JsonBody<Group>,
) -> Result<(StatusCode, Json<Group>), AppError> {
    if !may_create_group(&user) {
        return Err(AppError::Forbidden);
    }
    // A token is nobody: a group made by one has the admins it was given.
    if user.token.is_none() && !group.admins.contains(&user.username) {
        group.admins.push(user.username.clone());
    }

    let mut created_name = String::new();
    let updated = state
        .store
        .try_update(|cfg| {
            let group = check_group_identity(cfg, group, None)?;
            created_name = group.name.clone();
            cfg.groups.push(group);
            Ok(())
        })
        .await
        .map_err(AppError::Store)??;

    updated
        .groups
        .iter()
        .find(|g| g.name == created_name)
        .cloned()
        .map(|g| (StatusCode::CREATED, Json(g)))
        .ok_or(AppError::NotFound)
}

/// A group as `PUT /groups/{name}` takes it: it keeps what this does not say.
#[derive(serde::Deserialize)]
struct GroupUpdate {
    name: String,
    code: String,
    admins: Option<Vec<String>>,
    members: Option<Vec<String>>,
    tables: Option<crate::models::Tables>,
    situations: Option<Vec<Situation>>,
}

async fn update_group(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    JsonBody(update): JsonBody<GroupUpdate>,
) -> Result<Json<Group>, AppError> {
    let mut new_name = String::new();
    let updated = state
        .store
        .try_update(|cfg| {
            let index = cfg
                .groups
                .iter()
                .position(|g| g.name == name)
                .ok_or(AppError::NotFound)?;
            if state.auth_config.enabled && !can_manage_group(&user, &cfg.groups[index]) {
                return Err(AppError::Forbidden);
            }
            let kept = &cfg.groups[index];
            let group = Group {
                name: update.name,
                code: update.code,
                admins: update.admins.unwrap_or_else(|| kept.admins.clone()),
                members: update.members.unwrap_or_else(|| kept.members.clone()),
                tables: update.tables.unwrap_or_else(|| kept.tables.clone()),
                situations: (update.situations).unwrap_or_else(|| kept.situations.clone()),
            };
            let group = check_group_identity(cfg, group, Some(&name))?;
            // Services point to their group by name: a rename left them in a group that no longer existed.
            for service in cfg.services.iter_mut() {
                if service.group_name.as_deref() == Some(name.as_str()) {
                    service.group_name = Some(group.name.clone());
                }
            }
            new_name = group.name.clone();
            cfg.groups[index] = group;
            Ok(())
        })
        .await
        .map_err(AppError::Store)??;

    updated
        .groups
        .iter()
        .find(|g| g.name == new_name)
        .cloned()
        .map(Json)
        .ok_or(AppError::NotFound)
}

async fn delete_group(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
) -> Result<StatusCode, AppError> {
    state
        .store
        .try_update(|cfg| {
            let existing = cfg
                .groups
                .iter()
                .find(|g| g.name == name)
                .ok_or(AppError::NotFound)?;
            if state.auth_config.enabled
                && !can_manage_group(&user, existing)
            {
                return Err(AppError::Forbidden);
            }
            cfg.groups.retain(|g| g.name != name);
            // The services of the group become ungrouped: each has to fit there as if created ungrouped, or the
            // deletion would leave two services in one slot, or one named like the URL code of a group.
            let ungrouped: Vec<Service> = cfg
                .services
                .iter()
                .filter(|s| s.group_name.as_deref() == Some(name.as_str()))
                .map(|s| Service {
                    group_name: None,
                    ..s.clone()
                })
                .collect();
            for service in &ungrouped {
                if check_service_slot(cfg, service, Some((Some(name.as_str()), &service.name))).is_err() {
                    return Err(AppError::Conflict(tr(
                        "The group \"{0}\" cannot be deleted: its service \"{1}\" would lose its group, and an ungrouped service or a group code already has that name. Rename or delete one of them first.",
                        &[&name, &service.name],
                    )));
                }
            }
            for service in cfg.services.iter_mut() {
                if service.group_name.as_deref() == Some(name.as_str()) {
                    service.group_name = None;
                }
            }
            Ok(())
        })
        .await
        .map_err(AppError::Store)??;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(serde::Deserialize)]
struct UpdateMembersPayload {
    #[serde(default)]
    admins: Vec<String>,
    #[serde(default)]
    members: Vec<String>,
}

async fn update_group_members(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    JsonBody(payload): JsonBody<UpdateMembersPayload>,
) -> Result<Json<Group>, AppError> {
    {
        let config = state.store.snapshot().await;
        let group = config
            .groups
            .iter()
            .find(|g| g.name == name)
            .ok_or(AppError::NotFound)?;

        if state.auth_config.enabled && !can_manage_group(&user, group) {
            return Err(AppError::Forbidden);
        }
    }

    let updated = state
        .store
        .update(|cfg| {
            if let Some(g) = cfg.groups.iter_mut().find(|g| g.name == name) {
                g.admins = payload.admins.clone();
                g.members = payload.members.clone();
            }
        })
        .await
        .map_err(AppError::Store)?;

    updated
        .groups
        .iter()
        .find(|g| g.name == name)
        .cloned()
        .map(Json)
        .ok_or(AppError::NotFound)
}

#[derive(serde::Deserialize)]
struct UpdateTablesPayload {
    tables: crate::models::Tables,
}

async fn update_group_tables(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    JsonBody(UpdateTablesPayload { tables }): JsonBody<UpdateTablesPayload>,
) -> Result<Json<Group>, AppError> {
    check_tables(&tables).map_err(|e| AppError::Validation(e.message))?;
    update_part_of_group(state, user, name, |group| group.tables = tables).await
}

#[derive(serde::Deserialize)]
struct UpdateSituationsPayload {
    situations: Vec<Situation>,
}

async fn update_group_situations(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    JsonBody(UpdateSituationsPayload { situations }): JsonBody<UpdateSituationsPayload>,
) -> Result<Json<Group>, AppError> {
    check_situations(&situations).map_err(|e| AppError::Validation(e.message))?;
    update_part_of_group(state, user, name, |group| group.situations = situations).await
}

/// One part of a group alone: what somebody else changes in it meanwhile, its members among others, stays.
async fn update_part_of_group(
    state: AppState,
    user: AuthUser,
    name: String,
    update: impl FnOnce(&mut Group),
) -> Result<Json<Group>, AppError> {
    let mut changed = None;
    state
        .store
        .try_update(|cfg| {
            let mut groups = cfg.groups.iter_mut();
            let group = groups.find(|g| g.name == name).ok_or(AppError::NotFound)?;
            if state.auth_config.enabled && !can_write_in_group(&user, group) {
                return Err(AppError::Forbidden);
            }
            update(group);
            changed = Some(group.clone());
            Ok(())
        })
        .await
        .map_err(AppError::Store)??;
    changed.map(Json).ok_or(AppError::NotFound)
}

// --------------- Situations ---------------
// Which situation of each group is on (`server::situations`). Nothing of the configuration changes: whoever reads the
// group may turn one on, as they set the state of its services.

/// The situation that is on, by group; a group that has none on is left out.
async fn situations_on(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Json<std::collections::BTreeMap<String, String>> {
    let config = state.store.snapshot().await;
    let groups = config.groups.iter();
    let seen = groups.filter(|group| can_read_group(&state, &user, group));
    let on = seen.filter_map(|group| Some((group.name.clone(), state.situations.on(group)?)));
    Json(on.collect())
}

#[derive(serde::Deserialize, serde::Serialize)]
struct SituationOn {
    /// None: every rule gives its usual response again.
    situation: Option<String>,
}

async fn turn_situation_on(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(name): Path<String>,
    JsonBody(to): JsonBody<SituationOn>,
) -> Result<Json<SituationOn>, AppError> {
    // No change of the group happens within this step.
    let turn = |config: &MockConfig| {
        let group = config.groups.iter().find(|g| g.name == name);
        let group = group.ok_or(AppError::NotFound)?;
        if !can_read_group(&state, &user, group) {
            return Err(AppError::Forbidden);
        }
        match state.situations.turn_on(group, to.situation.as_deref()) {
            true => Ok(()),
            false => Err(AppError::Validation(tr(
                "The group \"{0}\" has no situation \"{1}\".",
                &[&name, &to.situation.as_deref().unwrap_or_default()],
            ))),
        }
    };
    state.store.with_current(turn).await?;
    Ok(Json(to))
}

// --------------- Helpers & Errors ---------------

// --------------- Script validation ---------------

#[derive(serde::Deserialize)]
struct ValidateScriptRequest {
    script: String,
}

#[derive(serde::Serialize)]
struct ValidateScriptResponse {
    valid: bool,
    error: Option<String>,
}

async fn validate_script(
    State(state): State<AppState>,
    JsonBody(req): JsonBody<ValidateScriptRequest>,
) -> Json<ValidateScriptResponse> {
    match state.script_engine.validate(&req.script) {
        Ok(()) => Json(ValidateScriptResponse {
            valid: true,
            error: None,
        }),
        Err(e) => Json(ValidateScriptResponse {
            valid: false,
            error: Some(e),
        }),
    }
}

// --------------- Import of an API description ---------------
//
// Reads the document into a draft and gives it back: nothing is stored, nothing is sent over the network, and the
// references that leave the document are not followed. The caller creates the service by `POST /api/services`, which
// checks its rights, like a service made by hand.

#[derive(serde::Deserialize)]
struct ReadOpenApiRequest {
    /// The text of the document, JSON or YAML.
    document: String,
}

#[derive(serde::Deserialize)]
struct ReadWsdlRequest {
    /// The WSDL, and the files it imports.
    files: Vec<crate::server::wsdl::File>,
}

async fn read_openapi(JsonBody(req): JsonBody<ReadOpenApiRequest>) -> axum::response::Response {
    read_description(move || crate::server::openapi::read(&req.document)).await
}

async fn read_wsdl(JsonBody(req): JsonBody<ReadWsdlRequest>) -> axum::response::Response {
    read_description(move || crate::server::wsdl::read(&req.files)).await
}

static DESCRIPTION_READING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

async fn read_description(
    read: impl FnOnce() -> Result<crate::server::openapi::Draft, String> + Send + 'static,
) -> axum::response::Response {
    // Up to a few hundred milliseconds for the largest documents: off the threads that serve the requests.
    // One at a time: a hostile document takes tens of MiB while it is read. The turn ends with the reading, whether or
    // not the caller is still there.
    let Ok(turn) = DESCRIPTION_READING.acquire().await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let language = crate::i18n::current();
    let read = tokio::task::spawn_blocking(move || {
        let _turn = turn;
        crate::i18n::work_in_language(language, read)
    })
    .await;
    match read {
        Ok(Ok(draft)) => Json(draft).into_response(),
        Ok(Err(reason)) => AppError::Validation(reason).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// The body of the refusal of a document, as the route sends it.
#[cfg(test)]
pub(super) async fn openapi_refusal(document: &str) -> String {
    let request = ReadOpenApiRequest {
        document: document.into(),
    };
    let response = read_openapi(JsonBody(request)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(response.into_body(), 10_000).await;
    String::from_utf8(body.unwrap().to_vec()).unwrap()
}

// --------------- Rule tester (read-only replay) ---------------
//
// Stateless: the UI sends the rule being edited, saved or not, and a request captured earlier (CapturedRequest);
// the handler rebuilds the request, evaluates the rule on it (MatchEngine::evaluate_rule_test) and runs its scripts.
// Nothing is stored, nothing is sent over the network. Any signed-in user may call it: it reads no service from the
// configuration, and the captured request it replays is one the caller already received from /api/logs.

#[derive(serde::Deserialize, Default)]
struct RuleTestCapturedRequest {
    method: String,
    remaining_path: String,
    /// The whole path of the request, for `{{self_url}}`; an older caller does not send it.
    #[serde(default)]
    path: String,
    #[serde(default)]
    path_params: HashMap<String, String>,
    #[serde(default)]
    query_params: HashMap<String, String>,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    body_truncated: bool,
    #[serde(default)]
    content_type: Option<String>,
    /// The state the service was in, `None` for the one it starts in.
    #[serde(default)]
    state: Option<String>,
}

impl RuleTestCapturedRequest {
    fn into_data(self, tables: impl Into<TablesInReach>) -> RequestData {
        RequestData {
            query_params: self.query_params,
            headers: self.headers,
            body: self.body.into_bytes(),
            content_type: self.content_type,
            path_params: self.path_params,
            method: self.method,
            remaining_path: self.remaining_path,
            state: self.state,
            tables: tables.into(),
        }
    }
}

#[derive(serde::Deserialize, Default)]
struct RuleTestRequest {
    fake_data_locale: Option<String>,
    /// That of the service.
    clock: Option<String>,
    method: String,
    sub_path: Option<String>,
    conditions: ConditionGroup,
    #[serde(default)]
    state: Option<crate::models::RuleState>,
    // Optional, for UIs that do not send them. The script runs under the production conditions (the rule matches and
    // is not a proxy rule, see run_rule_script in intercept.rs) and against the captured request itself, never an empty
    // one, so that a script such as `parse_json(request.body).len()` is not reported as failing for lack of a body.
    #[serde(default)]
    action: RuleAction,
    #[serde(default)]
    script: Option<String>,
    // The response headers of the rule, to show how their templates render against the captured request.
    #[serde(default)]
    response_headers: Vec<crate::models::HeaderEntry>,
    /// Those of the service, for a rule that reads one.
    #[serde(default)]
    tables: crate::models::Tables,
    request: RuleTestCapturedRequest,
}

// A response header as the rule would send it for the captured request.
#[derive(serde::Serialize)]
struct RenderedHeader {
    name: String,
    value: String,
}

#[derive(serde::Serialize)]
struct ScriptExecutionError {
    message: String,
}

// What a script returned (value and fields, see ScriptResult). A script can run without error and still produce
// something its author did not expect (a misspelled key, a nested path that {{script.field}} cannot reach): the
// tester shows the result so that this is seen before the rule is saved.
#[derive(serde::Serialize)]
struct ScriptExecutionResult {
    value: String,
    fields: HashMap<String, String>,
}

#[derive(serde::Serialize)]
struct RuleTestResponse {
    method_matches: bool,
    sub_path_matches: bool,
    path_params: HashMap<String, String>,
    // Whether the service was in the state the rule asks for, when the request came.
    state_matches: bool,
    overall_matched: bool,
    body_truncated: bool,
    // The request asks for a time that cannot be read: a mock answers it with a 400.
    unreadable_time: bool,
    all_of: Vec<ConditionEvaluation>,
    any_of: Vec<ConditionEvaluation>,
    // The script's error, replayed against the captured request (one item at most); empty when the rule does not match
    // (the script does not run then, as in production) or has no script. In production a failing script never blocks the response: the error
    // only reaches the server log and the template gets an empty result. This field is where a user sees it.
    script_errors: Vec<ScriptExecutionError>,
    // What the script returned when it ran without error: a script appears either here or in script_errors.
    script_results: Vec<ScriptExecutionResult>,
    // The response headers rendered as in production, when the rule matches and is not a proxy rule; empty
    // otherwise. `{{seq}}` renders 0: the tester reads no service, so it neither reads nor moves a call counter.
    response_headers: Vec<RenderedHeader>,
}

fn only_in(state: &Option<crate::models::RuleState>) -> Option<&str> {
    state.as_ref()?.only_in.as_deref()
}

async fn test_rule(
    State(state): State<AppState>,
    Extension(_user): Extension<AuthUser>,
    JsonBody(payload): JsonBody<RuleTestRequest>,
) -> Json<RuleTestResponse> {
    let locale = crate::engine::fake::Locale::of(payload.fake_data_locale.as_deref());
    let clock = asked_time(&payload);
    let of_service = payload.clock.clone();
    let asked = Clock::of(of_service.as_deref(), clock.as_deref());
    let clock = asked.or_else(|| Clock::of(of_service.as_deref(), None));
    let replay = || replay_rule(&state, payload);
    let replay = || CLOCK.sync_scope(clock.unwrap_or_default(), replay);
    let Json(mut replayed) = crate::engine::fake::LOCALE.sync_scope(locale, replay);
    replayed.unreadable_time = asked.is_none();
    Json(replayed)
}

/// The time the captured request asks for.
fn asked_time(payload: &RuleTestRequest) -> Option<String> {
    let request = &payload.request;
    // One by one: a name that HTTP refuses does not hide the others.
    let headers = request.headers.iter().filter_map(|(name, value)| {
        let name = axum::http::HeaderName::from_bytes(name.as_bytes()).ok()?;
        Some((
            name,
            axum::http::HeaderValue::from_bytes(value.as_bytes()).ok()?,
        ))
    });
    let asked = crate::server::scenarios::Asked {
        headers: &headers.collect(),
        query: &request.query_params,
    };
    asked
        .name(&crate::server::scenarios::TIME)
        .map(str::to_string)
}

fn replay_rule(state: &AppState, payload: RuleTestRequest) -> Json<RuleTestResponse> {
    let body_truncated = payload.request.body_truncated;
    let request_path = payload.request.path.clone();
    let req = payload.request.into_data(payload.tables);

    let outcome = MatchEngine::evaluate_rule_test(
        RuleTestInput {
            method: &payload.method,
            sub_path: &payload.sub_path,
            conditions: &payload.conditions,
            only_in: only_in(&payload.state),
        },
        &req,
    );

    // As in production: the script runs only when the rule matches and is not a proxy rule (a proxied request renders
    // no template).
    let mut script_errors = Vec::new();
    let mut script_results = Vec::new();
    let mut script_result = None;
    let renders = outcome.overall_matched && payload.action != RuleAction::Proxy;
    if let Some(code) = &payload.script
        && renders
    {
        let script_ctx = ScriptContext {
            body: String::from_utf8_lossy(&req.body).into_owned(),
            headers: req.headers.clone(),
            query_params: req.query_params.clone(),
            path_params: outcome.path_params.clone(),
        };
        match state.script_engine.execute(code, &script_ctx) {
            Err(message) => script_errors.push(ScriptExecutionError { message }),
            Ok(result) => {
                script_results.push(ScriptExecutionResult {
                    value: result.value.clone(),
                    fields: result.fields.clone(),
                });
                script_result = Some(result);
            }
        }
    }

    let response_headers = if renders {
        let ctx = crate::engine::TemplateContext {
            state: req.state.as_deref().unwrap_or(START),
            path_params: &outcome.path_params,
            query_params: &req.query_params,
            headers: &req.headers,
            request_body: &req.body,
            request_path: &request_path,
            seq_counter: 0,
            script_result: script_result.as_ref(),
            row: MatchEngine::row_of(&payload.conditions, &req, &outcome.path_params),
        };
        crate::engine::TemplateRenderer::render_headers(&payload.response_headers, &ctx)
            .into_iter()
            .map(|(name, value)| RenderedHeader { name, value })
            .collect()
    } else {
        Vec::new()
    };

    Json(RuleTestResponse {
        method_matches: outcome.method_matches,
        sub_path_matches: outcome.sub_path_matches,
        path_params: outcome.path_params,
        state_matches: outcome.state_matches,
        overall_matched: outcome.overall_matched,
        body_truncated,
        unreadable_time: false,
        all_of: outcome.group.all_of,
        any_of: outcome.group.any_of,
        script_errors,
        script_results,
        response_headers,
    })
}

// --------------- Why this answer ---------------
//
// Stateless, like the rule tester: the UI sends the rules of the service, as it read them, and a request of the log;
// engine::explanation says which rule explains its answer. The caller reads its own service and its own log, so any
// signed-in user may call it.

#[derive(serde::Deserialize)]
struct ExplanationRequest {
    rules: Vec<Rule>,
    /// The rule the log names; without it, the nearest one is looked for.
    #[serde(default)]
    answered: Option<String>,
    /// Those of the service, when one of its rules reads one.
    #[serde(default)]
    tables: crate::models::Tables,
    request: RuleTestCapturedRequest,
}

#[derive(serde::Serialize)]
struct ExplanationResponse {
    /// `None` when the rule that answered is not there any more, or when there is no rule at all.
    explanation: Option<Explanation>,
}

async fn explain_answer(
    Extension(_user): Extension<AuthUser>,
    JsonBody(payload): JsonBody<ExplanationRequest>,
) -> Json<ExplanationResponse> {
    // The log writes a body as text: what was no text in it is lost.
    let sent = &payload.request;
    let whole_body = !sent.body_truncated && !sent.body.contains(char::REPLACEMENT_CHARACTER);
    let req = payload.request.into_data(payload.tables);
    let explanation = explain(
        &payload.rules,
        payload.answered.as_deref(),
        &req,
        whole_body,
    );
    Json(ExplanationResponse { explanation })
}

// --------------- Rule conflict detection (when saving) ---------------
//
// Stateless, like the rule tester: the UI sends the rule about to be saved, the service's other rules in their
// current order and the position the new rule will take; MatchEngine::find_rule_conflicts says which overlaps
// would hide one rule behind another. Informative only: it changes nothing, and any signed-in user may call it.

#[derive(serde::Deserialize)]
struct RuleConflictDraftRequest {
    method: String,
    sub_path: Option<String>,
    conditions: ConditionGroup,
    #[serde(default)]
    state: Option<crate::models::RuleState>,
}

#[derive(serde::Deserialize)]
struct OtherRuleConflictRequest {
    name: String,
    method: String,
    sub_path: Option<String>,
    conditions: ConditionGroup,
    #[serde(default)]
    state: Option<crate::models::RuleState>,
}

#[derive(serde::Deserialize)]
struct RuleConflictsRequest {
    draft: RuleConflictDraftRequest,
    other_rules: Vec<OtherRuleConflictRequest>,
    draft_position: usize,
}

#[derive(serde::Serialize)]
struct RuleConflictResponseItem {
    other_rule_name: String,
    winner: ConflictWinner,
}

#[derive(serde::Serialize)]
struct RuleConflictsResponse {
    conflicts: Vec<RuleConflictResponseItem>,
}

async fn check_rule_conflicts(
    Extension(_user): Extension<AuthUser>,
    JsonBody(payload): JsonBody<RuleConflictsRequest>,
) -> Json<RuleConflictsResponse> {
    let draft = RuleConflictDraft {
        method: &payload.draft.method,
        sub_path: &payload.draft.sub_path,
        conditions: &payload.draft.conditions,
        only_in: only_in(&payload.draft.state),
    };
    let other_rules: Vec<OtherRuleConflictInput> = payload
        .other_rules
        .iter()
        .map(|r| OtherRuleConflictInput {
            name: &r.name,
            method: &r.method,
            sub_path: &r.sub_path,
            conditions: &r.conditions,
            only_in: only_in(&r.state),
        })
        .collect();

    let conflicts = MatchEngine::find_rule_conflicts(&draft, &other_rules, payload.draft_position);

    Json(RuleConflictsResponse {
        conflicts: conflicts
            .into_iter()
            .map(|c| RuleConflictResponseItem {
                other_rule_name: c.other_rule_name,
                winner: c.winner,
            })
            .collect(),
    })
}

fn ensure_group_codes(groups: &mut [Group]) {
    let mut existing_codes: Vec<String> = groups
        .iter()
        .filter(|g| !g.code.trim().is_empty())
        .map(|g| g.code.clone())
        .collect();
    for group in groups.iter_mut() {
        if group.code.trim().is_empty() {
            let code = crate::server::codegen::generate_code(&group.name, &existing_codes);
            group.code = code.clone();
            existing_codes.push(code);
        }
    }
}

fn require_super_admin(user: &AuthUser) -> Result<(), AppError> {
    if !user.is_super_admin {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

pub(super) enum AppError {
    Store(crate::store::StoreError),
    NotFound,
    Validation(String),
    Conflict(String),
    Unauthorized,
    Forbidden,
    Unavailable,
}

impl IntoResponse for AppError {
    fn into_response(self) -> axum::response::Response {
        match self {
            // A cap reached, or mocks read from files, is the answer to this request, not a failure of the server.
            AppError::Store(
                crate::store::StoreError::OverQuota(msg) | crate::store::StoreError::ReadOnly(msg),
            ) => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "error": msg })),
            )
                .into_response(),
            AppError::Store(e) => {
                tracing::error!(error = %e, "store error");
                (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
            }
            AppError::NotFound => StatusCode::NOT_FOUND.into_response(),
            AppError::Validation(msg) => (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": msg })),
            )
                .into_response(),
            AppError::Conflict(msg) => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "error": msg })),
            )
                .into_response(),
            AppError::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": tr("Invalid credentials.", &[]) })),
            )
                .into_response(),
            AppError::Forbidden => (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "error": tr("Access denied.", &[]) })),
            )
                .into_response(),
            AppError::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(
                    serde_json::json!({ "error": tr("Authentication service unavailable.", &[]) }),
                ),
            )
                .into_response(),
        }
    }
}

#[cfg(test)]
mod access_tests;
#[cfg(test)]
mod authz_tests;
#[cfg(test)]
mod identity_tests;

#[cfg(test)]
mod suggestion_tests;

#[cfg(all(test, feature = "tcp-mock"))]
mod tcp_tests;

#[cfg(test)]
mod uniqueness_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_disposable_only_when_the_server_was_told_so() {
        use crate::settings::vars;
        assert!(!disposable_data(vars(&[])));
        assert!(!disposable_data(vars(&[("DISPOSABLE_DATA", "1")])));
        assert!(!disposable_data(vars(&[("DISPOSABLE_DATA", "false")])));
        assert!(disposable_data(vars(&[("DISPOSABLE_DATA", "true")])));
        assert!(disposable_data(vars(&[("DISPOSABLE_DATA", " TRUE ")])));
    }

    // require_super_admin() is what stands between any user and reset_config or restore_backup.
    #[test]
    fn require_super_admin_rejects_non_admin() {
        let user = AuthUser {
            username: "bob".into(),
            is_super_admin: false,
            token: None,
        };
        assert!(matches!(
            require_super_admin(&user),
            Err(AppError::Forbidden)
        ));
    }

    #[test]
    fn require_super_admin_accepts_admin() {
        let user = AuthUser {
            username: "alice".into(),
            is_super_admin: true,
            token: None,
        };
        assert!(require_super_admin(&user).is_ok());
    }

    // service_matches() alone decides which service a scoped handler acts on (get, update, delete, toggle, ping,
    // reorder): names are unique per group, not globally.
    fn svc_named(name: &str, group: Option<&str>) -> Service {
        Service {
            tables: Default::default(),
            collections: Vec::new(),
            name: name.into(),
            listen_path: "".into(),
            real_target_url: "http://example.com".into(),
            is_mocked: true,
            rewrite_directory_urls: false,
            group_name: group.map(|g| g.to_string()),
            wsdl_mode: crate::models::WsdlMode::default(),
            fake_data_locale: None,
            clock: None,
            rules: vec![],
            automatic: None,
        }
    }

    #[test]
    fn service_matches_same_name_same_group() {
        let s = svc_named("foo", Some("team-a"));
        assert!(service_matches(&s, Some("team-a"), "foo"));
    }

    #[test]
    fn service_matches_same_name_different_group_does_not_match() {
        let s = svc_named("foo", Some("team-a"));
        assert!(!service_matches(&s, Some("team-b"), "foo"));
    }

    #[test]
    fn service_matches_ungrouped_is_its_own_scope() {
        let grouped = svc_named("foo", Some("team-a"));
        let ungrouped = svc_named("foo", None);
        assert!(!service_matches(&grouped, None, "foo"));
        assert!(service_matches(&ungrouped, None, "foo"));
    }

    #[test]
    fn service_matches_different_name_never_matches() {
        let s = svc_named("foo", Some("team-a"));
        assert!(!service_matches(&s, Some("team-a"), "bar"));
    }

    // --- The real router on a real port, called with reqwest: a regression such as deleting a same-named service of
    // another group must fail `cargo test`, not only the browser suite.
    async fn spawn_test_app(config: MockConfig) -> String {
        crate::server::test_support::assert_consistent(&config);
        let data_dir = crate::server::test_support::temp_data_dir("api-test");
        std::fs::create_dir_all(&data_dir).unwrap();
        let store = crate::store::MockStore::new(data_dir.join("mock-config.yaml")).unwrap();
        store.replace(config).await.unwrap();
        store.flush().await;

        #[cfg(feature = "messaging-kafka")]
        let messaging = crate::messaging::MessagingState {
            message_log: crate::messaging::message_log::MessageLog::new(),
            reply_topic: None,
            publisher: crate::messaging::consumer::Publisher::None,
        };
        #[cfg(feature = "tcp-mock")]
        let tcp_runtime =
            crate::tcp::TcpRuntime::load_and_spawn(&data_dir, crate::tcp::LOOPBACK).await;
        let state = AppState {
            store,
            proxy: crate::engine::ProxyClient::new(),
            sequences: Default::default(),
            request_log: crate::server::request_log::RequestLog::new(),
            states: Default::default(),
            collections: Default::default(),
            situations: Default::default(),
            call_limits: Default::default(),
            callbacks: Default::default(),
            auth_config: crate::auth::AuthConfig {
                enabled: false,
                keycloak_url: String::new(),
                realm: String::new(),
                client_id: String::new(),
                super_admins: vec![],
                issuer: String::new(),
                show_reset_button: false,
            },
            keycloak: None,
            api_tokens: Default::default(),
            script_engine: crate::engine::script::ScriptEngine::new(),
            ping_cache: crate::server::ping::PingCache::new(),
            observation: crate::server::observation::ObservationState::new(),
            #[cfg(feature = "messaging-kafka")]
            messaging,
            #[cfg(feature = "tcp-mock")]
            tcp_runtime,
        };
        let app = crate::server::build_router(state, &data_dir);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://127.0.0.1:{port}/api")
    }

    fn groups_named(names: &[&str]) -> Vec<Group> {
        names
            .iter()
            .enumerate()
            .map(|(i, name)| Group {
                name: name.to_string(),
                code: format!("grp{i:02}"),
                admins: vec![],
                members: vec![],
                tables: Default::default(),
                situations: Vec::new(),
            })
            .collect()
    }

    fn ambiguous_services() -> Vec<Service> {
        vec![
            svc_named("shared-name", Some("team-a")),
            svc_named("shared-name", Some("team-b")),
            svc_named("shared-name", None),
        ]
    }

    #[tokio::test]
    async fn get_service_grouped_route_returns_only_the_matching_group() {
        let base = spawn_test_app(MockConfig {
            services: ambiguous_services(),
            groups: groups_named(&["team-a", "team-b"]),
        })
        .await;
        let client = reqwest::Client::new();

        let via_group_a = client
            .get(format!("{base}/groups/team-a/services/shared-name"))
            .send()
            .await
            .unwrap();
        assert_eq!(via_group_a.status(), 200);
        let svc: Service = via_group_a.json().await.unwrap();
        assert_eq!(svc.group_name.as_deref(), Some("team-a"));

        let via_flat = client
            .get(format!("{base}/services/shared-name"))
            .send()
            .await
            .unwrap();
        assert_eq!(via_flat.status(), 200);
        let svc: Service = via_flat.json().await.unwrap();
        assert_eq!(
            svc.group_name, None,
            "the route without a group must resolve to the ungrouped service, not to the first one found"
        );
    }

    #[tokio::test]
    async fn delete_ambiguous_service_only_removes_the_targeted_group() {
        let base = spawn_test_app(MockConfig {
            services: ambiguous_services(),
            groups: groups_named(&["team-a", "team-b"]),
        })
        .await;
        let client = reqwest::Client::new();

        let del = client
            .delete(format!("{base}/groups/team-a/services/shared-name"))
            .send()
            .await
            .unwrap();
        assert_eq!(del.status(), 204);

        let still_team_b = client
            .get(format!("{base}/groups/team-b/services/shared-name"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            still_team_b.status(),
            200,
            "the service of team-b must not be deleted"
        );

        let still_ungrouped = client
            .get(format!("{base}/services/shared-name"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            still_ungrouped.status(),
            200,
            "the ungrouped service must not be deleted"
        );

        let gone_team_a = client
            .get(format!("{base}/groups/team-a/services/shared-name"))
            .send()
            .await
            .unwrap();
        assert_eq!(gone_team_a.status(), 404);
    }

    #[tokio::test]
    async fn update_via_flat_route_does_not_touch_grouped_namesakes() {
        let base = spawn_test_app(MockConfig {
            services: ambiguous_services(),
            groups: groups_named(&["team-a", "team-b"]),
        })
        .await;
        let client = reqwest::Client::new();

        let mut updated = svc_named("shared-name", None);
        updated.real_target_url = "http://changed.example.com".into();
        let put = client
            .put(format!("{base}/services/shared-name"))
            .json(&updated)
            .send()
            .await
            .unwrap();
        assert_eq!(put.status(), 200);

        let team_a = client
            .get(format!("{base}/groups/team-a/services/shared-name"))
            .send()
            .await
            .unwrap()
            .json::<Service>()
            .await
            .unwrap();
        assert_eq!(
            team_a.real_target_url, "http://example.com",
            "team-a must not change through a PUT on the ungrouped route"
        );
    }

    // --- test_rule(): the stateless rule tester ---

    fn anon_user() -> AuthUser {
        AuthUser::anonymous()
    }

    // A minimal state to call test_rule() directly: only the script engine matters to these tests.
    async fn test_state() -> AppState {
        let data_dir = crate::server::test_support::temp_data_dir("scripttest");
        std::fs::create_dir_all(&data_dir).unwrap();
        let store = crate::store::MockStore::new(data_dir.join("mock-config.yaml")).unwrap();
        store
            .replace(MockConfig {
                services: vec![],
                groups: vec![],
            })
            .await
            .unwrap();

        #[cfg(feature = "messaging-kafka")]
        let messaging = crate::messaging::MessagingState {
            message_log: crate::messaging::message_log::MessageLog::new(),
            reply_topic: None,
            publisher: crate::messaging::consumer::Publisher::None,
        };
        #[cfg(feature = "tcp-mock")]
        let tcp_runtime =
            crate::tcp::TcpRuntime::load_and_spawn(&data_dir, crate::tcp::LOOPBACK).await;
        AppState {
            store,
            proxy: crate::engine::ProxyClient::new(),
            sequences: Default::default(),
            request_log: crate::server::request_log::RequestLog::new(),
            states: Default::default(),
            collections: Default::default(),
            situations: Default::default(),
            call_limits: Default::default(),
            callbacks: Default::default(),
            auth_config: crate::auth::AuthConfig {
                enabled: false,
                keycloak_url: String::new(),
                realm: String::new(),
                client_id: String::new(),
                super_admins: vec![],
                issuer: String::new(),
                show_reset_button: false,
            },
            keycloak: None,
            api_tokens: Default::default(),
            script_engine: crate::engine::script::ScriptEngine::new(),
            ping_cache: crate::server::ping::PingCache::new(),
            observation: crate::server::observation::ObservationState::new(),
            #[cfg(feature = "messaging-kafka")]
            messaging,
            #[cfg(feature = "tcp-mock")]
            tcp_runtime,
        }
    }

    #[tokio::test]
    async fn a_cap_reached_answers_409_with_the_message_that_names_it() {
        let mut state = test_state().await;
        let quotas = crate::store::Quotas {
            services_per_group: 1,
            ..state.store.quotas()
        };
        state.store = state.store.clone().with_quotas(quotas);
        let service = |name: &str| -> Service {
            serde_json::from_value(serde_json::json!({
                "name": name, "listen_path": format!("/{name}/*"), "real_target_url": "", "is_mocked": true,
                "group_name": null, "wsdl_mode": "auto", "rules": []
            }))
            .unwrap()
        };
        let created = create_service(
            State(state.clone()),
            Extension(anon_user()),
            JsonBody(service("a")),
        )
        .await;
        assert!(created.is_ok());

        let refused = create_service(
            State(state.clone()),
            Extension(anon_user()),
            JsonBody(service("b")),
        )
        .await
        .expect_err("the second service is past the cap")
        .into_response();
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        let body = axum::body::to_bytes(refused.into_body(), usize::MAX)
            .await
            .unwrap();
        let error = serde_json::from_slice::<serde_json::Value>(&body).unwrap()["error"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(error.contains("MAX_SERVICES_PER_GROUP"), "{error}");
    }

    fn empty_captured(method: &str, remaining_path: &str) -> RuleTestCapturedRequest {
        RuleTestCapturedRequest {
            state: None,
            method: method.into(),
            remaining_path: remaining_path.into(),
            path: String::new(),
            path_params: HashMap::new(),
            query_params: HashMap::new(),
            headers: HashMap::new(),
            body: String::new(),
            body_truncated: false,
            content_type: None,
        }
    }

    #[tokio::test]
    async fn test_rule_nominal_match_via_path_param() {
        let mut captured = empty_captured("GET", "/orders/42");
        captured.path_params.clear();
        let payload = RuleTestRequest {
            method: "GET".into(),
            sub_path: Some("/orders/{id}".into()),
            conditions: ConditionGroup {
                all_of: vec![crate::models::Condition {
                    source: crate::models::ConditionSource::PathParam("id".into()),
                    operator: crate::models::Operator::Eq("42".into()),
                }],
                any_of: vec![],
            },
            request: captured,
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(result.method_matches);
        assert!(result.sub_path_matches);
        assert!(result.overall_matched);
        assert_eq!(result.path_params.get("id").unwrap(), "42");
        assert!(result.all_of[0].matched);
        assert!(result.script_errors.is_empty());
    }

    #[tokio::test]
    async fn test_rule_reports_cross_source_hint_for_misplaced_query_param() {
        let mut captured = empty_captured("GET", "/orders/42");
        captured.path_params.insert("id".into(), "42".into());
        let payload = RuleTestRequest {
            method: "GET".into(),
            sub_path: None,
            conditions: ConditionGroup {
                all_of: vec![crate::models::Condition {
                    source: crate::models::ConditionSource::QueryParam("id".into()),
                    operator: crate::models::Operator::Eq("42".into()),
                }],
                any_of: vec![],
            },
            request: captured,
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(!result.overall_matched);
        assert!(!result.all_of[0].matched);
        let hint = result.all_of[0].hint.as_deref().unwrap();
        assert!(hint.contains("path parameter"));
    }

    #[tokio::test]
    async fn test_rule_method_mismatch_reported() {
        let payload = RuleTestRequest {
            method: "GET".into(),
            sub_path: None,
            conditions: ConditionGroup::default(),
            request: empty_captured("POST", "/anything"),
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(!result.method_matches);
        assert!(!result.overall_matched);
    }

    #[tokio::test]
    async fn test_rule_propagates_body_truncated_flag() {
        let mut captured = empty_captured("GET", "/x");
        captured.body_truncated = true;
        let payload = RuleTestRequest {
            method: "GET".into(),
            sub_path: None,
            conditions: ConditionGroup::default(),
            request: captured,
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(result.body_truncated);
    }

    #[tokio::test]
    async fn test_rule_shows_the_response_headers_rendered_for_the_captured_request() {
        let mut captured = empty_captured("POST", "/job/billing/build");
        captured
            .headers
            .insert("host".into(), "ci.local:7342".into());
        let headers = vec![
            crate::models::HeaderEntry {
                name: "Location".into(),
                value: "http://{{header.host}}/jenkins/queue/item/{{path.job}}-{{seq}}/".into(),
            },
            crate::models::HeaderEntry {
                name: "X-From".into(),
                value: "{{script}}".into(),
            },
        ];
        let payload = |action, method: &str| RuleTestRequest {
            method: method.into(),
            sub_path: Some("/job/{job}/build".into()),
            action,
            script: Some(r#""tester""#.into()),
            response_headers: headers.clone(),
            request: empty_captured("POST", "/job/billing/build"),
            ..Default::default()
        };
        let mut mock = payload(RuleAction::Mock, "POST");
        mock.request = captured;
        let state = test_state().await;
        let Json(result) =
            test_rule(State(state.clone()), Extension(anon_user()), JsonBody(mock)).await;
        let rendered: Vec<(&str, &str)> = result
            .response_headers
            .iter()
            .map(|h| (h.name.as_str(), h.value.as_str()))
            .collect();
        assert_eq!(
            rendered,
            vec![
                (
                    "Location",
                    "http://ci.local:7342/jenkins/queue/item/billing-0/"
                ),
                ("X-From", "tester"),
            ]
        );

        // As in production, nothing is rendered for a proxy rule or a rule that does not match.
        for request in [
            payload(RuleAction::Proxy, "POST"),
            payload(RuleAction::Mock, "GET"),
        ] {
            let Json(result) = test_rule(
                State(state.clone()),
                Extension(anon_user()),
                JsonBody(request),
            )
            .await;
            assert!(result.response_headers.is_empty());
        }
    }

    // --- test_rule(): script errors ---
    //
    // In production a failing script only reaches the server log; the tester is where a user sees it (`script_errors`).

    #[tokio::test]
    async fn test_rule_reports_script_execution_error_when_rule_matches() {
        let payload = RuleTestRequest {
            method: "GET".into(),
            sub_path: None,
            conditions: ConditionGroup::default(),
            // A function that does not exist: compiling the script (/api/script/validate) accepts it, only running it fails.
            script: Some("totally_undefined_fn(1, 2)".into()),
            request: empty_captured("GET", "/x"),
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(result.overall_matched);
        assert_eq!(result.script_errors.len(), 1);
        assert!(
            result.script_errors[0]
                .message
                .contains("totally_undefined_fn")
        );
    }

    #[tokio::test]
    async fn test_rule_no_script_execution_attempted_when_rule_does_not_match() {
        let payload = RuleTestRequest {
            method: "POST".into(),
            sub_path: None,
            conditions: ConditionGroup::default(),
            script: Some("totally_undefined_fn(1, 2)".into()),
            request: empty_captured("GET", "/x"),
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(
            !result.overall_matched,
            "GET is not POST: the rule must not match"
        );
        assert!(
            result.script_errors.is_empty(),
            "a script never runs for a rule that does not match, as in production"
        );
    }

    #[tokio::test]
    async fn test_rule_no_script_execution_attempted_for_proxy_action() {
        let payload = RuleTestRequest {
            method: "GET".into(),
            sub_path: None,
            conditions: ConditionGroup::default(),
            action: crate::models::RuleAction::Proxy,
            script: Some("totally_undefined_fn(1, 2)".into()),
            request: empty_captured("GET", "/x"),
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(result.overall_matched);
        assert!(
            result.script_errors.is_empty(),
            "un proxy ne rend jamais de template donc n'execute jamais de script, meme en production"
        );
    }

    #[tokio::test]
    async fn test_rule_valid_scripts_report_no_error() {
        let payload = RuleTestRequest {
            method: "GET".into(),
            sub_path: None,
            conditions: ConditionGroup::default(),
            script: Some(r#"#{ greeting: "hi" }"#.into()),
            request: empty_captured("GET", "/x"),
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(result.overall_matched);
        assert!(result.script_errors.is_empty());
    }

    // --- test_rule(): what a script returned ---
    //
    // A script can run without error and still return something unexpected (a misspelled key, a nested object that a
    // template path cannot reach); `script_results` shows what it produced.

    #[tokio::test]
    async fn test_rule_reports_successful_script_result_fields() {
        // The reported case: an object picked from a list of cities and returned as is; the tester shows each field.
        let mut captured = empty_captured("GET", "/quote/44306184100047");
        captured
            .path_params
            .insert("siret".into(), "44306184100047".into());
        let payload = RuleTestRequest {
            method: "GET".into(),
            sub_path: Some("/quote/{siret}".into()),
            conditions: ConditionGroup::default(),
            script: Some(
                r#"
                    let villes = [
                        #{ name: "Paris", cp: "75000", insee: "75056" },
                        #{ name: "Lyon", cp: "69000", insee: "69123" }
                    ];
                    seeded_pick(request.path.siret, villes)
                "#
                .into(),
            ),
            request: captured,
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(result.overall_matched);
        assert!(result.script_errors.is_empty());
        assert_eq!(result.script_results.len(), 1);
        let script_result = &result.script_results[0];
        assert!(
            !script_result.fields.is_empty(),
            "the fields of the picked city must be shown"
        );
        assert!(script_result.fields.contains_key("name"));
        assert!(script_result.fields.contains_key("cp"));
        assert!(script_result.fields.contains_key("insee"));
    }

    #[tokio::test]
    async fn test_rule_script_result_exposes_nested_object_as_valid_json_field() {
        // The picked object nested under a key, as soon as a script returns several things: the tester shows that field as
        // JSON, which makes it plain that a nested path such as {{script.city.name}} does not exist (only "city" does).
        let payload = RuleTestRequest {
            method: "GET".into(),
            sub_path: None,
            conditions: ConditionGroup::default(),
            script: Some(
                r#"
                    let ville = #{ name: "Lyon", cp: "69000" };
                    #{ ville: ville, id: "fixed-id" }
                "#
                .into(),
            ),
            request: empty_captured("GET", "/x"),
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert_eq!(result.script_results.len(), 1);
        let fields = &result.script_results[0].fields;
        assert_eq!(fields.get("id").unwrap(), "fixed-id");
        let ville_json: serde_json::Value =
            serde_json::from_str(fields.get("ville").unwrap()).unwrap();
        assert_eq!(ville_json["name"], "Lyon");
    }

    #[tokio::test]
    async fn test_rule_script_results_empty_when_rule_does_not_match() {
        let payload = RuleTestRequest {
            method: "POST".into(),
            sub_path: None,
            conditions: ConditionGroup::default(),
            script: Some(r#"#{ greeting: "hi" }"#.into()),
            request: empty_captured("GET", "/x"),
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(!result.overall_matched);
        assert!(result.script_results.is_empty());
    }

    #[tokio::test]
    async fn test_rule_script_result_is_reported_without_an_error() {
        let payload = RuleTestRequest {
            method: "GET".into(),
            sub_path: None,
            conditions: ConditionGroup::default(),
            script: Some(r#"#{ ok: "yes" }"#.into()),
            request: empty_captured("GET", "/x"),
            ..Default::default()
        };
        let Json(result) = test_rule(
            State(test_state().await),
            Extension(anon_user()),
            JsonBody(payload),
        )
        .await;
        assert!(result.script_errors.is_empty());
        assert_eq!(result.script_results.len(), 1);
        assert_eq!(result.script_results[0].fields.get("ok").unwrap(), "yes");
    }

    // --- check_rule_conflicts (POST /api/rule-conflicts) tests ---

    fn header_eq_cond(key: &str, val: &str) -> crate::models::Condition {
        crate::models::Condition {
            source: crate::models::ConditionSource::Header(key.into()),
            operator: crate::models::Operator::Eq(val.into()),
        }
    }

    #[tokio::test]
    async fn check_rule_conflicts_reports_identical_conditions() {
        let payload = RuleConflictsRequest {
            draft: RuleConflictDraftRequest {
                state: None,
                method: "GET".into(),
                sub_path: None,
                conditions: ConditionGroup {
                    all_of: vec![header_eq_cond("x-env", "prod")],
                    any_of: vec![],
                },
            },
            other_rules: vec![OtherRuleConflictRequest {
                state: None,
                name: "existing-rule".into(),
                method: "GET".into(),
                sub_path: None,
                conditions: ConditionGroup {
                    all_of: vec![header_eq_cond("x-env", "prod")],
                    any_of: vec![],
                },
            }],
            draft_position: 1,
        };
        let Json(result) = check_rule_conflicts(Extension(anon_user()), JsonBody(payload)).await;
        assert_eq!(result.conflicts.len(), 1);
        assert_eq!(result.conflicts[0].other_rule_name, "existing-rule");
        assert_eq!(result.conflicts[0].winner, ConflictWinner::Other);
    }

    #[tokio::test]
    async fn check_rule_conflicts_no_conflict_for_disjoint_conditions() {
        let payload = RuleConflictsRequest {
            draft: RuleConflictDraftRequest {
                state: None,
                method: "GET".into(),
                sub_path: None,
                conditions: ConditionGroup {
                    all_of: vec![header_eq_cond("x-env", "prod")],
                    any_of: vec![],
                },
            },
            other_rules: vec![OtherRuleConflictRequest {
                state: None,
                name: "staging-rule".into(),
                method: "GET".into(),
                sub_path: None,
                conditions: ConditionGroup {
                    all_of: vec![header_eq_cond("x-env", "staging")],
                    any_of: vec![],
                },
            }],
            draft_position: 1,
        };
        let Json(result) = check_rule_conflicts(Extension(anon_user()), JsonBody(payload)).await;
        assert!(result.conflicts.is_empty());
    }

    #[tokio::test]
    async fn check_rule_conflicts_reports_subset_conditions_with_draft_winner() {
        // The draft moves before the other rule (edited in place at index 0), so the draft is the one that would win.
        let payload = RuleConflictsRequest {
            draft: RuleConflictDraftRequest {
                state: None,
                method: "POST".into(),
                sub_path: None,
                conditions: ConditionGroup::default(),
            },
            other_rules: vec![OtherRuleConflictRequest {
                state: None,
                name: "more-specific-rule".into(),
                method: "POST".into(),
                sub_path: None,
                conditions: ConditionGroup {
                    all_of: vec![header_eq_cond("x-env", "prod")],
                    any_of: vec![],
                },
            }],
            draft_position: 0,
        };
        let Json(result) = check_rule_conflicts(Extension(anon_user()), JsonBody(payload)).await;
        assert_eq!(result.conflicts.len(), 1);
        assert_eq!(result.conflicts[0].winner, ConflictWinner::Draft);
    }

    // --- Traffic observation (service-level proxy), authentication off.

    #[tokio::test]
    async fn observe_service_enables_toggle_for_proxy_service() {
        let svc = Service {
            is_mocked: false,
            ..svc_named("proxy-svc", None)
        };
        let base = spawn_test_app(MockConfig {
            services: vec![svc],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        let resp = client
            .post(format!("{base}/services/proxy-svc/observe"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);

        let status = client
            .get(format!("{base}/observation/status"))
            .send()
            .await
            .unwrap()
            .json::<Vec<ObservationStatusEntry>>()
            .await
            .unwrap();
        assert_eq!(status.len(), 1);
        assert_eq!(status[0].service_name, "proxy-svc");
        assert_eq!(status[0].group_name, None);
    }

    #[tokio::test]
    async fn the_mode_of_an_observation_is_read_from_the_body_and_said_by_the_status() {
        let svc = Service {
            is_mocked: false,
            ..svc_named("proxy-svc", None)
        };
        let base = spawn_test_app(MockConfig {
            services: vec![svc],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();
        let observe = format!("{base}/services/proxy-svc/observe");
        let mode = || async {
            let status = client
                .get(format!("{base}/observation/status"))
                .send()
                .await
                .unwrap()
                .json::<serde_json::Value>()
                .await
                .unwrap();
            status[0]["mode"].as_str().unwrap_or("off").to_string()
        };
        let post = |body: &'static str, json: bool| {
            let mut request = client.post(&observe).body(body);
            if json {
                request = request.header("content-type", "application/json");
            }
            async move { request.send().await.unwrap().status() }
        };

        // What the interface sends: a JSON content type and no body.
        assert_eq!(post("", true).await, StatusCode::NO_CONTENT);
        assert_eq!(mode().await, "manual");
        assert_eq!(
            post(r#"{"mode":"automatic"}"#, true).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(mode().await, "automatic");
        assert_eq!(post("{}", true).await, StatusCode::NO_CONTENT);
        assert_eq!(mode().await, "manual");
        assert_eq!(
            post(r#"{"mode":"automatic"}"#, false).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(mode().await, "automatic");
        for refused in [
            r#"{"mode":"auto"}"#,
            r#"{"mod":"automatic"}"#,
            "automatic",
            "[]",
        ] {
            assert_eq!(
                post(refused, true).await,
                StatusCode::BAD_REQUEST,
                "{refused}"
            );
            assert_eq!(mode().await, "automatic", "{refused} changes nothing");
        }
        assert_eq!(
            post(r#"{"mode":"manual"}"#, true).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(mode().await, "manual");
        let off = client.delete(&observe).send().await.unwrap();
        assert_eq!(off.status(), StatusCode::NO_CONTENT);
        assert_eq!(mode().await, "off");
    }

    #[tokio::test]
    async fn observe_service_rejects_mocked_service() {
        let svc = svc_named("mocked-svc", None); // svc_named builds a mocked service
        let base = spawn_test_app(MockConfig {
            services: vec![svc],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        let resp = client
            .post(format!("{base}/services/mocked-svc/observe"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn unobserve_service_disables_toggle() {
        let svc = Service {
            is_mocked: false,
            ..svc_named("proxy-svc", None)
        };
        let base = spawn_test_app(MockConfig {
            services: vec![svc],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        client
            .post(format!("{base}/services/proxy-svc/observe"))
            .send()
            .await
            .unwrap();
        let resp = client
            .delete(format!("{base}/services/proxy-svc/observe"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);

        let status = client
            .get(format!("{base}/observation/status"))
            .send()
            .await
            .unwrap()
            .json::<Vec<ObservationStatusEntry>>()
            .await
            .unwrap();
        assert!(status.is_empty());
    }

    #[tokio::test]
    async fn observe_service_grouped_scopes_by_group() {
        let svc = Service {
            is_mocked: false,
            ..svc_named("shared-name", Some("team-a"))
        };
        let base = spawn_test_app(MockConfig {
            services: vec![svc],
            groups: groups_named(&["team-a"]),
        })
        .await;
        let client = reqwest::Client::new();

        let resp = client
            .post(format!("{base}/groups/team-a/services/shared-name/observe"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);

        let status = client
            .get(format!("{base}/observation/status"))
            .send()
            .await
            .unwrap()
            .json::<Vec<ObservationStatusEntry>>()
            .await
            .unwrap();
        assert_eq!(status.len(), 1);
        assert_eq!(status[0].group_name.as_deref(), Some("team-a"));
    }

    /// The packs answer as their documentation says (docs/en/administration.md), and every rule of theirs has a call
    /// that reaches it here.
    #[tokio::test]
    async fn the_calls_of_a_pack_are_answered_by_each_of_its_rules() {
        const FORM: &str = "application/x-www-form-urlencoded";
        const JSON: &str = "application/json";
        // What is called, with a body; the rule that answers, its status and a part of what the caller gets.
        let calls = [
            (
                "GET oauth2/.well-known/openid-configuration",
                "",
                "discovery",
                200,
                "/oauth2/token\"",
            ),
            (
                "GET oauth2/authorize?redirect_uri=http%3A%2F%2Fapp.test%2Fcb&state=s1",
                "",
                "authorize",
                302,
                "http://app.test/cb?code=demo-code&state=s1",
            ),
            (
                "POST oauth2/token",
                "grant_type=client_credentials&client_secret=wrong",
                "token-wrong-client",
                401,
                "invalid_client",
            ),
            (
                "POST oauth2/token",
                "grant_type=authorization_code&code=expired",
                "token-expired-code",
                400,
                "invalid_grant",
            ),
            (
                "POST oauth2/token",
                "grant_type=client_credentials",
                "token-client-credentials",
                200,
                "Bearer",
            ),
            (
                "POST oauth2/token",
                "grant_type=authorization_code&code=demo-code",
                "token",
                200,
                "refresh-",
            ),
            (
                "GET oauth2/userinfo",
                "Bearer access-1",
                "userinfo",
                200,
                "user-42",
            ),
            (
                "GET oauth2/userinfo",
                "",
                "userinfo-without-token",
                401,
                "invalid_token",
            ),
            (
                "POST oauth2/introspect",
                "token=expired",
                "introspect-expired",
                200,
                "false",
            ),
            (
                "POST oauth2/introspect",
                "token=access-1",
                "introspect",
                200,
                "true",
            ),
            ("POST oauth2/revoke", "token=access-1", "revoke", 200, ""),
            (
                "POST payments/payments",
                r#"{"amount":1250,"card":{"number":"4000000000000002"}}"#,
                "create-declined",
                402,
                "card_declined",
            ),
            (
                "POST payments/payments",
                r#"{"amount":1250}"#,
                "create",
                201,
                r#""amount":1250,"currency":"EUR""#,
            ),
            (
                "POST payments/payments",
                "{}",
                "create-without-amount",
                400,
                "missing_field",
            ),
            ("GET payments/payments", "", "list", 200, "has_more"),
            (
                "GET payments/payments/unknown",
                "",
                "read-unknown",
                404,
                "not_found",
            ),
            (
                "GET payments/payments/pay-7",
                "",
                "read",
                200,
                r#""id":"pay-7""#,
            ),
            (
                "POST payments/payments/pay-7/capture",
                "",
                "capture",
                200,
                "captured",
            ),
            (
                "POST payments/payments/pay-7/refunds",
                "",
                "refund",
                201,
                r#""payment_id":"pay-7""#,
            ),
        ];
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let api = spawn_test_app(MockConfig::empty()).await;
        let root = api.trim_end_matches("/api");
        for (file, service) in [("oauth2-provider", "oauth2"), ("payment-flow", "payments")] {
            let path = format!("{}/examples/{file}.json", env!("CARGO_MANIFEST_DIR"));
            let pack: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            let made = client.post(format!("{api}/services"));
            let made = made.json(&pack["services"][0]).send().await.unwrap();
            assert_eq!(made.status(), 201, "{}", made.text().await.unwrap());
            let mut unused: std::collections::BTreeSet<&str> = pack["services"][0]["rules"]
                .as_array()
                .unwrap()
                .iter()
                .map(|rule| rule["name"].as_str().unwrap())
                .collect();
            for (call, body, rule, status, said) in calls {
                let (method, address) = call.split_once(' ').unwrap();
                if address.split('/').next() != Some(service) {
                    continue;
                }
                let mut request =
                    client.request(method.parse().unwrap(), format!("{root}/{address}"));
                request = match body {
                    "" => request,
                    _ if body.starts_with("Bearer") => request.header("authorization", body),
                    _ => {
                        let media = if body.starts_with('{') { JSON } else { FORM };
                        request.header("content-type", media).body(body)
                    }
                };
                let answer = request.send().await.unwrap();
                assert_eq!(answer.status(), status, "{call} {body}");
                let headers = format!("{:?}", answer.headers());
                let is_json = answer
                    .headers()
                    .get("content-type")
                    .is_some_and(|t| t == JSON);
                let text = answer.text().await.unwrap();
                assert!(
                    text.contains(said) || headers.contains(said),
                    "{call} {body}: {headers} {text}"
                );
                assert!(!text.contains("{{"), "{text}");
                if is_json {
                    serde_json::from_str::<serde_json::Value>(&text)
                        .unwrap_or_else(|e| panic!("{call}: {e}: {text}"));
                }
                unused.remove(rule);
                let logs = client
                    .get(format!("{api}/logs?limit=1"))
                    .send()
                    .await
                    .unwrap();
                let logs: serde_json::Value = logs.json().await.unwrap();
                assert_eq!(logs[0]["rule_matched"], rule, "{call} {body}");
            }
            assert!(unused.is_empty(), "no call reaches {unused:?}");
        }
    }

    #[tokio::test]
    async fn every_shipped_example_imports_cleanly() {
        // The files of examples/ are what a newcomer imports first: each one must pass the same checks as an
        // import through the UI (PUT /api/config).
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
        let mut checked = 0;
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let config: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let base = spawn_test_app(MockConfig::empty()).await;
            let resp = reqwest::Client::new()
                .put(format!("{base}/config"))
                .json(&config)
                .send()
                .await
                .unwrap();
            let status = resp.status();
            assert_eq!(
                status,
                StatusCode::OK,
                "{}: {}",
                path.display(),
                resp.text().await.unwrap()
            );
            checked += 1;
        }
        assert!(checked > 0);
    }

    #[tokio::test]
    async fn put_config_refuses_a_service_in_an_undefined_group() {
        let base = spawn_test_app(MockConfig::empty()).await;
        let config = MockConfig {
            services: vec![svc_named("orphan", Some("ghost"))],
            groups: vec![],
        };
        let resp = reqwest::Client::new()
            .put(format!("{base}/config"))
            .json(&config)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert!(body["error"].as_str().unwrap().contains("ghost"));
    }

    #[tokio::test]
    async fn observation_works_for_a_service_of_a_real_group() {
        // Groups are addressed by name in the API and by code in service URLs: the observation was enabled
        // under the name and looked up under the code, so it never started for a grouped service.
        let target_app = axum::Router::new().fallback(|| async { "from-backend" });
        let target_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(target_listener, target_app).await.unwrap();
        });
        let svc = Service {
            is_mocked: false,
            real_target_url: format!("http://127.0.0.1:{target_port}"),
            ..svc_named("billing", Some("team-a"))
        };
        let group = Group {
            name: "team-a".into(),
            code: "tma01".into(),
            admins: vec![],
            members: vec![],
            tables: Default::default(),
            situations: Vec::new(),
        };
        let base = spawn_test_app(MockConfig {
            services: vec![svc],
            groups: vec![group],
        })
        .await;
        let client = reqwest::Client::new();
        let observe = client
            .post(format!("{base}/groups/team-a/services/billing/observe"))
            .send()
            .await
            .unwrap();
        assert_eq!(observe.status(), StatusCode::NO_CONTENT);

        let proxy_base = base.trim_end_matches("/api");
        for _ in 0..crate::server::suggestion::min_samples() {
            let resp = client
                .get(format!("{proxy_base}/tma01/billing/invoices"))
                .send()
                .await
                .unwrap();
            assert_eq!(resp.text().await.unwrap(), "from-backend");
        }

        let suggestions: Vec<serde_json::Value> = client
            .get(format!("{base}/groups/team-a/services/billing/suggestions"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(suggestions.len(), 1, "{suggestions:?}");
        assert_eq!(suggestions[0]["outcome"], "Unconditional");
    }

    #[tokio::test]
    async fn suggestions_end_to_end_through_real_proxy_traffic() {
        // A real target answering 200 for id=1 and 404 for id=2 on the same method and path: legitimate variance, explained
        // here by the `id` query parameter.
        async fn target(
            axum::extract::Query(params): axum::extract::Query<HashMap<String, String>>,
        ) -> axum::response::Response {
            match params.get("id").map(String::as_str) {
                Some("1") => (StatusCode::OK, "found").into_response(),
                _ => (StatusCode::NOT_FOUND, "missing").into_response(),
            }
        }
        let target_app = axum::Router::new().route("/{*rest}", axum::routing::any(target));
        let target_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(target_listener, target_app).await.unwrap();
        });

        let svc = Service {
            is_mocked: false,
            real_target_url: format!("http://127.0.0.1:{target_port}"),
            ..svc_named("proxy-svc", None)
        };
        let base = spawn_test_app(MockConfig {
            services: vec![svc],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        client
            .post(format!("{base}/services/proxy-svc/observe"))
            .send()
            .await
            .unwrap();

        let proxy_base = base.trim_end_matches("/api");
        for _ in 0..2 {
            client
                .get(format!("{proxy_base}/proxy-svc/orders?id=1"))
                .send()
                .await
                .unwrap();
            client
                .get(format!("{proxy_base}/proxy-svc/orders?id=2"))
                .send()
                .await
                .unwrap();
        }

        let suggestions: Vec<serde_json::Value> = client
            .get(format!("{base}/services/proxy-svc/suggestions"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();

        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0]["outcome"], "Conditional");
        let rules = suggestions[0]["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 2);
        let statuses: Vec<u64> = rules
            .iter()
            .map(|r| r["response"]["status"].as_u64().unwrap())
            .collect();
        assert!(statuses.contains(&200));
        assert!(statuses.contains(&404));

        // The same four calls, read back one by one, the most recent first.
        let calls: Vec<serde_json::Value> = client
            .get(format!("{base}/services/proxy-svc/observed-calls"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let seen: Vec<(&str, &str, u64)> = calls
            .iter()
            .map(|c| {
                (
                    c["path"].as_str().unwrap(),
                    c["query"].as_str().unwrap(),
                    c["status"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("/proxy-svc/orders", "id=2", 404),
                ("/proxy-svc/orders", "id=1", 200),
                ("/proxy-svc/orders", "id=2", 404),
                ("/proxy-svc/orders", "id=1", 200),
            ]
        );
        let detail: serde_json::Value = client
            .get(format!(
                "{base}/services/proxy-svc/observed-calls/{}",
                calls[1]["id"]
            ))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(detail["response"]["status"], 200);
        assert_eq!(detail["response"]["body"]["text"], "found");
        assert_eq!(detail["failure"], serde_json::Value::Null);
    }

    // The request that broke can be read again, and the 502 Mimicway wrote is never taken for an answer of the backend.
    #[tokio::test]
    async fn a_failed_relay_is_listed_with_its_request_and_never_suggested() {
        let svc = Service {
            is_mocked: false,
            real_target_url: "http://127.0.0.1:1".into(),
            ..svc_named("proxy-svc", None)
        };
        let base = spawn_test_app(MockConfig {
            services: vec![svc],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();
        client
            .post(format!("{base}/services/proxy-svc/observe"))
            .send()
            .await
            .unwrap();
        let proxy_base = base.trim_end_matches("/api");
        for i in 0..4 {
            let relayed = client
                .post(format!("{proxy_base}/proxy-svc/ws?a=1"))
                .header("authorization", "Bearer top-secret")
                .header("content-type", "text/xml")
                .body(format!("<call n=\"{i}\"/>"))
                .send()
                .await
                .unwrap();
            assert_eq!(relayed.status(), StatusCode::BAD_GATEWAY);
        }

        let get = |path: String| {
            let client = client.clone();
            async move {
                let resp = client.get(path).send().await.unwrap();
                let status = resp.status();
                (
                    status,
                    resp.json::<serde_json::Value>().await.unwrap_or_default(),
                )
            }
        };
        let (_, suggestions) = get(format!("{base}/services/proxy-svc/suggestions")).await;
        assert_eq!(suggestions, serde_json::json!([]));
        let (_, linked) = get(format!("{base}/services/proxy-svc/linked-backends")).await;
        assert_eq!(linked, serde_json::json!([]));

        let (status, calls) = get(format!("{base}/services/proxy-svc/observed-calls")).await;
        assert_eq!(status, StatusCode::OK);
        let calls = calls.as_array().unwrap();
        assert_eq!(calls.len(), 4);
        for call in calls {
            assert_eq!(call["status"], serde_json::Value::Null);
            assert_eq!(call["failure"], "unreachable");
            assert_eq!(call["method"], "POST");
            assert_eq!(call["path"], "/proxy-svc/ws");
            assert_eq!(call["query"], "a=1");
        }
        let (status, detail) = get(format!(
            "{base}/services/proxy-svc/observed-calls/{}",
            calls[0]["id"]
        ))
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(detail["request"]["body"]["text"], "<call n=\"3\"/>");
        assert_eq!(detail["request"]["headers"]["authorization"], "[redacted]");
        assert_eq!(detail["request"]["headers"]["content-type"], "text/xml");
        assert_eq!(detail["response"], serde_json::Value::Null);
        assert_eq!(detail["failure"]["cause"], "unreachable");
        assert_eq!(detail["failure"]["status"], 502);
        assert_eq!(detail["failure"]["target"], "http://127.0.0.1:1/ws");

        let (status, _) = get(format!("{base}/services/proxy-svc/observed-calls/999999")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = get(format!("{base}/services/unknown/observed-calls")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // Forgotten when observation stops, as the exchanges are.
        client
            .delete(format!("{base}/services/proxy-svc/observe"))
            .send()
            .await
            .unwrap();
        let (_, calls) = get(format!("{base}/services/proxy-svc/observed-calls")).await;
        assert_eq!(calls, serde_json::json!([]));
    }

    // A call whose head passed the bound is listed, shown cut, and never read whole by a suggestion.
    #[tokio::test]
    async fn a_call_cut_outside_its_body_is_listed_but_never_suggested() {
        let target_app = axum::Router::new().fallback(|| async { "ok" });
        let target_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target_listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(target_listener, target_app).await.unwrap() });
        let svc = Service {
            is_mocked: false,
            real_target_url: format!("http://127.0.0.1:{target_port}"),
            ..svc_named("big", None)
        };
        let base = spawn_test_app(MockConfig {
            services: vec![svc],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();
        client
            .post(format!("{base}/services/big/observe"))
            .send()
            .await
            .unwrap();
        let proxy_base = base.trim_end_matches("/api");
        let big = "v".repeat(crate::server::observation::MAX_HEAD_SIZE + 1);
        for _ in 0..3 {
            let relayed = client
                .get(format!("{proxy_base}/big/status"))
                .header("x-big", &big)
                .send()
                .await
                .unwrap();
            assert_eq!(relayed.status(), StatusCode::OK);
        }
        let get = |path: String| {
            let client = client.clone();
            async move {
                client
                    .get(path)
                    .send()
                    .await
                    .unwrap()
                    .json::<serde_json::Value>()
                    .await
                    .unwrap()
            }
        };
        let calls = get(format!("{base}/services/big/observed-calls")).await;
        assert_eq!(calls.as_array().unwrap().len(), 3);
        let detail = get(format!(
            "{base}/services/big/observed-calls/{}",
            calls[0]["id"]
        ))
        .await;
        assert_eq!(detail["request"]["head_truncated"], true);
        assert!(
            detail["request"]["headers"]["x-big"]
                .as_str()
                .unwrap()
                .len()
                < big.len()
        );
        assert_eq!(
            get(format!("{base}/services/big/suggestions")).await,
            serde_json::json!([])
        );
        // The same calls with a head within the bound give their suggestion.
        for _ in 0..3 {
            client
                .get(format!("{proxy_base}/big/status"))
                .send()
                .await
                .unwrap();
        }
        let suggestions = get(format!("{base}/services/big/suggestions")).await;
        assert_eq!(suggestions.as_array().unwrap().len(), 1, "{suggestions}");
    }

    // A relay still running when observation stops, or stops and starts again, keeps nothing when it ends: neither the
    // answer that comes late nor a response cut short.
    #[tokio::test]
    async fn a_relay_that_ends_after_observation_stopped_keeps_nothing() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for answers in [true, false] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let (arrived_tx, arrived_rx) = tokio::sync::oneshot::channel();
            let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
            tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut seen = Vec::new();
                let mut chunk = [0u8; 1024];
                while !seen.ends_with(b"<call/>") {
                    let n = socket.read(&mut chunk).await.unwrap();
                    seen.extend_from_slice(&chunk[..n]);
                }
                arrived_tx.send(()).unwrap();
                let _ = release_rx.await;
                let reply: &[u8] = if answers {
                    b"HTTP/1.1 200 OK\r\ncontent-length: 4\r\n\r\nlate"
                } else {
                    b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\ncut"
                };
                socket.write_all(reply).await.unwrap();
            });
            let svc = Service {
                is_mocked: false,
                real_target_url: format!("http://127.0.0.1:{port}"),
                ..svc_named("slow", None)
            };
            let base = spawn_test_app(MockConfig {
                services: vec![svc],
                groups: vec![],
            })
            .await;
            let client = reqwest::Client::new();
            let observe = format!("{base}/services/slow/observe");
            client.post(&observe).send().await.unwrap();
            let relay = tokio::spawn({
                let client = client.clone();
                let url = format!("{}/slow/ws", base.trim_end_matches("/api"));
                async move { client.post(url).body("<call/>").send().await }
            });
            arrived_rx.await.unwrap();
            client.delete(&observe).send().await.unwrap();
            client.post(&observe).send().await.unwrap();
            release_tx.send(()).unwrap();
            let _ = relay.await.unwrap();

            let calls: serde_json::Value = client
                .get(format!("{base}/services/slow/observed-calls"))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(calls, serde_json::json!([]), "answers {answers}");
        }
    }

    #[tokio::test]
    async fn observe_service_unknown_name_returns_not_found() {
        let base = spawn_test_app(MockConfig {
            services: vec![],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        let resp = client
            .post(format!("{base}/services/does-not-exist/observe"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn deleting_a_service_clears_its_observation_toggle() {
        let svc = Service {
            is_mocked: false,
            ..svc_named("proxy-svc", None)
        };
        let base = spawn_test_app(MockConfig {
            services: vec![svc.clone()],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        client
            .post(format!("{base}/services/proxy-svc/observe"))
            .send()
            .await
            .unwrap();
        client
            .delete(format!("{base}/services/proxy-svc"))
            .send()
            .await
            .unwrap();

        // A service created again under the same name does not inherit the deleted one's observation.
        client
            .post(format!("{base}/services"))
            .json(&svc)
            .send()
            .await
            .unwrap();
        let status = client
            .get(format!("{base}/observation/status"))
            .send()
            .await
            .unwrap()
            .json::<Vec<ObservationStatusEntry>>()
            .await
            .unwrap();
        assert!(status.is_empty());
    }

    #[tokio::test]
    async fn resetting_config_clears_all_observation_toggles() {
        let svc = Service {
            is_mocked: false,
            ..svc_named("proxy-svc", None)
        };
        let base = spawn_test_app(MockConfig {
            services: vec![svc.clone()],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        client
            .post(format!("{base}/services/proxy-svc/observe"))
            .send()
            .await
            .unwrap();
        client
            .delete(format!("{base}/config/reset"))
            .send()
            .await
            .unwrap();

        client
            .post(format!("{base}/services"))
            .json(&svc)
            .send()
            .await
            .unwrap();
        let status = client
            .get(format!("{base}/observation/status"))
            .send()
            .await
            .unwrap()
            .json::<Vec<ObservationStatusEntry>>()
            .await
            .unwrap();
        assert!(status.is_empty());
    }

    // --- Raw TCP mock CRUD ("tcp-mock" feature), authentication off; who may read and change TCP mocks is covered by
    // the authorization tests.

    #[cfg(feature = "tcp-mock")]
    #[tokio::test]
    async fn tcp_services_crud_roundtrip() {
        use crate::tcp::config::{TcpMatcher, TcpRule, TcpService};

        let base = spawn_test_app(MockConfig {
            services: vec![],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        let created = client
            .post(format!("{base}/tcp/services"))
            .json(&TcpService {
                name: "heartbeat".into(),
                listen_port: 0,
                rules: vec![TcpRule {
                    name: "ping".into(),
                    matcher: TcpMatcher::Any,
                    response_hex: "706f6e67".into(),
                }],
            })
            .send()
            .await
            .unwrap();
        assert_eq!(created.status(), StatusCode::CREATED);

        let list: Vec<TcpService> = client
            .get(format!("{base}/tcp/services"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "heartbeat");

        let updated = client
            .put(format!("{base}/tcp/services/heartbeat"))
            .json(&TcpService {
                name: "heartbeat".into(),
                listen_port: 0,
                rules: vec![TcpRule {
                    name: "ping2".into(),
                    matcher: TcpMatcher::Any,
                    response_hex: "706f6e6732".into(),
                }],
            })
            .send()
            .await
            .unwrap();
        assert_eq!(updated.status(), StatusCode::OK);
        let updated_service: TcpService = updated.json().await.unwrap();
        assert_eq!(updated_service.rules[0].name, "ping2");

        let deleted = client
            .delete(format!("{base}/tcp/services/heartbeat"))
            .send()
            .await
            .unwrap();
        assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

        let list_after: Vec<TcpService> = client
            .get(format!("{base}/tcp/services"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(list_after.is_empty());
    }

    #[cfg(feature = "tcp-mock")]
    #[tokio::test]
    async fn tcp_service_create_rejects_duplicate_port() {
        use crate::tcp::config::{TcpMatcher, TcpRule, TcpService};

        let base = spawn_test_app(MockConfig {
            services: vec![],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        let service = |name: &str| TcpService {
            name: name.into(),
            listen_port: 19999,
            rules: vec![TcpRule {
                name: "r".into(),
                matcher: TcpMatcher::Any,
                response_hex: String::new(),
            }],
        };

        let first = client
            .post(format!("{base}/tcp/services"))
            .json(&service("svc-a"))
            .send()
            .await
            .unwrap();
        assert_eq!(first.status(), StatusCode::CREATED);

        let second = client
            .post(format!("{base}/tcp/services"))
            .json(&service("svc-b"))
            .send()
            .await
            .unwrap();
        assert_eq!(second.status(), StatusCode::BAD_REQUEST);
    }

    #[cfg(feature = "tcp-mock")]
    #[tokio::test]
    async fn tcp_service_update_missing_returns_404() {
        use crate::tcp::config::TcpService;

        let base = spawn_test_app(MockConfig {
            services: vec![],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        let resp = client
            .put(format!("{base}/tcp/services/does-not-exist"))
            .json(&TcpService {
                name: "does-not-exist".into(),
                listen_port: 0,
                rules: vec![],
            })
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[cfg(feature = "tcp-mock")]
    #[tokio::test]
    async fn tcp_service_delete_missing_returns_404() {
        let base = spawn_test_app(MockConfig {
            services: vec![],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        let resp = client
            .delete(format!("{base}/tcp/services/does-not-exist"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[cfg(feature = "tcp-mock")]
    #[tokio::test]
    async fn tcp_service_created_via_api_is_immediately_reachable_over_raw_tcp() {
        // TcpRuntime::replace() really restarts the listeners: create a service through the API, then connect to its port
        // and read the mocked answer, without restarting anything in between.
        use crate::tcp::config::{TcpMatcher, TcpRule, TcpService};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let base = spawn_test_app(MockConfig {
            services: vec![],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        // The service needs a port that can be connected to and that no other test receives meanwhile.
        let port = crate::test_ports::reserve_port();

        let created = client
            .post(format!("{base}/tcp/services"))
            .json(&TcpService {
                name: "live-check".into(),
                listen_port: port,
                rules: vec![TcpRule {
                    name: "always".into(),
                    matcher: TcpMatcher::Any,
                    response_hex: crate::tcp::hex::encode(b"live"),
                }],
            })
            .send()
            .await
            .unwrap();
        assert_eq!(created.status(), StatusCode::CREATED);

        let mut tcp_client = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        tcp_client.write_all(b"ping").await.unwrap();
        let mut resp = [0u8; 4];
        tcp_client.read_exact(&mut resp).await.unwrap();
        assert_eq!(&resp, b"live");
    }
}
