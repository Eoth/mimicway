//! The calls a rule makes once it has answered (webhooks): an API that says "accepted", then calls back later.
//!
//! They are rendered with the request that was answered, like the response, and sent when the body of the response is
//! over: the client has it before the first one arrives. One task sends those of a response, each after its delay and
//! after the one before it, so that they arrive in the order written. Nothing is sent again: what became of each is a
//! line of the request log. They are lost when the server stops, and when their service goes.
//!
//! The address may be one that the request gives (`{{body.callback_url}}`), so anyone who calls the service may choose
//! where Mimicway sends a call: `ProxyClient::call_back` says where it may go, and the management API of any Mimicway
//! refuses a request that bears `MARK` (`is_callback`), whatever the address it came by. A callback that reaches Mimicway may
//! make a rule send others: each carries the marks of the request that was answered and `MARK`, and a request with
//! `MAX_CHAIN` of these marks makes none.
use crate::engine::template::render_template;
use crate::engine::{
    FailureCause, HOP_HEADER, MAX_HOPS, TemplateContext, TemplateRenderer, hop_marks,
    is_hop_by_hop, loggable_url,
};
use crate::models::{Callback, MockResponse, Rule, Service};
use crate::server::AppState;
use crate::server::request_log::max_body_size;
use axum::body::{Body, Bytes, HttpBody};
use axum::http::{HeaderMap, HeaderName, HeaderValue, header};
use axum::response::Response;
use serde::Serialize;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The most callbacks of one response.
pub const MAX_CALLBACKS: usize = 5;
/// The longest delay before one, in milliseconds.
pub const MAX_CALLBACK_DELAY_MS: u64 = 600_000;
/// The most bytes that one holds, its address, its headers and its body together.
const MAX_BYTES: usize = 1024 * 1024;
/// The longest address: the log keeps it, twice, for each of its entries.
const MAX_URL: usize = 8 * 1024;
/// What those that wait may hold together, in KiB; each counts for `LEAST_KIB` at least.
const WAITING_KIB: usize = 32 * 1024;
const LEAST_KIB: usize = 8;
/// What a callback adds to the marks of `HOP_HEADER`.
const MARK: &str = "callback";
const MAX_CHAIN: usize = 3;
/// The last bytes of the response leave just after its body is over.
const AFTER_THE_RESPONSE: Duration = Duration::from_millis(20);
/// The body of the response is given in pieces of this size at most: the server asks for the next one when most of what
/// it has is on its way, so the end of the body tells when a slow client has nearly all of it.
const PIECE: usize = 64 * 1024;

/// The room for the callbacks that wait, shared by every service.
#[derive(Clone)]
pub struct Waiting(Arc<Semaphore>);

impl Default for Waiting {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(WAITING_KIB)))
    }
}

/// What became of a callback, in the request log.
#[derive(Debug, Clone, Serialize)]
pub struct Sent {
    /// Its body, up to `max_body_size()` bytes.
    pub body: String,
    pub body_truncated: bool,
    /// Why no server answered it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// The words of the system, for a failure of the network.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// The address, once rendered, is not one of HTTP or HTTPS.
    BadAddress,
    TooLarge,
    /// `WAITING_KIB` is reached.
    TooMany,
    /// The request it answers came from `MAX_CHAIN` callbacks, one making the next.
    Chain,
    RefusedTarget,
    Unreachable,
    Timeout,
    /// What answered is not HTTP, say.
    Other,
}

struct Call {
    method: String,
    url: String,
    delay: Duration,
    headers: HeaderMap,
    body: String,
    /// Whether it may go to this machine: when its rule says where it goes, or while Mimicway serves this machine only.
    to_loopback: bool,
}

/// The callbacks of a response, rendered, that wait for it to be over.
pub struct Scheduled {
    state: AppState,
    /// Their service (its group, its name) and their rule.
    group: Option<String>,
    service: String,
    rule: String,
    /// Each with why it is not sent, if it is not.
    calls: Vec<(Call, Option<Failure>)>,
    _room: Option<OwnedSemaphorePermit>,
}

