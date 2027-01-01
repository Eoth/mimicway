//! Whether the rules of a service still answer as its real service does (`server::drift`, decision 3): the last
//! requests they answered, read in the log, are sent again to the target, and the two answers are compared. On demand
//! only, for whoever may see the service, as observing it is.
//!
//! What is sent again is what the log kept of a request, which holds no credential: a backend that wants one gets the
//! `Authorization` given for this comparison, which is neither kept nor written anywhere. Only the methods that change
//! nothing (GET, HEAD) are sent, and the others the caller names. A target goes through the client of the relay, so
//! through `PROXY_ALLOWED_TARGETS`, and no redirection is followed.
//!
//! What is computed (rules matched, answers rendered with their scripts, bodies compared) runs on a thread for blocking
//! work, for one comparison of this process at a time: the mocks go on answering meanwhile.
use super::recordings::Target;
use super::{AppError, AppState, AuthUser, JsonBody, readable_service_config, service_matches};
use crate::engine::script::ScriptContext;
use crate::engine::{MatchEngine, ProxyError, RequestData, TemplateContext, render_response};
use crate::i18n::tr;
use crate::models::{
    Condition, ConditionGroup, ConditionSource, Group, MockConfig, Operator, Rule, RuleAction,
    START, Service, TablesInReach,
};
use crate::server::drift::{Body, Difference, Format, Found, media_type, of_bodies};
use crate::server::redaction::REDACTED;
use crate::server::request_log::{CapturedRequest, LogEntry};
use crate::server::scenarios::{Answering, Asked as AskedNames, SCENARIO, SITUATION, TIME};
use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode, header};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

/// Requests sent in one comparison, and those of one rule: the latest of each.
const MAX_SENT: usize = 20;
const MAX_SENT_OF_RULE: usize = 3;
/// How long the target may take for one answer, and for all: what remains is then not compared.
const TIME_OF_ONE: Duration = Duration::from_secs(10);
const TIME_OF_ALL: Duration = Duration::from_secs(30);
/// How long the rules of the requests are looked for: other comparisons wait meanwhile.
const TIME_OF_CHOICE: Duration = Duration::from_secs(5);
/// Bytes of a real answer that are read.
const MAX_ANSWER: usize = 1024 * 1024;

#[derive(serde::Deserialize)]
pub(super) struct Asked {
    /// The methods sent besides GET and HEAD.
    #[serde(default)]
    methods: Vec<String>,
    /// The value of the `Authorization` header, for this comparison only.
    #[serde(default)]
    authorization: Option<String>,
}

/// Why a request of the log was not sent again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum NotSent {
    /// Its method may change something, and the caller did not name it.
    Method,
    /// The log kept the start of its body only, or its body is not text.
    Body,
    /// No rule that mocks takes it any more.
    NoRule,
    /// The bounds of a comparison: its number of requests, its time.
    Bound,
}

/// What the real service said of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Verdict {
    Same,
    Different,
    /// It asked for credentials (401, 403) where the mock answers: nothing can be said of the rest.
    Credentials,
    Unreachable,
    Timeout,
    /// Outside `PROXY_ALLOWED_TARGETS`.
    RefusedTarget,
}

/// Why the bodies were not compared, or not in whole, the rest being so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Unread {
    /// The mock answers with a file, or a stream of events.
    NotADocument,
    TooLarge,
    /// The real service compressed its answer, though asked not to.
    Encoded,
    /// Neither JSON nor XML.
    Format,
    /// One has more fields than are told apart.
    TooVaried,
    /// They were, but for the names of some fields, which are values (`Found::has_entries`).
    Entries,
}

#[derive(Debug, serde::Serialize)]
struct Compared {
    rule: String,
    method: String,
    path: String,
    verdict: Verdict,
    mock_status: u16,
    real_status: Option<u16>,
    differences: Vec<Difference>,
    /// All of them, listed or not.
    difference_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    unread: Option<Unread>,
}

#[derive(Debug, serde::Serialize)]
struct Left {
    reason: NotSent,
    method: String,
    count: usize,
}

#[derive(Debug, serde::Serialize)]
pub(super) struct Comparison {
    compared: Vec<Compared>,
    not_sent: Vec<Left>,
}

