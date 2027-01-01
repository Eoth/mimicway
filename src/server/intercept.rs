use crate::engine::clock::{CLOCK, Clock};
use crate::engine::matcher::match_path;
use crate::engine::script::{ScriptContext, ScriptEngine, ScriptResult};
use crate::engine::{ChaosMode, MatchEngine, RequestData, TemplateContext, render_response};
use crate::models::{
    Fault, Group, MockConfig, Rule, RuleAction, START, Service, TablesInReach, WsdlMode,
};
use crate::server::AppState;
use crate::server::callbacks::{self, Scheduled};
use crate::server::collections::{Call, Done, starts_alike};
use crate::server::faults;
use crate::server::request_log::{CapturedRequest, trace_of};
use crate::server::scenarios::{Answering, Asked, TIME};
use crate::server::states;
use crate::server::validation::{is_internal_route, is_management_api_route};
use crate::store::Digest;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::sync::Arc;

const UNREADABLE_TIME: &str = "This request asks for a time that cannot be read. Write a date from 1970 to 9999, such as 2026-12-31T10:00:00Z, or a duration, such as +2d or -1h30m.";

/// Runs a rule's script. `None` when the rule has none. A runtime error is logged and gives an empty result: a broken
/// script never blocks the response.
fn run_rule_script(
    engine: &ScriptEngine,
    rule_name: &str,
    script: &Option<String>,
    ctx: &ScriptContext,
) -> Option<ScriptResult> {
    let script = script.as_ref()?;
    match engine.execute(script, ctx) {
        Ok(result) => Some(result),
        Err(e) => {
            tracing::warn!(rule = rule_name, error = %e, "script execution failed");
            Some(ScriptResult::default())
        }
    }
}

// Runs on every incoming request: internal routes (UI, API) pass through; otherwise the service is found from the
// path, then the request is either proxied (pure proxy service) or matched against the rules in order, first match
// wins, and mocked or proxied as that rule says.
pub async fn intercept_layer(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let path = req.uri().path().to_string();

    if is_management_api_route(&path) && callbacks::is_callback(req.headers()) {
        let why = "A callback never changes nor reads a configuration of Mimicway.";
        return (StatusCode::FORBIDDEN, why).into_response();
    }
    if is_internal_route(&path) {
        tracing::trace!(path = %path, "internal route protected, skipping intercept");
        return next.run(req).await;
    }
    if crate::server::validation::has_dot_segment(&path) {
        return (
            StatusCode::BAD_REQUEST,
            "Paths with '.' or '..' segments are refused.",
        )
            .into_response();
    }

    let config = state.store.snapshot().await;

    // Groups by name, gathered at the first grouped service: looking the group up for each service costs
    // services × groups on every request. Inserted from the last group, so that the first of two groups with the same
    // name wins, as a search in order would find it.
    let mut groups: Option<HashMap<&str, &Group>> = None;
    let matched = config.services.iter().find_map(|s| {
        let group = s.group_name.as_deref().and_then(|gn| {
            groups
                .get_or_insert_with(|| {
                    let groups = config.groups.iter().rev();
                    groups.map(|g| (g.name.as_str(), g)).collect()
                })
                .get(gn)
                .copied()
        });
        let effective = build_effective_pattern(code_of(group), &s.name, &s.listen_path);
        match_path(&effective, &path).map(|(params, remaining)| (s, params, remaining, group))
    });

    match matched {
        Some((service, path_params, remaining, group)) => {
            let parent = req.headers().get("traceparent");
            let trace = parent.and_then(|value| trace_of(value.to_str().ok()?));
            let method = req.method().as_str();
            let arrived = state.request_log.arrived(service, method, &path, trace);
            let request =
                handle_service(&state, service, &path, path_params, remaining, group, req);
            let request = arrived.answer(request);
            let locale = crate::engine::fake::Locale::of(service.fake_data_locale.as_deref());
            let mut response = crate::engine::fake::LOCALE.scope(locale, request).await;
            response
                .extensions_mut()
                .insert(crate::server::browser_guard::ServiceResponse);
            response
        }
        None => next.run(req).await,
    }
}

/// What the addresses of the services of a group start with; none for a group that was given no code.
pub(crate) fn code_of(group: Option<&Group>) -> Option<&str> {
    let code = group.map(|group| group.code.as_str());
    code.filter(|code| !code.trim().is_empty())
}

pub(crate) fn build_effective_pattern(
    group_code: Option<&str>,
    name: &str,
    listen_path: &str,
) -> String {
    let lp = listen_path.trim().trim_start_matches('/');
    let base = match group_code {
        Some(code) => format!("/{code}/{name}"),
        None => format!("/{name}"),
    };
    if lp.is_empty() || lp == "*" {
        format!("{base}/*")
    } else if lp.ends_with('*') || lp.contains('{') {
        format!("{base}/{lp}")
    } else {
        format!("{base}/{lp}/*")
    }
}

/// Where an observed request sits in its service, for traffic observation: the rest of the path after the listen path
/// (what a rule's sub-path is matched against, so a suggested rule matches the calls it was built from) and the
/// parameters the listen path itself captured.
struct ObservedRoute {
    /// The generation of the observation when the relay started (`ObservationToggle::generation`).
    generation: u64,
    /// The mode of the observation when the relay started: in automatic mode the relay sends the application through
    /// Mimicway (`server::suggestion::links::relay`).
    mode: crate::server::observation::ObservationMode,
    sub_path: String,
    path_params: HashMap<String, String>,
}

// More arguments than clippy's default allows; they belong in a request context struct.
#[allow(clippy::too_many_arguments)]
async fn do_proxy(
    state: &AppState,
    service: &Service,
    path: &str,
    method_str: &str,
    context: &str,
    group_code: Option<&str>,
    req: Request<Body>,
    captured: Option<Arc<CapturedRequest>>,
    observe: Option<ObservedRoute>,
) -> Response {
    // A purely mocked service has no target: never try to proxy to an empty URL. Saving refuses a pure proxy without a
    // target, but a proxy rule can still match on a service that became purely mocked later (saving only warns), so
    // answer with a clear error here rather than a confusing one (invalid URL, DNS failure).
    if service.real_target_url.trim().is_empty() {
        tracing::warn!(
            service_key = %service.name, method = %method_str, path = %path,
            context = %context, mode = "proxy-blocked",
            "proxy attempted on a purely-mocked service (no target configured)"
        );
        let message = "This service is purely mocked (no target configured): the request cannot be forwarded.";
        state.request_log.log_proxy(
            service,
            method_str,
            path,
            "(no target configured)",
            StatusCode::BAD_GATEWAY.as_u16(),
            captured,
        );
        return (StatusCode::BAD_GATEWAY, message).into_response();
    }

    let prefix = match group_code {
        Some(code) => format!("/{}/{}", code, service.name),
        None => format!("/{}", service.name),
    };
    let proxy_path = path.strip_prefix(&prefix).unwrap_or(path);
    let target = crate::engine::target_url(&service.real_target_url, proxy_path, None);
    // Saving refuses these targets; one saved before gets an answer that says what is wrong, where the HTTP client would
    // answer 502 without a reason, and never lets the path of the request choose where the relay goes.
    if let Some(refusal) = crate::engine::target_refusal(&service.real_target_url, &target) {
        use crate::engine::TargetRefusal;
        let (logged, message) = match refusal {
            TargetRefusal::Scheme(scheme) => (
                "(target in a scheme the relay does not speak)",
                format!(
                    "The target of this service starts with {scheme}://, and the relay speaks HTTP and HTTPS only: the \
request was not forwarded. Save the service with a target that starts with http:// or https://."
                ),
            ),
            TargetRefusal::NoHost => (
                "(target without a host)",
                "The target of this service names no host, so the path of the request would choose where it goes: the \
request was not forwarded. Save the service with a target that names its host (http://host:port/...)."
                    .to_owned(),
            ),
        };
        tracing::warn!(
            service_key = %service.name, method = %method_str, path = %path,
            context = %context, mode = "proxy-blocked", reason = logged,
            "proxy refused: the relay cannot send to this target"
        );
        state.request_log.log_proxy(
            service,
            method_str,
            path,
            logged,
            StatusCode::BAD_GATEWAY.as_u16(),
            captured,
        );
        return (StatusCode::BAD_GATEWAY, message).into_response();
    }
    // A target that leads back to this service, under an address no check can know for Mimicway's own (a bridge
    // address, a service name of a cluster), would relay the same call to itself until its headers overflow: the hop
    // mark this service put on the request recognises it at the first hop back. The mark is the service's own, so that
    // a chain of services of this instance still relays; a round whose path grows from one service to the next is
    // recognised by the number of relays the request went through.
    let relaying = crate::engine::RelayingService {
        group: service.group_name.clone(),
        name: service.name.clone(),
    };
    let arrival = req.uri().path_and_query().map_or("/", |pq| pq.as_str());
    let outgoing =
        crate::engine::target_url(&service.real_target_url, proxy_path, req.uri().query());
    let relay_loop =
        state
            .proxy
            .relay_loop(&relaying, method_str, arrival, &outgoing, req.headers());
    let mut req = req;
    req.extensions_mut().insert(relaying);
    if let Some(message) = relay_loop {
        tracing::warn!(
            service_key = %service.name, method = %method_str, path = %path,
            context = %context, mode = "proxy-blocked",
            "proxy refused: the request is in a relay loop"
        );
        state.request_log.log_proxy(
            service,
            method_str,
            path,
            "(relay loop)",
            StatusCode::LOOP_DETECTED.as_u16(),
            captured,
        );
        return (StatusCode::LOOP_DETECTED, message).into_response();
    }
    tracing::info!(
        service_key = %service.name,
        method = %method_str,
        path = %path,
        mode = "proxy",
        context = %context,
        target = %crate::server::redaction::redact_url_credentials(&target),
        "proxy forwarding"
    );
    if let Some(route) = observe {
        return do_proxy_observed(
            state, service, path, method_str, proxy_path, &target, req, captured, route,
        )
        .await;
    }

    match state
        .proxy
        .forward(&service.real_target_url, proxy_path, req)
        .await
    {
        Ok(resp) => {
            let status = resp.status().as_u16();
            state
                .request_log
                .log_proxy(service, method_str, path, &target, status, captured);
            resp
        }
        Err(error) => {
            state.request_log.log_proxy(
                service,
                method_str,
                path,
                &target,
                error.status().as_u16(),
                captured,
            );
            error.into_response()
        }
    }
}