/// The callbacks of `answer`, for the request whose headers are `asked`; `None` when it has none.
pub fn render(
    state: &AppState,
    (service, rule): (&Service, &Rule),
    answer: &MockResponse,
    asked: &HeaderMap,
    ctx: &TemplateContext,
) -> Option<Scheduled> {
    if answer.callbacks.is_empty() {
        return None;
    }
    // The marks of the callbacks come first and are never cut: whoever sends a request may fill it with others.
    let (chain, relays): (Vec<&str>, Vec<&str>) = hop_marks(asked).partition(|mark| *mark == MARK);
    let chained = chain.len() >= MAX_CHAIN;
    let marks = chain.into_iter().chain([MARK]).take(MAX_CHAIN);
    let marks: Vec<&str> = marks.chain(relays).take(MAX_HOPS).collect();
    let mark = HeaderValue::from_str(&marks.join(", ")).expect("marks read from a header");
    let mut calls = Vec::with_capacity(answer.callbacks.len());
    let mut held = 0;
    for callback in &answer.callbacks {
        let (call, size) = render_one(callback, &mark, ctx);
        let failure = if chained {
            Some(Failure::Chain)
        } else if size > MAX_BYTES || call.url.len() > MAX_URL {
            Some(Failure::TooLarge)
        } else {
            held += size.div_ceil(1024).max(LEAST_KIB);
            None
        };
        calls.push(match failure {
            None => (call, None),
            Some(_) => (cut(call), failure),
        });
    }
    let held = u32::try_from(held).expect("a few MiB, in KiB");
    let room = Arc::clone(&state.callbacks.0).try_acquire_many_owned(held);
    if room.is_err() {
        let refuse = |(call, failure): (Call, Option<Failure>)| {
            (cut(call), failure.or(Some(Failure::TooMany)))
        };
        calls = calls.into_iter().map(refuse).collect();
    }
    Some(Scheduled {
        state: state.clone(),
        group: service.group_name.clone(),
        service: service.name.clone(),
        rule: rule.name.clone(),
        calls,
        _room: room.ok(),
    })
}

/// Whether a request is a callback, or was relayed from one.
pub fn is_callback(headers: &HeaderMap) -> bool {
    hop_marks(headers).any(|mark| mark == MARK)
}

/// A call that is not sent keeps what the log says of it.
fn cut(mut call: Call) -> Call {
    let end = call.body.floor_char_boundary(max_body_size() + 1);
    call.body.truncate(end);
    call.body.shrink_to_fit();
    call.url.truncate(call.url.floor_char_boundary(MAX_URL));
    call.url.shrink_to_fit();
    call.headers = HeaderMap::new();
    call
}