pub(super) async fn compare(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(Target { group, name }): Path<Target>,
    JsonBody(asked): JsonBody<Asked>,
) -> Result<Json<Comparison>, AppError> {
    let config = readable_service_config(&state, &user, group.as_deref(), &name).await?;
    let at = config
        .services
        .iter()
        .position(|s| service_matches(s, group.as_deref(), &name))
        .ok_or(AppError::NotFound)?;
    let compared = Arc::new(Compare {
        state,
        config,
        at,
        methods: asked.methods,
    });
    let service = compared.service();
    if service.real_target_url.trim().is_empty() {
        return Err(AppError::Validation(tr(
            "This service has no target: write the address of the real service in it, then compare.",
            &[],
        )));
    }
    let root = crate::engine::target_url(&service.real_target_url, "/", None);
    if let Some(refusal) = crate::engine::target_refusal(&service.real_target_url, &root) {
        return Err(AppError::Validation(refusal.message()));
    }
    let mut target = service.real_target_url.clone();
    let authorization = match asked.authorization.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(value) => {
            let mut value = HeaderValue::from_bytes(value.as_bytes()).map_err(|_| {
                AppError::Validation(tr(
                    "The authorization holds a character that no header can carry.",
                    &[],
                ))
            })?;
            value.set_sensitive(true);
            target = without_credentials(target);
            Some(value)
        }
    };

    let (chosen, mut left) = apart(&compared, Compare::chosen).await?;
    let end = Instant::now() + TIME_OF_ALL;
    let mut answer = Comparison {
        compared: Vec::new(),
        not_sent: Vec::new(),
    };
    for asked in chosen {
        let Some(time) = end.checked_duration_since(Instant::now()) else {
            left.add(NotSent::Bound, &asked.entry.method);
            continue;
        };
        let request = request_again(&asked, authorization.as_ref());
        let path = path_at_target(service, compared.group(), &asked.entry.path);
        let real = ask(&compared, &target, path, request, TIME_OF_ONE.min(time)).await;
        let judged = apart(&compared, move |compare| {
            judge(compare.answer_of_mock(&asked), real, &asked.entry)
        });
        answer.compared.push(judged.await?);
    }
    let left = left.0.into_iter().map(|((reason, method), count)| Left {
        reason,
        method,
        count,
    });
    answer.not_sent = left.collect();
    Ok(Json(answer))
}

/// Computes on a thread of its own, one comparison at a time: what a target and the rules of a user can make this cost
/// is then never paid twice at once, nor by the calls to the mocks.
async fn apart<T: Send + 'static>(
    compare: &Arc<Compare>,
    work: impl FnOnce(&Compare) -> T + Send + 'static,
) -> Result<T, AppError> {
    static ONE_AT_A_TIME: Semaphore = Semaphore::const_new(1);
    let turn = ONE_AT_A_TIME
        .acquire()
        .await
        .map_err(|_| AppError::Unavailable)?;
    let compare = Arc::clone(compare);
    let work = tokio::task::spawn_blocking(move || {
        // Held until the work ends, even when nobody waits for it any more.
        let _turn = turn;
        work(&compare)
    });
    work.await.map_err(|_| AppError::Unavailable)
}

/// One comparison: what it was asked, on the configuration it started from.
struct Compare {
    state: AppState,
    config: Arc<MockConfig>,
    /// The place of the service in the configuration.
    at: usize,
    methods: Vec<String>,
}

/// A request of the log to send again, and the rule that answers it.
struct Again {
    entry: Arc<LogEntry>,
    captured: Arc<CapturedRequest>,
    /// The place of the rule in the service.
    rule: usize,
    sub_params: HashMap<String, String>,
}

#[derive(Default)]
struct NotSentRequests(BTreeMap<(NotSent, String), usize>);

impl NotSentRequests {
    fn add(&mut self, reason: NotSent, method: &str) {
        *self.0.entry((reason, method.into())).or_default() += 1;
    }
}

impl Compare {
    fn service(&self) -> &Service {
        &self.config.services[self.at]
    }

    fn group(&self) -> Option<&Group> {
        let name = self.service().group_name.as_deref()?;
        self.config.groups.iter().find(|group| group.name == name)
    }

    /// The requests to send, the latest first. Past a bound, a request is counted without looking for its rule.
    fn chosen(&self) -> (Vec<Again>, NotSentRequests) {
        let end = Instant::now() + TIME_OF_CHOICE;
        let mut left = NotSentRequests::default();
        let mut chosen: Vec<Again> = Vec::new();
        for (entry, captured) in distinct_requests(&self.state, self.service()) {
            let method = entry.method.as_str();
            if !["GET", "HEAD"].contains(&method) && !self.methods.contains(&entry.method) {
                left.add(NotSent::Method, method);
            } else if captured.body_truncated || captured.body.contains(char::REPLACEMENT_CHARACTER)
            {
                left.add(NotSent::Body, method);
            } else if chosen.len() == MAX_SENT || Instant::now() >= end {
                left.add(NotSent::Bound, method);
            } else if let Some((rule, sub_params)) = self.rule_of(&entry, &captured) {
                if chosen.iter().filter(|one| one.rule == rule).count() == MAX_SENT_OF_RULE {
                    left.add(NotSent::Bound, method);
                    continue;
                }
                chosen.push(Again {
                    entry,
                    captured,
                    rule,
                    sub_params,
                });
            } else {
                left.add(NotSent::NoRule, method);
            }
        }
        (chosen, left)
    }

