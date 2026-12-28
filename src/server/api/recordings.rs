//! The recording of a service in proxy mode, then the rules it becomes (`server::recording`, decision 5). Whoever may
//! see the service may record it: the right that observing it and saving its rules ask for.
use super::{
    AppError, AppState, AuthUser, JsonBody, can_access_service, readable_service_config,
    service_matches, validate_service,
};
use crate::i18n::tr;
use crate::models::{ConditionGroup, MockConfig, Service, TablesInReach};
use crate::server::observation::ObservationMode;
use crate::server::recording::personal::Kind;
use crate::server::recording::{LeftOut, Snapshot, rules};
use crate::server::suggestion::links::{Covers, ServiceRef};
use crate::store::MockStore;
use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Rules `GET …/recording` lists; past them, their number only.
const MAX_LISTED_RULES: usize = 200;

/// The service an address names, in both its forms (`/services/{name}/…`, `/groups/{group}/services/{name}/…`): one
/// handler serves them, where a handler per form weighed twice as much in the binary.
#[derive(serde::Deserialize)]
pub(super) struct Target {
    #[serde(default)]
    group: Option<String>,
    name: String,
}

/// A rule the recording would add.
#[derive(Debug, serde::Serialize)]
pub(super) struct RecordedRuleView {
    method: String,
    sub_path: String,
    conditions: ConditionGroup,
    status: u16,
    /// Bytes of its answer's body.
    size: usize,
    /// Calls recorded that it answers.
    calls: usize,
    redirected_to: Vec<ServiceRef>,
}

/// Fields `GET …/recording` lists as replaced; `replaced_count` counts them all.
const MAX_LISTED_FIELDS: usize = 200;

/// The fields of one name whose values are replaced, or kept because the user said so. Never a value.
#[derive(Debug, PartialEq, serde::Serialize)]
pub(super) struct ReplacedView {
    /// Empty for a text without a field, `/` for the segments of the paths.
    field: String,
    /// None when the field is kept as it is.
    kind: Option<Kind>,
    values: usize,
    /// The user chose it.
    chosen: bool,
}

/// What a recording holds so far, and what saving it would write.
#[derive(Debug, Default, serde::Serialize)]
pub(super) struct RecordingView {
    recording: bool,
    /// Calls recorded, and the distinct requests they sent.
    calls: u64,
    requests: usize,
    /// Requests sent again that got another answer than before: the last answer is the one kept.
    changed: usize,
    /// Requests that no rule tells from another one that got another answer.
    ambiguous: usize,
    /// Requests that say something their rule does not ask for (`rules::Planned::partly_asked`).
    partly_asked: usize,
    /// Calls relayed and not recorded, by reason.
    left_out: BTreeMap<LeftOut, usize>,
    rule_count: usize,
    rules: Vec<RecordedRuleView>,
    /// The fields replaced or kept, those the user chose first, and how many they are, listed or not.
    replaced: Vec<ReplacedView>,
    replaced_count: usize,
    /// Rules the service has, and the rules of the recording that would never answer after them.
    existing_rules: usize,
    covered_rules: usize,
    /// Why saving would be refused as things are, the rules of the service kept, then replaced.
    refusal: Option<String>,
    refusal_replacing: Option<String>,
}

/// The body of `POST …/recording/save`.
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SaveRequest {
    /// The rules of the recording take the place of those of the service, instead of coming after them.
    #[serde(default)]
    replace: bool,
    /// The service then answers with its rules.
    #[serde(default)]
    mock: bool,
}

/// The rules of a recording, computed on a thread for blocking work: it may hold a thousand requests.
async fn planned(snapshot: &Snapshot, config: Arc<MockConfig>) -> Result<rules::Planned, AppError> {
    let (entries, seeds) = (snapshot.entries.clone(), snapshot.seeds.clone());
    let (calls_of, choices) = (snapshot.calls_of.clone(), snapshot.choices.clone());
    let plan = move || {
        let covers = Covers::from_config(&config);
        rules::plan(&entries, &calls_of, &covers, &seeds, &choices)
    };
    tokio::task::spawn_blocking(plan)
        .await
        .map_err(|_| AppError::Unavailable)
}

/// The rules of a recording to add to a service, and how many of them its own rules leave without a request.
fn to_add(
    service: Option<&Service>,
    config: &MockConfig,
    planned: &rules::Planned,
    replace: bool,
) -> (Vec<rules::RecordedRule>, usize) {
    let kept: Vec<rules::RecordedRule> = match service.filter(|_| !replace) {
        Some(service) => rules::uncovered(service, &TablesInReach::of(service, config), planned)
            .into_iter()
            .cloned()
            .collect(),
        None => planned.rules.clone(),
    };
    let covered = planned.rules.len() - kept.len();
    (kept, covered)
}