/// The same relay as `do_proxy`'s default branch, plus a capture for traffic observation (`server::observation`).
/// Only called for a service a user chose to observe. `ProxyClient::forward_with_capture` falls back to plain
/// streaming whenever a capture would not be safe (size unknown or too large): only that exchange is not observed.
/// In manual mode the relayed traffic is unchanged; in automatic mode the response goes through `relay_in_automatic`,
/// and observation keeps the backend's own response.
// More arguments than clippy's default allows, as for do_proxy; they belong in a request context struct.
#[allow(clippy::too_many_arguments)]
async fn do_proxy_observed(
    state: &AppState,
    service: &Service,
    path: &str,
    method_str: &str,
    proxy_path: &str,
    target: &str,
    req: Request<Body>,
    captured: Option<Arc<CapturedRequest>>,
    route: ObservedRoute,
) -> Response {
    let max_buffer = crate::server::observation::max_buffer_size();
    let automatic = route.mode == crate::server::observation::ObservationMode::Automatic;
    let own = automatic
        .then(|| crate::server::suggestion::links::relay::OwnBase::of_request(req.headers()));
    match state
        .proxy
        .forward_with_capture(&service.real_target_url, proxy_path, req, max_buffer)
        .await
    {
        Ok((resp, capture)) => {
            let status = resp.status().as_u16();
            state
                .request_log
                .log_proxy(service, method_str, path, target, status, captured);
            let (resp, rewrite) = match own {
                Some(own) => {
                    let body = capture.as_ref().map(|raw| raw.response_body.clone());
                    let (resp, rewrite) =
                        relay_in_automatic(state, resp, body, own, service, &route, max_buffer)
                            .await;
                    (resp, Some(rewrite))
                }
                None => (resp, None),
            };
            if let Some(raw) = capture {
                // Keyed by group name, like the API that enables observation and lists suggestions (the
                // group code only exists in service URLs).
                let exchange = observed_exchange(
                    raw.request,
                    path,
                    route.path_params,
                    raw.response_status,
                    raw.response_headers,
                    &raw.response_body,
                    raw.response_content_type,
                );
                let mut exchange = exchange;
                exchange.rewrite = rewrite;
                let key = crate::server::observation::ObservationKey {
                    group_name: service.group_name.clone(),
                    service_name: service.name.clone(),
                    method: method_str.to_string(),
                    sub_path: route.sub_path,
                    operation: crate::server::suggestion::request_operation(&exchange),
                };
                state.observation.record(key, exchange, route.generation);
                // Automatic mode saves the rules this call may explain (`server::automatic`).
                if automatic {
                    crate::server::automatic::wake(
                        state,
                        service.group_name.as_deref(),
                        &service.name,
                    );
                }
            }
            resp
        }
        Err(failure) => {
            let status = failure.error.status().as_u16();
            state
                .request_log
                .log_proxy(service, method_str, path, target, status, captured);
            // Kept apart from the exchanges, with the request as it was buffered, and never read by suggestions.
            if let Some(request) = failure.request {
                let exchange = observed_exchange(
                    *request,
                    path,
                    route.path_params,
                    0,
                    HashMap::new(),
                    b"",
                    None,
                );
                state.observation.record_failure(
                    crate::server::observation::FailedCall {
                        group_name: service.group_name.clone(),
                        service_name: service.name.clone(),
                        method: method_str.to_string(),
                        operation: crate::server::suggestion::request_operation(&exchange),
                        request: exchange,
                        cause: failure.cause,
                        detail: failure.detail,
                        status,
                        target: crate::server::redaction::redact_url_credentials(target),
                    },
                    route.generation,
                );
            }
            failure.error.into_response()
        }
    }
}

/// The response of a relay of `service`, observed in automatic mode, with the addresses that a service in proxy mode of
/// its group reaches as written replaced by that service's address (decision 4): its address headers always, its body
/// when the relay captured it whole (`body`). First, a service is created in front of each address no service reaches
/// (`automatic::cover_response`); the services are then those of the configuration of that moment.
/// The work runs on a thread for blocking work: the body may be as large as the capture's bound. Should that thread
/// fail, the response goes as the backend sent it.
async fn relay_in_automatic(
    state: &AppState,
    resp: Response,
    body: Option<axum::body::Bytes>,
    own: Option<crate::server::suggestion::links::relay::OwnBase>,
    service: &Service,
    route: &ObservedRoute,
    max_buffer: usize,
) -> (Response, crate::server::suggestion::links::relay::Rewrite) {
    use crate::server::suggestion::links;
    let status = resp.status();
    crate::server::automatic::cover_response(
        state,
        service,
        route.generation,
        status,
        resp.headers(),
        body.clone(),
        own.as_ref(),
    )
    .await;
    let config = state.store.snapshot().await;
    let group = service.group_name.clone();
    let mut headers = resp.headers().clone();
    let rewritten = tokio::task::spawn_blocking(move || {
        let covers = links::Covers::for_relay(&config, group.as_deref());
        let (new_body, rewrite) = links::relay::rewrite_response(
            status,
            &mut headers,
            body.as_deref(),
            &covers,
            own.as_ref(),
            max_buffer,
        );
        (headers, new_body, rewrite)
    })
    .await;
    match rewritten {
        Ok((headers, new_body, rewrite)) => {
            let (mut parts, old_body) = resp.into_parts();
            parts.headers = headers;
            let body = new_body.map_or(old_body, Body::from);
            (Response::from_parts(parts, body), rewrite)
        }
        Err(error) => {
            tracing::error!(%error, "rewriting a relayed response failed; relayed as it came");
            (resp, Default::default())
        }
    }
}

/// An observed exchange from a captured request and the response it got (status 0 and an empty side for none), the
/// request's credentials redacted and its bodies cut by `ObservedExchange::new`.
fn observed_exchange(
    request: crate::engine::CapturedRequestRaw,
    path: &str,
    path_params: HashMap<String, String>,
    response_status: u16,
    response_headers: HashMap<String, String>,
    response_body: &[u8],
    response_content_type: Option<String>,
) -> crate::server::observation::ObservedExchange {
    let mut exchange = crate::server::observation::ObservedExchange::new(
        request.query_params,
        request.headers,
        &request.body,
        request.content_type,
        response_status,
        response_headers,
        response_body,
        response_content_type,
    );
    exchange.request_path_params = path_params;
    exchange.request_host = request.host;
    exchange.request_path = path.to_string();
    exchange.request_query = request.query;
    exchange
}

/// Whether the configuration still holds this service as it was read.
fn is_still(service: &Service, now: &MockConfig) -> bool {
    let is_this = |s: &&Service| s.name == service.name && s.group_name == service.group_name;
    let now = now.services.iter().find(is_this);
    now.is_some_and(|now| std::ptr::eq(now, service) || now == service)
}