    /// The rule that mocks the answer to this request now, with the parameters of its path. The log hides the value of
    /// some headers: a rule that asks for one of them, and whose other conditions hold, may answer or not. It is taken
    /// for the one that answers when it did then, and passed over otherwise.
    fn rule_of(
        &self,
        entry: &LogEntry,
        captured: &CapturedRequest,
    ) -> Option<(usize, HashMap<String, String>)> {
        let request = self.request_of(entry, captured);
        let is_hidden = |condition: &Condition| {
            let ConditionSource::Header(name) = &condition.source else {
                return false;
            };
            let mut headers = captured.headers.iter();
            // That the header is there can be told.
            condition.operator != Operator::Exists
                && headers
                    .any(|(header, value)| header.eq_ignore_ascii_case(name) && value == REDACTED)
        };
        let first = self
            .service()
            .rules
            .iter()
            .enumerate()
            .find_map(|(at, rule)| {
                let answers = |conditions: ConditionGroup| {
                    let rule = Rule {
                        conditions,
                        ..rule.clone()
                    };
                    let (_, params) = MatchEngine::first_match(&[rule], &request)?;
                    Some((at, params))
                };
                let all = &rule.conditions;
                if !all.all_of.iter().chain(&all.any_of).any(is_hidden) {
                    let (_, params) =
                        MatchEngine::first_match(std::slice::from_ref(rule), &request)?;
                    return Some((at, params));
                }
                let told = |conditions: &[Condition]| -> Vec<Condition> {
                    let told = conditions.iter().filter(|one| !is_hidden(one));
                    told.cloned().collect()
                };
                let (told_all, told_any) = (told(&all.all_of), told(&all.any_of));
                // One of several is enough: those that can be told may be.
                if told_all.len() == all.all_of.len() && !told_any.is_empty() {
                    let told = answers(ConditionGroup {
                        all_of: told_all.clone(),
                        any_of: told_any.clone(),
                    });
                    if told.is_some() {
                        return told;
                    }
                }
                if entry.rule_matched.as_ref() != Some(&rule.name) {
                    return None;
                }
                answers(ConditionGroup {
                    all_of: told_all,
                    any_of: if told_any.len() == all.any_of.len() {
                        told_any
                    } else {
                        Vec::new()
                    },
                })
            });
        first.filter(|(at, _)| self.service().rules[*at].action != RuleAction::Proxy)
    }

    fn request_of(&self, entry: &LogEntry, captured: &CapturedRequest) -> RequestData {
        RequestData {
            query_params: captured.query_params.clone(),
            headers: captured.headers.clone(),
            body: captured.body.clone().into_bytes(),
            content_type: captured.content_type.clone(),
            path_params: captured.path_params.clone(),
            method: entry.method.clone(),
            remaining_path: captured.remaining_path.clone(),
            state: captured.state.clone(),
            tables: TablesInReach::new(self.service(), self.group()),
        }
    }

    /// What the service answers now to a request of the log, in the state it was then in: rendered as `intercept` does,
    /// without the errors and the delays of the chaos mode, and without moving anything (a state, a counter, a call
    /// back).
    fn answer_of_mock(&self, asked: &Again) -> MockAnswer {
        let (state, entry, captured) = (&self.state, &asked.entry, &asked.captured);
        let rule = &self.service().rules[asked.rule];
        let request = self.request_of(entry, captured);
        let mut path_params = request.path_params.clone();
        path_params.extend(asked.sub_params.clone());

        let headers = header_map(&request.headers);
        let asked = AskedNames {
            headers: &headers,
            query: &request.query_params,
        };
        let situation = state.situations.of(self.group(), asked);
        let answering = Answering::new(rule, &self.service().name, asked, situation);
        let answer = answering.response();
        let script = rule.script.as_ref().map(|script| {
            let context = ScriptContext {
                body: captured.body.clone(),
                headers: request.headers.clone(),
                query_params: request.query_params.clone(),
                path_params: path_params.clone(),
            };
            let result = state.script_engine.execute(script, &context);
            result.unwrap_or_default()
        });
        let context = TemplateContext {
            path_params: &path_params,
            query_params: &request.query_params,
            headers: &request.headers,
            request_body: &request.body,
            request_path: &entry.path,
            seq_counter: 0,
            state: request.state.as_deref().unwrap_or(START),
            script_result: script.as_ref(),
            row: MatchEngine::row_of(&rule.conditions, &request, &path_params),
        };
        let segments: Vec<&str> = entry.path.split('/').filter(|s| !s.is_empty()).collect();
        let (status, headers, body) = render_response(answer, &segments, &context);
        let content_type = headers
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            .map(|(_, value)| media_type(&value));
        MockAnswer {
            rule: rule.name.clone(),
            status: status.as_u16(),
            content_type,
            body: (answer.file.is_none() && answer.events.is_none()).then_some(body),
        }
    }
}