/// `service` with the rules added.
fn with_rules(
    service: &Service,
    added: &[rules::RecordedRule],
    asked: SaveRequest,
) -> Result<(Service, rules::Saved), AppError> {
    // The rules added are validated as the service form would; one of the user's own that today's validation refuses (a
    // file written by hand) is theirs to fix, and stops nothing.
    let mut checked = service.clone();
    rules::add_to(&mut checked, added, true);
    validate_service(&checked).map_err(|e| AppError::Validation(e.message))?;
    let mut service = service.clone();
    let mut saved = rules::add_to(&mut service, added, asked.replace);
    service.is_mocked |= asked.mock;
    saved.mocked = service.is_mocked;
    Ok((service, saved))
}

/// Why saving would be refused: what `save` does, on a copy of the configuration.
fn refusal(
    store: &MockStore,
    config: &MockConfig,
    index: usize,
    added: &[rules::RecordedRule],
    replace: bool,
) -> Option<String> {
    let mock = true;
    match with_rules(
        &config.services[index],
        added,
        SaveRequest { replace, mock },
    ) {
        Ok((service, _)) => {
            let mut after = config.clone();
            after.services[index] = service;
            store.refusal(config, &after)
        }
        Err(AppError::Validation(message)) => Some(message),
        Err(_) => None,
    }
}

pub(super) async fn read(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(Target { group, name }): Path<Target>,
) -> Result<Json<RecordingView>, AppError> {
    let config = readable_service_config(&state, &user, group.as_deref(), &name).await?;
    state
        .observation
        .recording
        .settled(group.as_deref(), &name)
        .await;
    let Some(snapshot) = state
        .observation
        .recording
        .snapshot(group.as_deref(), &name)
    else {
        return Ok(Json(RecordingView::default()));
    };
    let mut view = RecordingView {
        recording: true,
        calls: snapshot.calls,
        requests: snapshot.entries.len(),
        changed: snapshot.changed,
        left_out: snapshot.left_out.clone(),
        ..RecordingView::default()
    };
    let planned = planned(&snapshot, config.clone()).await?;
    let replaced = planned.replaced.0.iter();
    let replaced = replaced.map(|((field, kind), values)| ReplacedView {
        field: field.clone(),
        kind: Some(*kind),
        values: *values,
        chosen: snapshot.choices.is_chosen(field),
    });
    let listed = planned.replaced.0.keys().map(|(field, _)| field.as_str());
    let beside = snapshot.choices.beside(listed);
    let beside = beside.map(|(field, kind)| ReplacedView {
        field: field.to_string(),
        kind,
        values: 0,
        chosen: true,
    });
    // What the user chose comes first: past the bound, it could be undone nowhere.
    let (chosen, others): (Vec<_>, Vec<_>) = beside.chain(replaced).partition(|f| f.chosen);
    view.replaced_count = chosen.len() + others.len();
    view.replaced = chosen.into_iter().chain(others).collect();
    view.replaced.truncate(MAX_LISTED_FIELDS);
    let index = config
        .services
        .iter()
        .position(|s| service_matches(s, group.as_deref(), &name))
        .ok_or(AppError::NotFound)?;
    let store = state.store.clone();
    let compared = tokio::task::spawn_blocking(move || {
        let service = &config.services[index];
        view.existing_rules = service.rules.len();
        let (added, covered) = to_add(Some(service), &config, &planned, false);
        view.covered_rules = covered;
        view.refusal = refusal(&store, &config, index, &added, false);
        view.refusal_replacing = refusal(&store, &config, index, &planned.rules, true);
        view.ambiguous = planned.changed;
        view.partly_asked = planned.partly_asked;
        view.rule_count = planned.rules.len();
        view.rules = planned
            .rules
            .into_iter()
            .take(MAX_LISTED_RULES)
            .map(|recorded| RecordedRuleView {
                method: recorded.rule.method,
                sub_path: recorded.rule.sub_path.unwrap_or_default(),
                conditions: recorded.rule.conditions,
                status: recorded.rule.response.status,
                size: recorded.size,
                calls: recorded.calls,
                redirected_to: recorded.redirected_to,
            })
            .collect();
        view
    });
    Ok(Json(compared.await.map_err(|_| AppError::Unavailable)?))
}