/// Answers a call that no rule took from a collection of the service (`server::collections`).
async fn answer_from_collection(
    state: &AppState,
    (service, path, method): (&Service, &str, &str),
    tables: &TablesInReach,
    call: Call<'_>,
    captured: Option<Arc<CapturedRequest>>,
) -> Response {
    // Its service may have changed while its body came, as above: what it does is then kept nowhere.
    let answer = |now: &MockConfig| {
        let collection = call.collection().to_string();
        let kept = is_still(service, now) && starts_alike(service, tables, now);
        let answered = state.collections.answer(service, tables, call, kept);
        (collection, answered)
    };
    let (collection, answered) = state.store.with_current(answer).await;
    tracing::info!(
        service_key = %service.name, method = %method, path = %path,
        mode = "collection", status = %answered.status.as_u16(),
        "request handled"
    );
    let done = Done {
        collection,
        act: answered.act,
        id: answered.id,
    };
    state.request_log.log_collection(
        service,
        method,
        path,
        done,
        answered.status.as_u16(),
        captured,
    );
    let mut response = axum::http::Response::builder().status(answered.status);
    if let Some(id) = answered.created {
        let id: String = url::form_urlencoded::byte_serialize(id.as_bytes()).collect();
        // Two slashes at its start would name another host.
        let location = format!("/{}/{}", path.trim_matches('/'), id.replace('+', "%20"));
        // Its path is the one of the request, which may hold an accented letter: read from its bytes, as below.
        response = response.header("location", location.as_bytes());
    }
    if let Some(allow) = answered.allow {
        response = response.header("allow", allow);
    }
    if answered.status == StatusCode::SERVICE_UNAVAILABLE {
        response = response.header("retry-after", "1");
    }
    let body = match answered.body {
        Some(json) => {
            response = response.header("content-type", "application/json");
            Body::from(json)
        }
        None => Body::empty(),
    };
    response
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn handle_service(
    state: &AppState,
    service: &Service,
    path: &str,
    path_params: HashMap<String, String>,
    remaining: String,
    group: Option<&Group>,
    req: Request<Body>,
) -> Response {
    let method_str = req.method().to_string();
    let gc = code_of(group);

    if !service.is_mocked {
        // Service-level proxy: the request is streamed, nothing is buffered, so the request log keeps no details for the
        // rule tester on this path. Two opt-in exceptions: observation, when a user turned it on for this service
        // (`do_proxy` captures bounded copies to suggest mock rules, `server::observation`), and recording, below.
        // A service being recorded has each exchange copied on its way, around the relay (`server::recording`).
        let group = service.group_name.as_deref();
        let recorder = state.observation.recording.recorder(
            group,
            &service.name,
            &service.real_target_url,
            &remaining,
            &path_params,
        );
        let observe = state
            .observation
            .toggle
            .observed(group, &service.name)
            .map(|observed| ObservedRoute {
                generation: observed.generation,
                mode: observed.mode,
                sub_path: remaining,
                path_params,
            });
        let (recorder, req) = match recorder {
            Some(mut recorder) => {
                let req = recorder.prepare(req);
                (Some(recorder), req)
            }
            None => (None, req),
        };
        let resp = do_proxy(
            state,
            service,
            path,
            &method_str,
            "service-level",
            gc,
            req,
            None,
            observe,
        )
        .await;
        return match recorder {
            Some(recorder) => recorder.record(resp),
            None => resp,
        };
    }

    if is_wsdl_request(req.uri().query()) {
        match service.wsdl_mode {
            WsdlMode::Mock => {
                tracing::info!(
                    service_key = %service.name, method = %method_str, path = %path,
                    "WSDL request, mode=mock, applying rules"
                );
            }
            WsdlMode::Auto | WsdlMode::Proxy => {
                tracing::info!(
                    service_key = %service.name, method = %method_str, path = %path,
                    mode = "proxy", context = "wsdl-bypass",
                    "WSDL request, bypassing mock rules"
                );
                return do_proxy(
                    state,
                    service,
                    path,
                    &method_str,
                    "wsdl-bypass",
                    gc,
                    req,
                    None,
                    None,
                )
                .await;
            }
        }
    }

    // `parts` keeps the request's own headers for a proxy rule, which relays them: the map the rules read holds one value
    // per name and only values that are text.
    let (parts, body) = req.into_parts();
    let caller = faults::Caller::of(&parts);
    let query_params = extract_query_params(parts.uri.query());
    let headers = extract_headers(&parts.headers);
    let content_type = headers.get("content-type").cloned();

    let budget = parts
        .extensions
        .get::<crate::server::limits::BodyBudget>()
        .cloned();
    let stream_budget = parts
        .extensions
        .get::<crate::server::limits::StreamBudget>()
        .cloned();
    let content_length = parts
        .headers
        .get(axum::http::header::CONTENT_LENGTH)
        .cloned();
    // `_held` keeps this body's share of the memory budget until the response is built.
    let (body_bytes, _held) = match crate::server::limits::read_body(
        body,
        content_length.as_ref(),
        crate::server::limits::MAX_SERVICE_BODY,
        budget.as_ref(),
    )
    .await
    {
        Ok(read) => read,
        Err(e) => return e.into_response(),
    };

    let mut request_data = RequestData {
        query_params,
        headers,
        body: body_bytes,
        content_type,
        path_params: path_params.clone(),
        method: method_str.clone(),
        remaining_path: remaining,
        state: None,
        tables: TablesInReach::new(service, group),
    };

    let asked = Asked {
        headers: &parts.headers,
        query: &request_data.query_params,
    };
    let situation = state.situations.of(group, asked);
    // `None`: the request says a time that cannot be read, and gets a 400.
    let clock = Clock::of(service.clock.as_deref(), asked.name(&TIME));
    // The seconds to wait, when the rule takes no more calls.
    let mut past_limit = None;
    // Whether a rule gives its response; a refusal is not one of the answers its state counts.
    let mut gives_its_response = |rule: &Rule| {
        if rule.action == RuleAction::Proxy {
            return true;
        }
        let answering = Answering::new(rule, &service.name, asked, situation);
        let limit = answering.response().chaos.as_ref().and_then(|c| c.limit);
        past_limit = limit.filter(|_| clock.is_some()).and_then(|limit| {
            let now = tokio::time::Instant::now();
            state.call_limits.refuses(service, &answering, limit, now)
        });
        clock.is_some() && past_limit.is_none()
    };

    let matched = if service.rules.iter().any(|rule| rule.state.is_some()) {
        let may_answer = states::may_answer(&service.rules, &request_data);
        // The body may have taken long to come: a service changed meanwhile is not moved by the rules it had. No change
        // happens within this step.
        let choose = |now: &MockConfig| {
            let answers = |rule: &Rule| gives_its_response(rule) && is_still(service, now);
            state.states.choose(service, may_answer, answers)
        };
        let (found, matched) = state.store.with_current(choose).await;
        request_data.state = Some(found);
        matched
    } else {
        let matched = MatchEngine::first_match(&service.rules, &request_data);
        if let Some((rule, _)) = &matched {
            gives_its_response(rule);
        }
        matched
    };

    // The request is already fully buffered for matching (`request_data`), so keeping its details for the rule tester
    // costs one copy, not a new capture (see CapturedRequest in request_log.rs).
    let captured = Arc::new(CapturedRequest {
        query: parts.uri.query().map(str::to_string),
        ..CapturedRequest::from_request_data(&request_data)
    });
    state.request_log.received(&captured);
    let captured = Some(captured);

    if matched.is_none()
        && let Some(call) = Call::of(
            service,
            &method_str,
            &request_data.remaining_path,
            &request_data.body,
        )
    {
        let at = (service, path, method_str.as_str());
        let tables = &request_data.tables;
        return answer_from_collection(state, at, tables, call, captured).await;
    }

    let taken_by = matched.as_ref().map(|(rule, _)| rule.name.as_str());
    state.request_log.count(service, taken_by);

    let Some((rule, sub_params)) = matched else {
        tracing::warn!(
            service_key = %service.name, method = %method_str, path = %path,
            mode = "no-rule",
            "no matching rule, returning 404"
        );
        state
            .request_log
            .log_no_rule(service, &method_str, path, captured);
        // Tell a purely mocked service apart from a service with a target that only lacks a rule, to point the diagnosis
        // in the right direction.
        let message = if service.real_target_url.trim().is_empty() {
            "No rule matches this request: this service is purely mocked (no target configured)."
        } else {
            "No rule matches this request for this service."
        };
        return (StatusCode::NOT_FOUND, message).into_response();
    };

    if rule.action == RuleAction::Proxy {
        tracing::info!(
            service_key = %service.name, method = %method_str, path = %path,
            rule = %rule.name, mode = "proxy",
            "rule matched with action=proxy"
        );
        let proxy_req = Request::from_parts(parts, Body::from(request_data.body));
        return do_proxy(
            state,
            service,
            path,
            &method_str,
            &format!("rule:{}", rule.name),
            gc,
            proxy_req,
            captured,
            None,
        )
        .await;
    }

    let path_segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let seq = state.sequences.next(service);

    let mut merged_params = path_params;
    merged_params.extend(sub_params);

    let mut answering = Answering::new(rule, &service.name, asked, situation);
    let answer = answering.response();
    let log = |answering: Answering, status: u16, captured| {
        state
            .request_log
            .log_mock(service, &method_str, path, answering, status, captured);
    };
    let Some(clock) = clock else {
        let status = StatusCode::BAD_REQUEST;
        log(answering, status.as_u16(), captured);
        return (status, UNREADABLE_TIME).into_response();
    };

    let chaos = answer.chaos.as_ref();
    let respond = async {
        if let Some(chaos) = chaos {
            if let Some(seconds) = past_limit {
                let status = StatusCode::TOO_MANY_REQUESTS;
                log(answering, status.as_u16(), captured);
                let after = [(axum::http::header::RETRY_AFTER, seconds.to_string())];
                return (status, after, "This rule takes no more calls for now.").into_response();
            }
            ChaosMode::maybe_delay(chaos).await;
            if ChaosMode::should_inject_error(chaos) {
                answering.fault = chaos.fault;
                match chaos.fault {
                    None => {
                        let status = ChaosMode::error_status(chaos);
                        log(answering, status.as_u16(), captured);
                        return (status, "chaos error injected").into_response();
                    }
                    Some(Fault::NoResponse) => {
                        log(answering, 0, captured);
                        return faults::dropped();
                    }
                    // Once the response has begun.
                    Some(Fault::AfterHeaders | Fault::MidBody) => {}
                }
            }
        }

        // A failing script is logged and never blocks the response. The body is copied into the context only for a rule
        // that has a script: a copy of a 10 MiB body on every mocked request was memory held for nothing.
        let script_ctx = ScriptContext {
            body: if rule.script.is_some() {
                String::from_utf8_lossy(&request_data.body).into_owned()
            } else {
                String::new()
            },
            headers: request_data.headers.clone(),
            query_params: request_data.query_params.clone(),
            path_params: merged_params.clone(),
        };
        let script_result =
            run_rule_script(&state.script_engine, &rule.name, &rule.script, &script_ctx);

        let ctx = TemplateContext {
            path_params: &merged_params,
            query_params: &request_data.query_params,
            headers: &request_data.headers,
            request_body: &request_data.body,
            request_path: path,
            seq_counter: seq,
            state: request_data.state.as_deref().unwrap_or(START),
            script_result: script_result.as_ref(),
            row: MatchEngine::row_of(&rule.conditions, &request_data, &merged_params),
        };

        // A response that a fault cuts is one the rule failed to give.
        let callbacks = || match answering.fault {
            None => callbacks::render(state, (service, rule), answer, &parts.headers, &ctx),
            Some(_) => None,
        };
        let followed = |response, next: Option<Scheduled>| match next {
            Some(next) => next.after(response),
            None => response,
        };

        if let Some(events) = &answer.events {
            let next = callbacks();
            let sent = crate::server::event_stream::respond(
                state,
                service,
                answering,
                &method_str,
                path,
                events,
                &ctx,
                captured,
                stream_budget.as_ref(),
                caller,
            )
            .await;
            return sent.map_or_else(|refusal| *refusal, |response| followed(response, next));
        }

        let (status, resp_headers, body) = render_response(answer, &path_segments, &ctx);
        let rate = chaos.and_then(|chaos| chaos.bytes_per_second);
        let content = match &answer.file {
            None => faults::Content::Text(body.into()),
            Some(file) => {
                let digest = Digest::parse(&file.sha256);
                let found = match digest {
                    Some(digest) => state.store.stored_file(digest).await,
                    None => None,
                };
                let Some(found) = found else {
                    let status = StatusCode::INTERNAL_SERVER_ERROR;
                    answering.fault = None;
                    tracing::error!(
                        service_key = %service.name, rule = %rule.name, file = %file.name,
                        "the file of a rule is not in the data directory"
                    );
                    log(answering, status.as_u16(), captured);
                    let message = format!(
                        "The file \"{}\" of this rule is not on this server: choose it again in the rule.",
                        file.name
                    );
                    return (status, message).into_response();
                };
                faults::Content::File(found)
            }
        };
        let length = content.length();
        if let Some(cut_at) = faults::cut_of(answering.fault, length)
            && !caller.sees_a_cut(status, &resp_headers, cut_at, Some(length))
        {
            answering.fault = Some(Fault::NoResponse);
            log(answering, 0, captured);
            return faults::dropped();
        }
        let sent = faults::body(content, answering.fault, rate, stream_budget.as_ref());
        let Some((body, length)) = sent else {
            answering.fault = None;
            log(
                answering,
                StatusCode::SERVICE_UNAVAILABLE.as_u16(),
                captured,
            );
            return crate::server::limits::busy();
        };
        tracing::info!(
            service_key = %service.name,
            method = %method_str,
            path = %path,
            mode = "mock",
            rule = %rule.name,
            scenario = answering.scenario_name(),
            status = %status.as_u16(),
            "request handled"
        );
        log(answering, status.as_u16(), captured);
        let mut response = axum::http::Response::builder().status(status);
        for (name, value) in &resp_headers {
            // From its bytes: an accented letter is one that a header may carry, and `from_str` refuses it.
            match HeaderValue::from_bytes(value.as_bytes()) {
                Ok(hv) => response = response.header(name.as_str(), hv),
                // A rendered value may hold a line break or a control character taken from the request, which no
                // header can carry: the header is left out rather than the response failing.
                Err(_) => tracing::warn!(
                    service_key = %service.name, rule = %rule.name, header = %name,
                    "response header left out: its value is not a valid header value"
                ),
            }
        }
        let next = callbacks();
        let has_length = |(name, _): &(String, String)| name.eq_ignore_ascii_case("content-length");
        if let Some(length) = length.filter(|_| !resp_headers.iter().any(has_length)) {
            response = response.header(axum::http::header::CONTENT_LENGTH, length);
        }
        response.body(body).map_or_else(
            |_| StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            |response| followed(response, next),
        )
    };
    CLOCK.scope(clock, respond).await
}

fn is_wsdl_request(query: Option<&str>) -> bool {
    query
        .map(|q| {
            q.split('&').any(|part| {
                let key = part.split('=').next().unwrap_or("");
                key.eq_ignore_ascii_case("wsdl")
            })
        })
        .unwrap_or(false)
}

fn extract_query_params(query: Option<&str>) -> HashMap<String, String> {
    query
        .map(|q| {
            url::form_urlencoded::parse(q.as_bytes())
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect()
        })
        .unwrap_or_default()
}

fn extract_headers(headers: &axum::http::HeaderMap) -> HashMap<String, String> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|v| (name.as_str().to_string(), v.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::matcher::match_path;
    use crate::models::{
        BodyFragment, Condition, ConditionGroup, ConditionSource, HeaderEntry, MockConfig,
        MockResponse, Operator, Rule,
    };
    use crate::store::MockStore;

    #[test]
    fn effective_pattern() {
        assert_eq!(
            build_effective_pattern(None, "insee", "/v4/sirene/{siret}"),
            "/insee/v4/sirene/{siret}"
        );
        assert_eq!(build_effective_pattern(None, "svc-a", "/*"), "/svc-a/*");
        assert_eq!(
            build_effective_pattern(None, "svc", "/api/v4"),
            "/svc/api/v4/*",
            "a listen_path without wildcard or parameter gets an implicit /*"
        );
    }

    #[test]
    fn namespace_match() {
        let pattern = build_effective_pattern(None, "insee", "/v4/sirene/{siret}");
        let r = match_path(&pattern, "/insee/v4/sirene/44306184100047");
        assert!(r.is_some());
        let (params, remaining) = r.unwrap();
        assert_eq!(params.get("siret").unwrap(), "44306184100047");
        assert_eq!(remaining, "");
    }

    #[test]
    fn namespace_no_collision() {
        let p1 = build_effective_pattern(None, "svc-a", "/users/*");
        let p2 = build_effective_pattern(None, "svc-b", "/users/*");
        assert!(match_path(&p1, "/svc-a/users/42").is_some());
        assert!(match_path(&p1, "/svc-b/users/42").is_none());
        assert!(match_path(&p2, "/svc-b/users/42").is_some());
    }

    #[test]
    fn namespace_wildcard_remaining() {
        let pattern = build_effective_pattern(None, "api", "/*");
        let r = match_path(&pattern, "/api/foo/bar");
        assert!(r.is_some());
        let (_, remaining) = r.unwrap();
        assert_eq!(remaining, "/foo/bar");
    }

    #[test]
    fn proxy_path_strips_service_prefix_only() {
        let path = "/insee/v4/sirene/44306184100047";
        let service_name = "insee";
        let prefix = format!("/{}", service_name);
        let proxy_path = path.strip_prefix(&prefix).unwrap_or(path);
        assert_eq!(proxy_path, "/v4/sirene/44306184100047");
    }

    #[test]
    fn proxy_path_wildcard_service() {
        let path = "/api/users/42";
        let service_name = "api";
        let prefix = format!("/{}", service_name);
        let proxy_path = path.strip_prefix(&prefix).unwrap_or(path);
        assert_eq!(proxy_path, "/users/42");
    }

    #[test]
    fn proxy_path_root_only() {
        let path = "/svc";
        let service_name = "svc";
        let prefix = format!("/{}", service_name);
        let proxy_path = path.strip_prefix(&prefix).unwrap_or(path);
        assert_eq!(proxy_path, "");
    }

    #[test]
    fn proxy_path_preserves_deep_business_path() {
        let path = "/myservice/api/v2/resources/123/details";
        let service_name = "myservice";
        let prefix = format!("/{}", service_name);
        let proxy_path = path.strip_prefix(&prefix).unwrap_or(path);
        assert_eq!(proxy_path, "/api/v2/resources/123/details");
    }

    #[test]
    fn non_wildcard_remaining_is_empty() {
        let pattern = build_effective_pattern(None, "insee", "/v4/sirene/{siret}");
        let r = match_path(&pattern, "/insee/v4/sirene/44306184100047");
        assert!(r.is_some());
        let (_, remaining) = r.unwrap();
        assert_eq!(remaining, "");
    }

    #[test]
    fn extract_query_params_works() {
        let params = extract_query_params(Some("a=1&b=hello"));
        assert_eq!(params.get("a").unwrap(), "1");
        assert_eq!(params.get("b").unwrap(), "hello");
    }

    #[test]
    fn extract_query_params_none() {
        assert!(extract_query_params(None).is_empty());
    }

    #[test]
    fn extract_headers_works() {
        let mut map = axum::http::HeaderMap::new();
        map.insert("x-test", HeaderValue::from_static("value"));
        let result = extract_headers(&map);
        assert_eq!(result.get("x-test").unwrap(), "value");
    }

    // --- Security tests ---

    #[test]
    fn empty_pattern_never_matches() {
        assert!(match_path("", "/").is_none());
        assert!(match_path("", "/foo").is_none());
        assert!(match_path("/", "/").is_none());
        assert!(match_path("//", "/any").is_none());
    }

    #[test]
    fn empty_listen_path_cannot_hijack_root() {
        let pattern = build_effective_pattern(None, "hijacker", "");
        assert_eq!(pattern, "/hijacker/*");
        assert!(
            match_path(&pattern, "/").is_none(),
            "service with empty listen_path must not capture /"
        );
        assert!(match_path(&pattern, "/hijacker/any").is_some());
    }

    #[test]
    fn slash_listen_path_cannot_hijack_root() {
        let pattern = build_effective_pattern(None, "hijacker", "/");
        assert_eq!(pattern, "/hijacker/*");
        assert!(
            match_path(&pattern, "/").is_none(),
            "service with listen_path '/' must not capture /"
        );
    }

    #[test]
    fn service_cannot_match_internal_api_routes() {
        assert!(is_internal_route("/api/services"));
        assert!(is_internal_route("/api/config"));
        assert!(is_internal_route("/api/logs"));
        assert!(is_internal_route("/"));
        assert!(is_internal_route("/index.html"));
        assert!(is_internal_route("/assets/main.js"));
    }

    #[test]
    fn user_service_routes_not_internal() {
        assert!(!is_internal_route("/insee/v4/sirene/123"));
        assert!(!is_internal_route("/my-svc/foo/bar"));
        assert!(!is_internal_route("/users/42"));
    }

    #[test]
    fn empty_listen_path_produces_catchall() {
        let p = build_effective_pattern(None, "svc", "");
        assert_eq!(p, "/svc/*");
        assert!(match_path(&p, "/").is_none(), "must not capture root");
        assert!(match_path(&p, "/svc/foo").is_some());
        assert!(match_path(&p, "/svc/foo/bar").is_some());
        assert!(match_path(&p, "/other").is_none());
    }

    #[test]
    fn service_matches_any_method() {
        let pattern = build_effective_pattern(None, "svc", "/v1/*");
        assert!(
            match_path(&pattern, "/svc/v1/test").is_some(),
            "service matching is path-only, no method check"
        );
    }

    #[test]
    fn group_code_prefixes_url() {
        let pattern = build_effective_pattern(Some("qtr01"), "insee", "/v4/*");
        assert_eq!(pattern, "/qtr01/insee/v4/*");
        assert!(match_path(&pattern, "/qtr01/insee/v4/sirene").is_some());
        assert!(match_path(&pattern, "/insee/v4/sirene").is_none());
    }

    #[test]
    fn group_code_catchall() {
        let pattern = build_effective_pattern(Some("abc01"), "svc", "");
        assert_eq!(pattern, "/abc01/svc/*");
        assert!(match_path(&pattern, "/abc01/svc/foo").is_some());
        assert!(match_path(&pattern, "/svc/foo").is_none());
    }

    // --- WSDL bypass tests ---

    #[test]
    fn wsdl_query_detected() {
        assert!(is_wsdl_request(Some("wsdl")));
        assert!(is_wsdl_request(Some("WSDL")));
        assert!(is_wsdl_request(Some("Wsdl")));
        assert!(is_wsdl_request(Some("wsdl=")));
        assert!(is_wsdl_request(Some("foo=bar&wsdl")));
        assert!(is_wsdl_request(Some("WSDL&other=1")));
    }

    #[test]
    fn non_wsdl_query_ignored() {
        assert!(!is_wsdl_request(None));
        assert!(!is_wsdl_request(Some("")));
        assert!(!is_wsdl_request(Some("foo=bar")));
        assert!(!is_wsdl_request(Some("wsdlx=true")));
    }

    fn empty_script_ctx() -> ScriptContext {
        ScriptContext {
            body: String::new(),
            headers: HashMap::new(),
            query_params: HashMap::new(),
            path_params: HashMap::new(),
        }
    }

    #[test]
    fn run_rule_script_returns_none_when_no_script() {
        let engine = ScriptEngine::new();
        let result = run_rule_script(&engine, "my-rule", &None, &empty_script_ctx());
        assert!(result.is_none());
    }

    #[test]
    fn run_rule_script_executes_and_returns_result() {
        let engine = ScriptEngine::new();
        let script = Some(r#""hello""#.to_string());
        let result = run_rule_script(&engine, "my-rule", &script, &empty_script_ctx());
        assert_eq!(result.unwrap().value, "hello");
    }

    #[test]
    fn run_rule_script_soft_fails_on_invalid_script() {
        let engine = ScriptEngine::new();
        let script = Some("this is not valid rhai (((".to_string());
        let result = run_rule_script(&engine, "my-rule", &script, &empty_script_ctx());
        // Never None, never a panic: an empty ScriptResult instead.
        assert_eq!(result.unwrap().value, "");
    }

    // --- The proxy forwards query parameters, custom headers, the method and the body untouched. A fake TCP target
    // behind the real router reads the raw request it receives, which checks the whole pipeline (intercept layer,
    // do_proxy, handle_service), not only ProxyClient::forward() (tested on its own in engine/proxy.rs).

    fn temp_dir_for_intercept_test() -> std::path::PathBuf {
        let dir = crate::server::test_support::temp_data_dir("intercept-test");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    use crate::server::test_support::capture_one_raw_request;

    fn disabled_auth_config() -> crate::auth::AuthConfig {
        crate::auth::AuthConfig {
            enabled: false,
            keycloak_url: String::new(),
            realm: String::new(),
            client_id: String::new(),
            super_admins: vec![],
            issuer: String::new(),
            show_reset_button: false,
        }
    }

    #[tokio::test]
    async fn proxy_end_to_end_preserves_query_headers_method_and_body() {
        // 1. A fake target that records the raw request.
        let (target_ready_tx, target_ready_rx) = tokio::sync::oneshot::channel();
        let target_server = tokio::spawn(capture_one_raw_request(target_ready_tx));
        let target_port = target_ready_rx.await.unwrap();

        // 2. A pure proxy service (is_mocked=false: straight to do_proxy, no rule evaluated).
        let data_dir = temp_dir_for_intercept_test();
        let store = MockStore::new(data_dir.join("mock-config.yaml")).unwrap();
        store
            .replace(MockConfig {
                services: vec![Service {
                    tables: Default::default(),
                    collections: Vec::new(),
                    name: "upstream".into(),
                    listen_path: "".into(),
                    real_target_url: format!("http://127.0.0.1:{target_port}"),
                    is_mocked: false,
                    rewrite_directory_urls: false,
                    group_name: None,
                    wsdl_mode: WsdlMode::default(),
                    fake_data_locale: None,
                    clock: None,
                    rules: vec![],
                    automatic: None,
                }],
                groups: vec![],
            })
            .await
            .unwrap();
        store.flush().await;

        // 3. The production router on a real port.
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
            auth_config: disabled_auth_config(),
            keycloak: None,
            api_tokens: Default::default(),
            script_engine: ScriptEngine::new(),
            ping_cache: crate::server::ping::PingCache::new(),
            observation: crate::server::observation::ObservationState::new(),
            #[cfg(feature = "messaging-kafka")]
            messaging,
            #[cfg(feature = "tcp-mock")]
            tcp_runtime,
        };
        let request_log_handle = state.request_log.clone();
        let app = crate::server::build_router(state, &data_dir);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server_port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        // 4. A POST with query parameters, a custom header and a body, sent to Mimicway (not to the target).
        let client = reqwest::Client::new();
        let resp = client
            .post(format!(
                "http://127.0.0.1:{server_port}/upstream/foo/bar?a=1&b=two"
            ))
            .header("x-custom-header", "custom-value")
            .body("payload-body")
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success() || resp.status().as_u16() == 200);

        let raw = target_server.await.unwrap();
        let request_line = raw.lines().next().unwrap_or("");
        assert!(
            request_line.starts_with("POST "),
            "HTTP method not preserved: {request_line}"
        );
        assert!(
            request_line.contains("/foo/bar?a=1&b=two"),
            "query parameters or path lost in the proxied request: {request_line}"
        );
        assert!(
            raw.to_lowercase().contains("x-custom-header: custom-value"),
            "custom header missing from the proxied request:\n{raw}"
        );
        assert!(
            raw.contains("payload-body"),
            "request body missing from the proxied request:\n{raw}"
        );

        // Service-level proxy: streamed without buffering, so no details are kept for the rule tester.
        let logged = request_log_handle.recent(1);
        assert_eq!(logged.len(), 1);
        assert!(logged[0].captured.is_none());

        std::fs::remove_dir_all(&data_dir).ok();
    }

    #[tokio::test]
    async fn rule_level_proxy_action_preserves_query_headers_method_and_body() {
        // The same check through the other proxy path: a mocked service whose rule says proxy, which relays the request
        // with the body it already read to match the rules. The target must see no difference.
        let (target_ready_tx, target_ready_rx) = tokio::sync::oneshot::channel();
        let target_server = tokio::spawn(capture_one_raw_request(target_ready_tx));
        let target_port = target_ready_rx.await.unwrap();

        let data_dir = temp_dir_for_intercept_test();
        let store = MockStore::new(data_dir.join("mock-config.yaml")).unwrap();
        store
            .replace(MockConfig {
                services: vec![Service {
                    tables: Default::default(),
                    collections: Vec::new(),
                    name: "upstream2".into(),
                    listen_path: "".into(),
                    real_target_url: format!("http://127.0.0.1:{target_port}"),
                    is_mocked: true,
                    rewrite_directory_urls: false,
                    group_name: None,
                    wsdl_mode: WsdlMode::default(),
                    fake_data_locale: None,
                    clock: None,
                    rules: vec![Rule {
                        state: None,
                        name: "proxy-rule".into(),
                        method: "POST".into(),
                        sub_path: None,
                        action: RuleAction::Proxy,
                        script: None,
                        response_mode: None,
                        conditions: ConditionGroup::default(),
                        response: MockResponse {
                            status: 200,
                            headers: vec![],
                            body: vec![],
                            chaos: None,
                            events: None,
                            file: None,
                            callbacks: Vec::new(),
                        },
                        automatic: None,
                        scenarios: Vec::new(),
                    }],
                    automatic: None,
                }],
                groups: vec![],
            })
            .await
            .unwrap();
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
            auth_config: disabled_auth_config(),
            keycloak: None,
            api_tokens: Default::default(),
            script_engine: ScriptEngine::new(),
            ping_cache: crate::server::ping::PingCache::new(),
            observation: crate::server::observation::ObservationState::new(),
            #[cfg(feature = "messaging-kafka")]
            messaging,
            #[cfg(feature = "tcp-mock")]
            tcp_runtime,
        };
        let request_log_handle = state.request_log.clone();
        let app = crate::server::build_router(state, &data_dir);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server_port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = reqwest::Client::new();
        let resp = client
            .post(format!(
                "http://127.0.0.1:{server_port}/upstream2/foo/bar?a=1&b=two"
            ))
            .header("x-custom-header", "custom-value")
            .body("payload-body")
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success() || resp.status().as_u16() == 200);

        let raw = target_server.await.unwrap();
        let request_line = raw.lines().next().unwrap_or("");
        assert!(
            request_line.starts_with("POST "),
            "HTTP method not preserved (rule-level proxy): {request_line}"
        );
        assert!(
            request_line.contains("/foo/bar?a=1&b=two"),
            "query params/chemin non preserves (rule-level proxy): {request_line}"
        );
        assert!(
            raw.to_lowercase().contains("x-custom-header: custom-value"),
            "custom header missing (rule-level proxy):\n{raw}"
        );
        assert!(
            raw.contains("payload-body"),
            "request body missing (rule-level proxy):\n{raw}"
        );

        // Rule-level proxy: the request was buffered to evaluate the rules, so its details are kept, unlike the
        // service-level proxy above.
        let logged = request_log_handle.recent(1);
        assert_eq!(logged.len(), 1);
        let captured = logged[0]
            .captured
            .as_ref()
            .expect("a rule-level proxy keeps the request details");
        assert_eq!(captured.query_params.get("a").unwrap(), "1");
        assert_eq!(
            captured.headers.get("x-custom-header").unwrap(),
            "custom-value"
        );
        assert_eq!(captured.body, "payload-body");

        std::fs::remove_dir_all(&data_dir).ok();
    }

    #[tokio::test]
    async fn mock_response_captures_request_detail_in_log() {
        // The mock path keeps the request details for the rule tester too.
        let data_dir = temp_dir_for_intercept_test();
        let store = MockStore::new(data_dir.join("mock-config.yaml")).unwrap();
        store
            .replace(MockConfig {
                services: vec![Service {
                    tables: Default::default(),
                    collections: Vec::new(),
                    name: "mocksvc".into(),
                    listen_path: "/{id}/*".into(),
                    real_target_url: "http://unused.invalid".into(),
                    is_mocked: true,
                    rewrite_directory_urls: false,
                    group_name: None,
                    wsdl_mode: WsdlMode::default(),
                    fake_data_locale: None,
                    clock: None,
                    rules: vec![Rule {
                        state: None,
                        name: "mock-rule".into(),
                        method: "GET".into(),
                        sub_path: None,
                        action: RuleAction::Mock,
                        script: None,
                        response_mode: None,
                        conditions: ConditionGroup::default(),
                        response: MockResponse {
                            status: 200,
                            headers: vec![],
                            body: vec![BodyFragment::Literal { value: "ok".into() }],
                            chaos: None,
                            events: None,
                            file: None,
                            callbacks: Vec::new(),
                        },
                        automatic: None,
                        scenarios: Vec::new(),
                    }],
                    automatic: None,
                }],
                groups: vec![],
            })
            .await
            .unwrap();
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
            auth_config: disabled_auth_config(),
            keycloak: None,
            api_tokens: Default::default(),
            script_engine: ScriptEngine::new(),
            ping_cache: crate::server::ping::PingCache::new(),
            observation: crate::server::observation::ObservationState::new(),
            #[cfg(feature = "messaging-kafka")]
            messaging,
            #[cfg(feature = "tcp-mock")]
            tcp_runtime,
        };
        let request_log_handle = state.request_log.clone();
        let app = crate::server::build_router(state, &data_dir);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server_port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = reqwest::Client::new();
        let resp = client
            .get(format!(
                "http://127.0.0.1:{server_port}/mocksvc/42/rest?foo=bar"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);

        let logged = request_log_handle.recent(1);
        assert_eq!(logged.len(), 1);
        assert_eq!(logged[0].mode, "mock");
        let captured = logged[0]
            .captured
            .as_ref()
            .expect("a mocked request keeps its details");
        assert_eq!(captured.path_params.get("id").unwrap(), "42");
        assert_eq!(captured.query_params.get("foo").unwrap(), "bar");
        assert!(!captured.body_truncated);

        std::fs::remove_dir_all(&data_dir).ok();
    }

    // --- Purely mocked services (no real_target_url). One helper starts the production router for a given
    // configuration, since the three cases below only differ by it.
    async fn spawn_test_server(
        config: MockConfig,
    ) -> (
        u16,
        crate::server::request_log::RequestLog,
        std::path::PathBuf,
    ) {
        let data_dir = temp_dir_for_intercept_test();
        crate::server::test_support::assert_consistent(&config);
        let store = MockStore::new(data_dir.join("mock-config.yaml")).unwrap();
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
            auth_config: disabled_auth_config(),
            keycloak: None,
            api_tokens: Default::default(),
            script_engine: ScriptEngine::new(),
            ping_cache: crate::server::ping::PingCache::new(),
            observation: crate::server::observation::ObservationState::new(),
            #[cfg(feature = "messaging-kafka")]
            messaging,
            #[cfg(feature = "tcp-mock")]
            tcp_runtime,
        };
        let request_log_handle = state.request_log.clone();
        let app = crate::server::build_router(state, &data_dir);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server_port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (server_port, request_log_handle, data_dir)
    }

    fn purely_mocked_service(rules: Vec<Rule>) -> Service {
        Service {
            tables: Default::default(),
            collections: Vec::new(),
            name: "nocible".into(),
            listen_path: "".into(),
            real_target_url: "".into(),
            is_mocked: true,
            rewrite_directory_urls: false,
            group_name: None,
            wsdl_mode: WsdlMode::default(),
            fake_data_locale: None,
            clock: None,
            rules,
            automatic: None,
        }
    }

    #[tokio::test]
    async fn no_rule_match_message_mentions_purely_mocked_when_target_empty() {
        // A POST-only rule, so that a GET reaches the "no rule matches" path.
        let rule = Rule {
            state: None,
            name: "post-only".into(),
            method: "POST".into(),
            sub_path: None,
            action: RuleAction::Mock,
            script: None,
            response_mode: None,
            conditions: ConditionGroup::default(),
            response: MockResponse {
                status: 200,
                headers: vec![],
                body: vec![],
                chaos: None,
                events: None,
                file: None,
                callbacks: Vec::new(),
            },
            automatic: None,
            scenarios: Vec::new(),
        };
        let (port, request_log_handle, data_dir) = spawn_test_server(MockConfig {
            services: vec![purely_mocked_service(vec![rule])],
            groups: vec![],
        })
        .await;

        let resp = reqwest::Client::new()
            .get(format!("http://127.0.0.1:{port}/nocible/anything"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 404);
        let body = resp.text().await.unwrap();
        assert!(
            body.contains("purely mocked"),
            "the message must say there is no target, got: {body}"
        );

        let logged = request_log_handle.recent(1);
        assert_eq!(logged[0].mode, "no-rule");

        std::fs::remove_dir_all(&data_dir).ok();
    }

    #[tokio::test]
    async fn a_header_template_gives_each_call_its_host_path_and_counter() {
        let rule = Rule {
            state: None,
            name: "trigger".into(),
            method: "POST".into(),
            sub_path: Some("/job/{job}/build".into()),
            action: RuleAction::Mock,
            script: None,
            response_mode: None,
            conditions: ConditionGroup::default(),
            response: MockResponse {
                status: 201,
                headers: vec![
                    HeaderEntry {
                        name: "Location".into(),
                        value: "http://{{header.host}}/jenkins/queue/item/{{path.job}}-{{seq}}/"
                            .into(),
                    },
                    // Not a valid header value once rendered: left out, the response still goes.
                    HeaderEntry {
                        name: "X-Echo".into(),
                        value: "{{body./note}}".into(),
                    },
                    HeaderEntry {
                        name: "X-Author".into(),
                        value: "Zoé, {{path.job}}".into(),
                    },
                ],
                body: vec![],
                chaos: None,
                events: None,
                file: None,
                callbacks: Vec::new(),
            },
            automatic: None,
            scenarios: Vec::new(),
        };
        let (port, _log, data_dir) = spawn_test_server(MockConfig {
            services: vec![purely_mocked_service(vec![rule])],
            groups: vec![],
        })
        .await;

        let client = reqwest::Client::new();
        let mut locations = Vec::new();
        for job in ["billing", "orders"] {
            let resp = client
                .post(format!("http://127.0.0.1:{port}/nocible/job/{job}/build"))
                .body(r#"{"note":"two\nlines"}"#)
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status().as_u16(), 201);
            assert!(resp.headers().get("x-echo").is_none());
            let author = resp.headers()["x-author"].as_bytes();
            assert_eq!(author, format!("Zoé, {job}").as_bytes());
            locations.push(resp.headers()["location"].to_str().unwrap().to_string());
        }
        assert_eq!(
            locations,
            vec![
                format!("http://127.0.0.1:{port}/jenkins/queue/item/billing-0/"),
                format!("http://127.0.0.1:{port}/jenkins/queue/item/orders-1/"),
            ]
        );
        std::fs::remove_dir_all(&data_dir).ok();
    }

    #[tokio::test]
    async fn no_rule_match_message_is_generic_when_target_configured() {
        let rule = Rule {
            state: None,
            name: "post-only".into(),
            method: "POST".into(),
            sub_path: None,
            action: RuleAction::Mock,
            script: None,
            response_mode: None,
            conditions: ConditionGroup::default(),
            response: MockResponse {
                status: 200,
                headers: vec![],
                body: vec![],
                chaos: None,
                events: None,
                file: None,
                callbacks: Vec::new(),
            },
            automatic: None,
            scenarios: Vec::new(),
        };
        let mut service = purely_mocked_service(vec![rule]);
        service.name = "avecible".into();
        service.real_target_url = "http://unused.invalid".into();
        let (port, _log, data_dir) = spawn_test_server(MockConfig {
            services: vec![service],
            groups: vec![],
        })
        .await;

        let resp = reqwest::Client::new()
            .get(format!("http://127.0.0.1:{port}/avecible/anything"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 404);
        let body = resp.text().await.unwrap();
        assert!(
            !body.contains("purely mocked"),
            "a service with a target must not get the purely mocked message, got: {body}"
        );

        std::fs::remove_dir_all(&data_dir).ok();
    }

    #[tokio::test]
    async fn service_level_proxy_with_empty_target_returns_clear_error() {
        // Saving refuses a pure proxy without a target, but a YAML file edited by hand can hold one: the runtime guard of
        // do_proxy is the last line of defense.
        let mut service = purely_mocked_service(vec![]);
        service.is_mocked = false;
        let (port, request_log_handle, data_dir) = spawn_test_server(MockConfig {
            services: vec![service],
            groups: vec![],
        })
        .await;

        let resp = reqwest::Client::new()
            .get(format!("http://127.0.0.1:{port}/nocible/anything"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 502);
        let body = resp.text().await.unwrap();
        assert!(body.contains("purely mocked") && body.contains("cannot be forwarded"));

        let logged = request_log_handle.recent(1);
        assert_eq!(logged[0].mode, "proxy");
        assert_eq!(logged[0].status, 502);

        std::fs::remove_dir_all(&data_dir).ok();
    }

    #[tokio::test]
    async fn rule_level_proxy_action_with_empty_target_returns_clear_error() {
        // A service made purely mocked later can still hold a proxy rule (saving only warns): if it matches, the request
        // must never reach a proxy call to an empty URL.
        let rule = Rule {
            state: None,
            name: "stale-proxy-rule".into(),
            method: "GET".into(),
            sub_path: None,
            action: RuleAction::Proxy,
            script: None,
            response_mode: None,
            conditions: ConditionGroup::default(),
            response: MockResponse {
                status: 200,
                headers: vec![],
                body: vec![],
                chaos: None,
                events: None,
                file: None,
                callbacks: Vec::new(),
            },
            automatic: None,
            scenarios: Vec::new(),
        };
        let (port, _log, data_dir) = spawn_test_server(MockConfig {
            services: vec![purely_mocked_service(vec![rule])],
            groups: vec![],
        })
        .await;

        let resp = reqwest::Client::new()
            .get(format!("http://127.0.0.1:{port}/nocible/anything"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 502);

        std::fs::remove_dir_all(&data_dir).ok();
    }

    // --- Repeating response items per request item (parse_json/to_json/parse_xml_items/xml_element), end to end, for
    // 2, 1 and 0 items, in JSON and in SOAP. The scripts are the ones of docs/en/rhai-scripts.md, so that copying the
    // documented example gives the documented result.
    fn json_repetition_rule() -> Rule {
        Rule {
            state: None,
            name: "calcul-devis".into(),
            method: "POST".into(),
            sub_path: None,
            action: RuleAction::Mock,
            script: Some(
                r#"
                    let req = parse_json(request.body);
                    let lines = req.lines;
                    let out = [];
                    for line in lines {
                        let unit_price = seeded_int(line.sku, 10, 500);
                        out.push(#{
                            sku: line.sku,
                            qty: line.qty,
                            unitPrice: unit_price,
                            lineTotal: unit_price * line.qty
                        });
                    }
                    #{
                        count: out.len(),
                        lines_json: to_json(out)
                    }
                "#
                .into(),
            ),
            response_mode: None,
            conditions: ConditionGroup::default(),
            response: MockResponse {
                status: 200,
                headers: vec![HeaderEntry {
                    name: "Content-Type".into(),
                    value: "application/json".into(),
                }],
                body: vec![BodyFragment::Template {
                    template: r#"{"count":{{script.count}},"lines":{{script.lines_json}}}"#.into(),
                }],
                chaos: None,
                events: None,
                file: None,
                callbacks: Vec::new(),
            },
            automatic: None,
            scenarios: Vec::new(),
        }
    }

    #[tokio::test]
    async fn json_repetition_pattern_builds_one_response_item_per_request_item() {
        let mut service = purely_mocked_service(vec![json_repetition_rule()]);
        service.name = "devis".into();
        let (port, _log, data_dir) = spawn_test_server(MockConfig {
            services: vec![service],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}/devis/calcul");

        // 2 items: two lines, each built from the item at the same position.
        let resp = client
            .post(&url)
            .json(&serde_json::json!({"lines": [
                {"sku": "REF-001", "qty": 3},
                {"sku": "REF-002", "qty": 1},
            ]}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["count"], 2);
        let lines = body["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["sku"], "REF-001");
        assert_eq!(lines[0]["qty"], 3);
        assert_eq!(lines[1]["sku"], "REF-002");
        assert_eq!(lines[1]["qty"], 1);
        // The same SKU always gives the same unitPrice (seeded_int), checked again below with REF-001 alone.
        let ref001_price = lines[0]["unitPrice"].as_i64().unwrap();
        assert_eq!(lines[0]["lineTotal"], ref001_price * 3);

        // 1 item, the same SKU as above: the same unitPrice.
        let resp = client
            .post(&url)
            .json(&serde_json::json!({"lines": [{"sku": "REF-001", "qty": 9}]}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["count"], 1);
        let lines = body["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["unitPrice"].as_i64().unwrap(), ref001_price);
        assert_eq!(lines[0]["lineTotal"], ref001_price * 9);

        // 0 items: an empty array in the response, no error.
        let resp = client
            .post(&url)
            .json(&serde_json::json!({"lines": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["count"], 0);
        assert!(body["lines"].as_array().unwrap().is_empty());

        std::fs::remove_dir_all(&data_dir).ok();
    }

    fn xml_repetition_rule() -> Rule {
        Rule {
state: None,
            name: "calcul-totaux".into(),
            method: "POST".into(),
            sub_path: None,
            action: RuleAction::Mock,
            script: Some(
                r#"
                    let articles = parse_xml_items(request.body, "Envelope/Body/GetOrderTotalsRequest/articles/article");
                    let out = "";
                    for a in articles {
                        let unit_price = seeded_int(a.sku, 10, 500);
                        let qty = parse_int(a.qty);
                        out += xml_element("article", #{
                            sku: a.sku,
                            qty: a.qty,
                            unitPrice: unit_price,
                            lineTotal: unit_price * qty
                        });
                    }
                    #{
                        count: articles.len(),
                        articles_xml: out
                    }
                "#
                .into(),
            ),
            response_mode: None,
            conditions: ConditionGroup::default(),
            response: MockResponse {
                status: 200,
                headers: vec![HeaderEntry { name: "Content-Type".into(), value: "text/xml".into() }],
                body: vec![BodyFragment::Template {
                    template: r#"<?xml version="1.0"?><soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"><soap:Body><GetOrderTotalsResponse><count>{{script.count}}</count><articles>{{script.articles_xml}}</articles></GetOrderTotalsResponse></soap:Body></soap:Envelope>"#.into(),
                }],
                chaos: None,
                events: None,
                file: None,
                callbacks: Vec::new(),
            },
            automatic: None, scenarios: Vec::new(),
        }
    }

    fn soap_request(articles_xml: &str) -> String {
        format!(
            r#"<?xml version="1.0"?><soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"><soap:Body><GetOrderTotalsRequest><articles>{articles_xml}</articles></GetOrderTotalsRequest></soap:Body></soap:Envelope>"#
        )
    }

    #[tokio::test]
    async fn xml_repetition_pattern_builds_one_response_item_per_request_item() {
        let mut service = purely_mocked_service(vec![xml_repetition_rule()]);
        service.name = "commande-soap".into();
        let (port, _log, data_dir) = spawn_test_server(MockConfig {
            services: vec![service],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}/commande-soap/totaux");

        // 2 items
        let body_xml = soap_request(
            "<article><sku>REF-001</sku><qty>3</qty></article><article><sku>REF-002</sku><qty>1</qty></article>",
        );
        let resp = client
            .post(&url)
            .header("Content-Type", "text/xml")
            .body(body_xml)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let text = resp.text().await.unwrap();
        assert_eq!(text.matches("<article>").count(), 2);
        assert!(text.contains("<count>2</count>"));
        assert!(text.contains("<sku>REF-001</sku>"));
        assert!(text.contains("<sku>REF-002</sku>"));
        // lineTotal = unitPrice * qty; REF-001 has qty=3: read unitPrice to check it.
        let unit_price_pos = text.find("<sku>REF-001</sku>").unwrap();
        let after = &text[unit_price_pos..];
        let up_start = after.find("<unitPrice>").unwrap() + "<unitPrice>".len();
        let up_end = after.find("</unitPrice>").unwrap();
        let ref001_price: i64 = after[up_start..up_end].parse().unwrap();
        assert!(text.contains(&format!("<lineTotal>{}</lineTotal>", ref001_price * 3)));

        // 1 item, the same SKU REF-001: the same unitPrice (seeded_int).
        let body_xml = soap_request("<article><sku>REF-001</sku><qty>9</qty></article>");
        let resp = client
            .post(&url)
            .header("Content-Type", "text/xml")
            .body(body_xml)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let text = resp.text().await.unwrap();
        assert_eq!(text.matches("<article>").count(), 1);
        assert!(text.contains("<count>1</count>"));
        assert!(text.contains(&format!("<unitPrice>{ref001_price}</unitPrice>")));
        assert!(text.contains(&format!("<lineTotal>{}</lineTotal>", ref001_price * 9)));

        // 0 items: an empty <articles></articles>, no error.
        let body_xml = soap_request("");
        let resp = client
            .post(&url)
            .header("Content-Type", "text/xml")
            .body(body_xml)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let text = resp.text().await.unwrap();
        assert!(text.contains("<count>0</count>"));
        assert!(text.contains("<articles></articles>"));

        std::fs::remove_dir_all(&data_dir).ok();
    }

    // --- A lookup table keyed by a path parameter, with an XML response: the documented script (a `#{...}` map,
    // `.contains(key)`, `mapping[key]`, an if/else fallback) works end to end, fallback included, so copying the
    // example from docs/en/rhai-scripts.md works.
    fn service_lookup_rule() -> Rule {
        Rule {
state: None,
            name: "lookup-service".into(),
            method: "GET".into(),
            sub_path: Some("/lookup/{name}".into()),
            action: RuleAction::Mock,
            script: Some(
                r#"
                    let mapping = #{
                        "billing": "svc-billing-042",
                        "orders": "svc-orders-017"
                    };
                    let name = request.path.name;
                    if mapping.contains(name) {
                        #{ id: mapping[name], found: "true" }
                    } else {
                        #{ id: "unknown", found: "false" }
                    }
                "#
                .into(),
            ),
            response_mode: None,
            conditions: ConditionGroup::default(),
            response: MockResponse {
                status: 200,
                headers: vec![HeaderEntry { name: "Content-Type".into(), value: "text/xml".into() }],
                body: vec![BodyFragment::Template {
                    template: r#"<?xml version="1.0"?><serviceLookup><name>{{path.name}}</name><id>{{script.id}}</id><found>{{script.found}}</found></serviceLookup>"#.into(),
                }],
                chaos: None,
                events: None,
                file: None,
                callbacks: Vec::new(),
            },
            automatic: None, scenarios: Vec::new(),
        }
    }

    #[tokio::test]
    async fn map_lookup_by_path_param_returns_correct_target_and_falls_back_for_unknown_key() {
        let mut service = purely_mocked_service(vec![service_lookup_rule()]);
        service.name = "annuaire".into();
        let (port, _log, data_dir) = spawn_test_server(MockConfig {
            services: vec![service],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();

        // A key of the table: found.
        let resp = client
            .get(format!("http://127.0.0.1:{port}/annuaire/lookup/billing"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let text = resp.text().await.unwrap();
        assert!(text.contains("<name>billing</name>"));
        assert!(text.contains("<id>svc-billing-042</id>"));
        assert!(text.contains("<found>true</found>"));

        // A key missing from the table: the else branch answers, which a script calling a missing function never reached.
        let resp = client
            .get(format!(
                "http://127.0.0.1:{port}/annuaire/lookup/nonexistent"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let text = resp.text().await.unwrap();
        assert!(text.contains("<name>nonexistent</name>"));
        assert!(text.contains("<id>unknown</id>"));
        assert!(text.contains("<found>false</found>"));

        std::fs::remove_dir_all(&data_dir).ok();
    }

    // --- An XPath condition on a SOAP body with namespaces, and a value copied from the request into the response:
    // "Envelope/Body/recherche" (no namespace prefix, see MatchEngine::local_name_ref) picks the right operation even with
    // an empty <Header></Header> written in full before <Body> (see MatchEngine::walk_xml), and the extraction script
    // (parse_xml_items) copies the request's Siret into the response.
    fn soap_condition_rules() -> Vec<Rule> {
        vec![
            Rule {
state: None,
                name: "operation-recherche".into(),
                method: "POST".into(),
                sub_path: None,
                action: RuleAction::Mock,
                script: Some(
                    r#"
                        let items = parse_xml_items(request.body, "Envelope/Body/recherche");
                        let siret = if items.len() > 0 { items[0].Siret } else { "" };
                        #{ siret: siret }
                    "#
                    .into(),
                ),
                response_mode: None,
                conditions: ConditionGroup {
                    all_of: vec![Condition {
                        source: ConditionSource::XPath("Envelope/Body/recherche".into()),
                        operator: Operator::Exists,
                    }],
                    any_of: vec![],
                },
                response: MockResponse {
                    status: 200,
                    headers: vec![HeaderEntry { name: "Content-Type".into(), value: "text/xml".into() }],
                    body: vec![BodyFragment::Template {
                        template: r#"<?xml version="1.0"?><rechercheResponse><siret>{{script.siret}}</siret></rechercheResponse>"#.into(),
                    }],
                    chaos: None,
                    events: None,
                    file: None,
                    callbacks: Vec::new(),
                },
                automatic: None, scenarios: Vec::new(),
            },
            Rule {
state: None,
                name: "operation-mode".into(),
                method: "POST".into(),
                sub_path: None,
                action: RuleAction::Mock,
                script: None,
                response_mode: None,
                conditions: ConditionGroup {
                    all_of: vec![Condition {
                        source: ConditionSource::XPath("Envelope/Body/mode".into()),
                        operator: Operator::Exists,
                    }],
                    any_of: vec![],
                },
                response: MockResponse {
                    status: 200,
                    headers: vec![HeaderEntry { name: "Content-Type".into(), value: "text/xml".into() }],
                    body: vec![BodyFragment::Template {
                        template: r#"<?xml version="1.0"?><modeResponse><ok>true</ok></modeResponse>"#.into(),
                    }],
                    chaos: None,
                    events: None,
                    file: None,
                    callbacks: Vec::new(),
                },
                automatic: None, scenarios: Vec::new(),
            },
        ]
    }

    #[tokio::test]
    async fn soap_xpath_condition_routes_by_operation_and_extracts_value_into_response() {
        let mut service = purely_mocked_service(soap_condition_rules());
        service.name = "annuaire-soap".into();
        let (port, _log, data_dir) = spawn_test_server(MockConfig {
            services: vec![service],
            groups: vec![],
        })
        .await;
        let client = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}/annuaire-soap/service");

        // The "recherche" operation with a full Header before Body: the condition matches and the Siret comes back as is.
        let body_recherche = r#"<SOAP:Envelope><SOAP-ENV:Header></SOAP-ENV:Header><SOAP-ENV:Body><ns3:recherche><ns3:Nom>Test</ns3:Nom><ns3:Siret>12345678901234</ns3:Siret></ns3:recherche></SOAP-ENV:Body></SOAP:Envelope>"#;
        let resp = client
            .post(&url)
            .header("Content-Type", "text/xml")
            .body(body_recherche)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let text = resp.text().await.unwrap();
        assert!(
            text.contains("<siret>12345678901234</siret>"),
            "the request's Siret must come back in the response, got: {text}"
        );

        // The "mode" operation, same envelope: the "recherche" rule does not match, "mode" answers instead.
        let body_mode = r#"<SOAP:Envelope><SOAP-ENV:Header></SOAP-ENV:Header><SOAP-ENV:Body><ns3:mode><ns3:Valeur>test</ns3:Valeur></ns3:mode></SOAP-ENV:Body></SOAP:Envelope>"#;
        let resp = client
            .post(&url)
            .header("Content-Type", "text/xml")
            .body(body_mode)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let text = resp.text().await.unwrap();
        assert!(text.contains("<modeResponse>"));
        assert!(!text.contains("<siret>"));

        std::fs::remove_dir_all(&data_dir).ok();
    }

    #[tokio::test]
    async fn dot_segments_never_reach_the_proxied_backend() {
        use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let backend = axum::Router::new().fallback(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            async { "backend" }
        });
        let backend_url = serve(backend).await;
        let service: Service = serde_json::from_value(serde_json::json!({
            "name": "svc", "listen_path": "", "real_target_url": format!("{backend_url}/base/"),
            "is_mocked": false, "rewrite_directory_urls": false, "group_name": null,
            "wsdl_mode": "auto", "rules": []
        }))
        .unwrap();
        let data_dir = temp_data_dir("dot-segments");
        let config = crate::models::MockConfig {
            services: vec![service],
            groups: vec![],
        };
        let state = test_state(&data_dir, config, auth_disabled()).await;
        let root = serve(crate::server::build_router(state, &data_dir)).await;
        let addr = root.trim_start_matches("http://").to_string();

        // Raw requests: an HTTP client library would resolve the dot segments before sending.
        for path in ["/svc/../admin", "/svc/%2e%2e/%2E%2E/admin", "/svc/./x"] {
            let mut stream = tokio::net::TcpStream::connect(&addr).await.unwrap();
            let request =
                format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).await.unwrap();
            assert!(response.starts_with("HTTP/1.1 400"), "{path}: {response}");
        }
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        let ok = reqwest::get(format!("{root}/svc/orders")).await.unwrap();
        assert_eq!(ok.text().await.unwrap(), "backend");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    /// A target saved without a host (`http:`, `http:/`, before saving refused one) let the path of a request name the
    /// host: `/open//127.0.0.1:<port>/x` reached `http://127.0.0.1:<port>/x`. The relay refuses it; a target that names
    /// its host still receives a path that starts with `//` as written.
    #[tokio::test]
    async fn a_target_without_a_host_never_lets_the_caller_choose_where_the_relay_goes() {
        use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};
        use std::sync::Mutex;

        let seen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let record = seen.clone();
        let backend = axum::Router::new().fallback(move |uri: axum::http::Uri| {
            record.lock().unwrap().push(uri.to_string());
            async { "backend" }
        });
        let backend_url = serve(backend).await;
        let backend_addr = backend_url.trim_start_matches("http://").to_string();
        let proxy = |name: &str, target: &str| -> Service {
            serde_json::from_value(serde_json::json!({
                "name": name, "listen_path": "", "real_target_url": target,
                "is_mocked": false, "rewrite_directory_urls": false, "group_name": null,
                "wsdl_mode": "auto", "rules": []
            }))
            .unwrap()
        };
        let data_dir = temp_data_dir("target-without-host");
        let config = crate::models::MockConfig {
            services: vec![
                proxy("open", "http:"),
                proxy("slash", "http:/"),
                proxy("named", &format!("{backend_url}/base/")),
            ],
            groups: vec![],
        };
        let state = test_state(&data_dir, config, auth_disabled()).await;
        let request_log = state.request_log.clone();
        let root = serve(crate::server::build_router(state, &data_dir)).await;

        for name in ["open", "slash"] {
            let resp = reqwest::get(format!("{root}/{name}//{backend_addr}/x"))
                .await
                .unwrap();
            assert_eq!(resp.status().as_u16(), 502, "{name}");
            assert!(
                resp.text().await.unwrap().contains("names no host"),
                "{name}"
            );
            assert_eq!(request_log.recent(1)[0].status, 502, "{name}");
        }
        assert!(
            seen.lock().unwrap().is_empty(),
            "{:?}",
            seen.lock().unwrap()
        );

        let resp = reqwest::get(format!("{root}/named//a/b")).await.unwrap();
        assert_eq!(resp.text().await.unwrap(), "backend");
        assert_eq!(*seen.lock().unwrap(), ["/base//a/b"]);
    }

    /// A target saved in a scheme the relay does not speak, before saving refused one, answers a 502 that names the
    /// scheme, through a service in proxy mode and through a proxy rule alike; the call is logged. A target that names
    /// no host keeps the host's reason, whatever scheme the URL parser reads in it.
    #[tokio::test]
    async fn a_target_in_a_scheme_the_relay_does_not_speak_answers_a_502_that_names_it() {
        use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};

        let proxy = |name: &str, target: &str, rules: serde_json::Value| -> Service {
            serde_json::from_value(serde_json::json!({
                "name": name, "listen_path": "", "real_target_url": target,
                "is_mocked": !rules.as_array().unwrap().is_empty(), "rewrite_directory_urls": false,
                "group_name": null, "wsdl_mode": "auto", "rules": rules
            }))
            .unwrap()
        };
        let rule = serde_json::json!([{
            "name": "relay", "method": "GET", "sub_path": null, "action": "proxy", "script": null,
            "conditions": {"all_of": [], "any_of": []},
            "response": {"status": 200, "headers": [], "body": []}
        }]);
        let data_dir = temp_data_dir("target-scheme");
        let config = crate::models::MockConfig {
            services: vec![
                proxy("ftp", "ftp://svc", serde_json::json!([])),
                proxy("ws", "ws://svc/x", serde_json::json!([])),
                proxy("file", "file://h/x", serde_json::json!([])),
                proxy("foo", "foo://svc", rule),
                proxy("bare", "localhost:8080/x", serde_json::json!([])),
            ],
            groups: vec![],
        };
        let state = test_state(&data_dir, config, auth_disabled()).await;
        let request_log = state.request_log.clone();
        let root = serve(crate::server::build_router(state, &data_dir)).await;

        for (name, scheme) in [
            ("ftp", "ftp"),
            ("ws", "ws"),
            ("file", "file"),
            ("foo", "foo"),
        ] {
            let resp = reqwest::get(format!("{root}/{name}/a")).await.unwrap();
            assert_eq!(resp.status().as_u16(), 502, "{name}");
            let body = resp.text().await.unwrap();
            assert!(
                body.contains(&format!("starts with {scheme}://")),
                "{name}: {body}"
            );
            assert!(!body.contains("names no host"), "{name}: {body}");
            assert_eq!(request_log.recent(1)[0].status, 502, "{name}");
        }
        // The parser reads `localhost` as its scheme; the text names no host, which is what is wrong.
        let resp = reqwest::get(format!("{root}/bare/a")).await.unwrap();
        assert_eq!(resp.status().as_u16(), 502);
        let body = resp.text().await.unwrap();
        assert!(body.contains("names no host"), "{body}");
    }
}