/// The call and the bytes it holds.
fn render_one(callback: &Callback, mark: &HeaderValue, ctx: &TemplateContext) -> (Call, usize) {
    let url = render_template(&callback.url, ctx).trim().to_string();
    let mut body = render_template(&callback.body, ctx);
    body.shrink_to_fit();
    let rendered = TemplateRenderer::render_headers(&callback.headers, ctx);
    let mut size = url.len() + body.len();
    let mut headers = HeaderMap::new();
    for (name, value) in rendered {
        size += name.len() + value.len();
        // As for the headers of a response, a value that no header can carry is left out.
        let read = (
            HeaderName::from_bytes(name.trim().as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        );
        if let (Ok(name), Ok(value)) = read
            && may_be_written(&name)
        {
            headers.append(name, value);
        }
    }
    let is_json = || serde_json::from_str::<serde::de::IgnoredAny>(&body).is_ok();
    if !headers.contains_key(header::CONTENT_TYPE) && size <= MAX_BYTES && is_json() {
        let json = HeaderValue::from_static("application/json");
        headers.insert(header::CONTENT_TYPE, json);
    }
    headers.insert(HOP_HEADER, mark.clone());
    // The HTTP client says nothing of the length of an empty body, and some servers want it said.
    if body.is_empty() && matches!(callback.method.as_str(), "POST" | "PUT" | "PATCH") {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
    }
    let call = Call {
        method: callback.method.clone(),
        url,
        delay: Duration::from_millis(callback.delay_ms),
        headers,
        body,
        to_loopback: written_origin(callback).is_some()
            || crate::settings::listens_on_this_machine_only(),
    };
    (call, size)
}

/// Whether a callback may say this header: the HTTP client writes those that carry the message itself.
pub(crate) fn may_be_written(name: &HeaderName) -> bool {
    !is_hop_by_hop(name.as_str()) && *name != header::CONTENT_LENGTH && *name != HOP_HEADER
}

/// The scheme, host and port that a callback always calls; `None` when they come from the request.
pub fn written_origin(callback: &Callback) -> Option<String> {
    let written = callback.url.trim();
    let start = written.split("{{").next().unwrap_or_default();
    // What follows the end of the host cannot change it, and what follows anything else could. Any number of slashes may
    // come before the host.
    let ends = |(_, after): (&str, &str)| {
        let after = after.trim_start_matches(['/', '\\']);
        after.contains(['/', '\\', '?', '#'])
    };
    let whole = start == written || start.split_once("://").is_some_and(ends);
    let url = url::Url::parse(start).ok().filter(|_| whole)?;
    (url.has_host() && matches!(url.scheme(), "http" | "https"))
        .then(|| url.origin().ascii_serialization())
}

/// The addresses that the rules of a service always call back.
pub fn written_origins(service: &Service) -> std::collections::BTreeSet<String> {
    let responses = service.rules.iter().flat_map(|rule| {
        let others = rule.scenarios.iter().map(|one| &one.response);
        others.chain([&rule.response])
    });
    responses
        .flat_map(|response| &response.callbacks)
        .filter_map(written_origin)
        .collect()
}

impl Scheduled {
    /// `response`, followed by these calls once its body is over, sent whole or left by the client.
    pub fn after(self, response: Response) -> Response {
        response.map(|body| {
            Body::new(Followed {
                body,
                rest: Bytes::new(),
                next: Some(self),
            })
        })
    }

    async fn send(mut self) {
        tokio::time::sleep(AFTER_THE_RESPONSE).await;
        for (mut call, refused) in std::mem::take(&mut self.calls) {
            let sent = match refused {
                Some(failure) => Err((failure, None)),
                None => {
                    tokio::time::sleep(call.delay).await;
                    if !self.is_still_there().await {
                        return;
                    }
                    self.send_one(&mut call).await
                }
            };
            self.log(call, sent);
        }
    }

    async fn is_still_there(&self) -> bool {
        let config = self.state.store.snapshot().await;
        let mut services = config.services.iter();
        services.any(|one| one.name == self.service && one.group_name == self.group)
    }

    async fn send_one(&self, call: &mut Call) -> Result<u16, (Failure, Option<String>)> {
        let bad = (Failure::BadAddress, None);
        let url = url::Url::parse(&call.url).map_err(|_| bad.clone())?;
        if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
            return Err(bad);
        }
        let method = reqwest::Method::from_bytes(call.method.as_bytes()).unwrap_or_default();
        let headers = std::mem::take(&mut call.headers);
        let body = call.body.clone();
        let answer = self
            .state
            .proxy
            .call_back(method, url, headers, body, call.to_loopback);
        answer
            .await
            .map(|status| status.as_u16())
            .map_err(|(cause, detail)| {
                let failure = match cause {
                    FailureCause::RefusedTarget => return (Failure::RefusedTarget, None),
                    FailureCause::Unreachable => Failure::Unreachable,
                    FailureCause::Timeout => Failure::Timeout,
                    FailureCause::Interrupted | FailureCause::Other => Failure::Other,
                };
                (failure, Some(detail))
            })
    }

    fn log(&self, call: Call, sent: Result<u16, (Failure, Option<String>)>) {
        let target = loggable_url(&call.url);
        tracing::info!(
            service_key = %self.service, rule = %self.rule, method = %call.method, target = ?target,
            status = ?sent.as_ref().ok(), failure = ?sent.as_ref().err(), "callback"
        );
        let end = call.body.floor_char_boundary(max_body_size());
        let (status, failure, detail) = match sent {
            Ok(status) => (status, None, None),
            Err((failure, detail)) => (0, Some(failure), detail),
        };
        let told = Sent {
            body: call.body[..end].to_string(),
            body_truncated: end < call.body.len(),
            failure,
            detail,
        };
        self.state.request_log.log_callback(
            (self.group.as_deref(), &self.service, &self.rule),
            &call.method,
            &target,
            status,
            told,
        );
    }
}

/// The body of a response that callbacks follow.
struct Followed {
    body: Body,
    /// What the body gave past `PIECE`.
    rest: Bytes,
    next: Option<Scheduled>,
}

impl HttpBody for Followed {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, axum::Error>>> {
        if self.rest.is_empty() {
            let frame = std::task::ready!(Pin::new(&mut self.body).poll_frame(cx));
            match frame.map(|frame| frame.map(http_body::Frame::into_data)) {
                Some(Ok(Ok(data))) => self.rest = data,
                Some(Ok(Err(other))) => return Poll::Ready(Some(Ok(other))),
                Some(Err(error)) => return Poll::Ready(Some(Err(error))),
                None => return Poll::Ready(None),
            }
        }
        let size = self.rest.len().min(PIECE);
        let piece = self.rest.split_to(size);
        Poll::Ready(Some(Ok(http_body::Frame::data(piece))))
    }

    fn is_end_stream(&self) -> bool {
        self.rest.is_empty() && self.body.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        let (after, rest) = (self.body.size_hint(), self.rest.len() as u64);
        let mut hint = http_body::SizeHint::new();
        hint.set_lower(after.lower() + rest);
        if let Some(upper) = after.upper() {
            hint.set_upper(upper + rest);
        }
        hint
    }
}

impl Drop for Followed {
    fn drop(&mut self) {
        // No runtime: the server has stopped.
        if let (Some(next), Ok(runtime)) = (self.next.take(), tokio::runtime::Handle::try_current())
        {
            runtime.spawn(next.send());
        }
    }
}

#[cfg(test)]
mod tests;