pub(super) async fn start(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(Target { group, name }): Path<Target>,
) -> Result<StatusCode, AppError> {
    let config = readable_service_config(&state, &user, group.as_deref(), &name).await?;
    let service = config
        .services
        .iter()
        .find(|s| service_matches(s, group.as_deref(), &name))
        .ok_or(AppError::NotFound)?;
    if service.is_mocked {
        return Err(AppError::Validation(tr(
            "Only a service that relays to its backend can be recorded: switch it to proxy mode first.",
            &[],
        )));
    }
    let observed = state.observation.toggle.observed(group.as_deref(), &name);
    if observed.is_some_and(|o| o.mode == ObservationMode::Automatic) {
        return Err(AppError::Validation(tr(
            "Automatic observation already saves the rules of this service: switch it to manual mode before you record.",
            &[],
        )));
    }
    let recording = &state.observation.recording;
    if !recording.start(group.as_deref(), &name) {
        return Err(AppError::Conflict(tr(
            "The recording of this service is being saved: try again in a moment.",
            &[],
        )));
    }
    // A change that removed the service meanwhile went through `ObservationState::follow` before this recording was on.
    let config = state.store.snapshot().await;
    if !config
        .services
        .iter()
        .any(|s| service_matches(s, group.as_deref(), &name))
    {
        recording.stop(group.as_deref(), &name);
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn discard(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(Target { group, name }): Path<Target>,
) -> Result<StatusCode, AppError> {
    readable_service_config(&state, &user, group.as_deref(), &name).await?;
    state.observation.recording.stop(group.as_deref(), &name);
    Ok(StatusCode::NO_CONTENT)
}

/// The body of `PUT …/recording/fields`: what the values of the fields of one name become.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FieldChoice {
    field: String,
    #[serde(rename = "as")]
    becomes: Becomes,
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Becomes {
    /// Mimicway recognises them, or not.
    Detected,
    Kept,
    #[serde(untagged)]
    Replaced(Kind),
}

pub(super) async fn choose(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(Target { group, name }): Path<Target>,
    JsonBody(FieldChoice { field, becomes }): JsonBody<FieldChoice>,
) -> Result<StatusCode, AppError> {
    readable_service_config(&state, &user, group.as_deref(), &name).await?;
    let choice = match becomes {
        Becomes::Detected => None,
        Becomes::Kept => Some(None),
        Becomes::Replaced(kind) => Some(Some(kind)),
    };
    let recording = &state.observation.recording;
    let taken = recording.choose(group.as_deref(), &name, |choices| {
        choices.set(&field, choice)
    });
    match taken.ok_or_else(not_recorded)? {
        true => Ok(StatusCode::NO_CONTENT),
        false => Err(AppError::Validation(tr(
            "This name is too long or has no letter nor digit, or this recording already has a choice for too many fields.",
            &[],
        ))),
    }
}

fn not_recorded() -> AppError {
    AppError::Conflict(tr("This service is not being recorded.", &[]))
}

/// Writes the rules of a recording in its service in one change, then forgets it; a change refused (a cap of the
/// configuration) leaves the recording as it is.
pub(super) async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(Target { group, name }): Path<Target>,
    JsonBody(asked): JsonBody<SaveRequest>,
) -> Result<Json<rules::Saved>, AppError> {
    let config = readable_service_config(&state, &user, group.as_deref(), &name).await?;
    state
        .observation
        .recording
        .settled(group.as_deref(), &name)
        .await;
    let saving = state
        .observation
        .recording
        .save(group.as_deref(), &name)
        .ok_or_else(not_recorded)?;
    let planned = planned(&saving.snapshot, config.clone()).await?;
    // Its rules in place of those of the service would leave none.
    if planned.rules.is_empty() {
        return Err(AppError::Conflict(tr(
            "Nothing is recorded yet: there is no rule to save.",
            &[],
        )));
    }
    let (service_group, service_name) = (group.clone(), name.clone());
    let (added, covered) = tokio::task::spawn_blocking(move || {
        let service = config
            .services
            .iter()
            .find(|s| service_matches(s, service_group.as_deref(), &service_name));
        to_add(service, &config, &planned, asked.replace)
    })
    .await
    .map_err(|_| AppError::Unavailable)?;
    let mut saved = rules::Saved::default();
    let write = |cfg: &mut MockConfig| {
        if !saving.goes_on() {
            return Err(not_recorded());
        }
        let index = cfg
            .services
            .iter()
            .position(|s| service_matches(s, group.as_deref(), &name))
            .ok_or(AppError::NotFound)?;
        if state.auth_config.enabled
            && !can_access_service(
                &user.username,
                user.is_super_admin,
                &cfg.services[index],
                &cfg.groups,
            )
        {
            return Err(AppError::Forbidden);
        }
        let written = with_rules(&cfg.services[index], &added, asked)?;
        (cfg.services[index], saved) = written;
        Ok(())
    };
    match asked.replace {
        true => state.store.try_replacing(write).await,
        false => state.store.try_update(write).await,
    }
    .map_err(AppError::Store)??;
    saved.rules_covered = covered;
    saved.calls_missed = saving.done();
    Ok(Json(saved))
}