/// The address without its `user:password@`: the authorization given takes their place.
fn without_credentials(target: String) -> String {
    let Ok(mut url) = url::Url::parse(&target) else {
        return target;
    };
    if url.set_username("").is_err() || url.set_password(None).is_err() {
        return target;
    }
    url.into()
}

/// The requests that the rules of the service answered, the latest first, each once.
fn distinct_requests(
    state: &AppState,
    service: &Service,
) -> Vec<(Arc<LogEntry>, Arc<CapturedRequest>)> {
    let (entries, _) = state
        .request_log
        .of_services(|group, name| service_matches(service, group, name));
    let mut seen = HashSet::new();
    let mocked = entries.into_iter().filter_map(|entry| {
        let mocked = entry.mode == "mock" && entry.callback.is_none();
        let captured = entry.captured.clone().filter(|_| mocked)?;
        let key = (
            entry.method.clone(),
            entry.path.clone(),
            captured.query.clone(),
            captured.body.clone(),
        );
        seen.insert(key).then_some((entry, captured))
    });
    mocked.collect()
}

struct MockAnswer {
    rule: String,
    status: u16,
    content_type: Option<String>,
    /// `None` when it is not a document: a file, a stream of events.
    body: Option<String>,
}

/// The headers that HTTP accepts, and not the values the log hid.
fn header_map(headers: &HashMap<String, String>) -> HeaderMap {
    let headers = headers.iter().filter(|(_, value)| *value != REDACTED);
    let headers = headers.filter_map(|(name, value)| {
        let name = HeaderName::from_bytes(name.as_bytes()).ok()?;
        Some((name, HeaderValue::from_bytes(value.as_bytes()).ok()?))
    });
    headers.collect()
}

/// The request to send to the target: the one of the log, without what is Mimicway's own or would change the answer
/// (a condition on its date, a range of its bytes, a compression).
fn request_again(asked: &Again, authorization: Option<&HeaderValue>) -> Request<axum::body::Body> {
    let captured = &asked.captured;
    let names = [&SCENARIO, &SITUATION, &TIME];
    // As it was written, repeated names and encoding included.
    let own = |pair: &str| {
        let read = url::form_urlencoded::parse(pair.as_bytes()).next();
        read.is_some_and(|(name, _)| names.iter().any(|place| place.parameter == name))
    };
    let query = captured.query.as_deref().map(|query| {
        let kept: Vec<&str> = query.split('&').filter(|pair| !own(pair)).collect();
        kept.join("&")
    });
    let uri = match query {
        Some(query) if !query.is_empty() => format!("/?{query}"),
        _ => "/".to_string(),
    };
    let mut request = Request::new(axum::body::Body::from(captured.body.clone()));
    *request.uri_mut() = uri.parse().unwrap_or_default();
    *request.method_mut() = Method::from_bytes(asked.entry.method.as_bytes()).unwrap_or_default();
    let mut headers = header_map(&captured.headers);
    for name in [
        header::HOST,
        header::CONTENT_LENGTH,
        header::RANGE,
        header::IF_NONE_MATCH,
        header::IF_MODIFIED_SINCE,
        header::IF_MATCH,
        header::IF_UNMODIFIED_SINCE,
        header::IF_RANGE,
        header::EXPECT,
    ] {
        headers.remove(name);
    }
    for place in names {
        headers.remove(place.header);
    }
    headers.insert(
        header::ACCEPT_ENCODING,
        HeaderValue::from_static("identity"),
    );
    if !captured.body.is_empty() {
        headers.insert(header::CONTENT_LENGTH, captured.body.len().into());
    }
    if let Some(authorization) = authorization {
        headers.insert(header::AUTHORIZATION, authorization.clone());
    }
    *request.headers_mut() = headers;
    request
}

/// The path the relay sends to the target: the one of the request, without the group and the name of the service.
fn path_at_target<'p>(service: &Service, group: Option<&Group>, path: &'p str) -> &'p str {
    let code = crate::server::intercept::code_of(group);
    let prefix = match code {
        Some(code) => format!("/{code}/{}", service.name),
        None => format!("/{}", service.name),
    };
    path.strip_prefix(&prefix).unwrap_or(path)
}

struct RealAnswer {
    status: StatusCode,
    content_type: Option<String>,
    body: Result<axum::body::Bytes, Unread>,
}

async fn ask(
    compare: &Compare,
    target: &str,
    path: &str,
    mut request: Request<axum::body::Body>,
    time: Duration,
) -> Result<RealAnswer, Verdict> {
    let service = compare.service();
    request
        .extensions_mut()
        .insert(crate::engine::RelayingService {
            group: service.group_name.clone(),
            name: service.name.clone(),
        });
    let answer = async {
        let forwarded = compare.state.proxy.forward(target, path, request);
        let answer = forwarded.await.map_err(|e| match e {
            ProxyError::Refused => Verdict::RefusedTarget,
            ProxyError::Upstream(StatusCode::GATEWAY_TIMEOUT) => Verdict::Timeout,
            ProxyError::Upstream(_) => Verdict::Unreachable,
        })?;
        let (content_type, encoded) = {
            let text = |name| {
                let value: Option<&HeaderValue> = answer.headers().get(name);
                value.and_then(|value| value.to_str().ok())
            };
            let encoding = text(header::CONTENT_ENCODING);
            let encoded = encoding.is_some_and(|e| !e.trim().eq_ignore_ascii_case("identity"));
            (text(header::CONTENT_TYPE).map(media_type), encoded)
        };
        let status = answer.status();
        let body = if encoded {
            Err(Unread::Encoded)
        } else {
            let limited = http_body_util::Limited::new(answer.into_body(), MAX_ANSWER);
            match http_body_util::BodyExt::collect(limited).await {
                Ok(body) => Ok(body.to_bytes()),
                Err(e) if e.is::<http_body_util::LengthLimitError>() => Err(Unread::TooLarge),
                Err(_) => return Err(Verdict::Unreachable),
            }
        };
        Ok(RealAnswer {
            status,
            content_type,
            body,
        })
    };
    tokio::time::timeout(time, answer)
        .await
        .unwrap_or(Err(Verdict::Timeout))
}

fn judge(mock: MockAnswer, real: Result<RealAnswer, Verdict>, entry: &LogEntry) -> Compared {
    let mut compared = Compared {
        rule: mock.rule,
        method: entry.method.clone(),
        path: entry.path.clone(),
        verdict: Verdict::Same,
        mock_status: mock.status,
        real_status: None,
        differences: Vec::new(),
        difference_count: 0,
        unread: None,
    };
    let real = match real {
        Ok(real) => real,
        Err(verdict) => {
            compared.verdict = verdict;
            return compared;
        }
    };
    let status = real.status.as_u16();
    compared.real_status = Some(status);
    if status != mock.status && [401, 403].contains(&status) {
        compared.verdict = Verdict::Credentials;
        return compared;
    }
    let mut found = Found::default();
    if status != mock.status {
        found.push(|| Difference::Status {
            mock: mock.status,
            real: status,
        });
    }
    if mock.content_type != real.content_type {
        found.push(|| Difference::ContentType {
            mock: mock.content_type,
            real: real.content_type,
        });
    }
    match (mock.body, real.body) {
        // The answer to a HEAD has no body, whatever a rule writes in it.
        _ if entry.method == "HEAD" => {}
        (None, _) => compared.unread = Some(Unread::NotADocument),
        (_, Err(unread)) => compared.unread = Some(unread),
        (Some(mock), Ok(real)) => {
            let (mock, real) = (Body::read(mock.as_bytes()), Body::read(&real));
            if mock.format == Format::Other && real.format == Format::Other {
                compared.unread = Some(Unread::Format);
            } else if mock.is_too_varied || real.is_too_varied {
                compared.unread = Some(Unread::TooVaried);
            }
            of_bodies(mock, real, &mut found);
            if found.has_entries {
                compared.unread = Some(Unread::Entries);
            }
        }
    }
    if found.count > 0 {
        compared.verdict = Verdict::Different;
    }
    compared.difference_count = found.count;
    compared.differences = found.listed;
    compared
}

#[cfg(test)]
mod tests;
