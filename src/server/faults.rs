//! The failures of a mocked response that a status does not say (`ChaosConfig`): a connection closed at some point, a
//! body sent slowly, and a rule that takes no more than so many calls.
//!
//! | Fault | What the client reads before its transport error |
//! |---|---|
//! | `NoResponse` | nothing |
//! | `AfterHeaders` | the status and the headers |
//! | `MidBody` | the first half of the body, under the length of the whole |
//!
//! An event stream has the same faults, `MidBody` after half of its events (`server::event_stream`).
//!
//! A cut that the client could not tell from the end of the response (`Caller::sees_a_cut`) is no failure: the
//! connection is closed without a response instead, and the request log says `NoResponse`.
use crate::models::{CallLimit, Fault, MockConfig, Service};
use crate::server::limits::StreamBudget;
use crate::server::scenarios::Answering;
use crate::store::{ConfigChange, PIECE, StoredFile};
use axum::body::{Body, Bytes};
use axum::http::{Method, StatusCode, Version};
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::OwnedSemaphorePermit;
use tokio::time::Instant;

/// The longest a slow body takes: a longer one goes as fast as that asks.
const MAX_SLOW_SECONDS: usize = 600;
/// What a slow body may take past the time its rate gives it, when its client reads less quickly.
const LATE: Duration = Duration::from_secs(60);
/// What was written before a cut leaves for the client while the body waits this long.
const FLUSH: Duration = Duration::from_millis(20);

/// Put on a response that is not sent: the connection loop (`limits::serve`) closes the connection in its place.
#[derive(Clone, Copy)]
pub(crate) struct Dropped;

pub(crate) fn dropped() -> Response {
    let mut response = StatusCode::INTERNAL_SERVER_ERROR.into_response();
    response.extensions_mut().insert(Dropped);
    response
}

/// What a response sends.
pub(crate) enum Content {
    Text(Bytes),
    File(StoredFile),
}

impl Content {
    pub(crate) fn length(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::File(file) => file.length(),
        }
    }

    /// The places of `MAX_OPEN_STREAMS` it takes when it is sent slowly: one for each 256 KiB held meanwhile, at least
    /// one, so that all of them hold 64 MiB by default.
    fn places(&self) -> u32 {
        match self {
            Self::Text(text) => 1 + (text.len() >> 18) as u32,
            Self::File(_) => 1,
        }
    }

    async fn part(&self, from: usize, to: usize) -> std::io::Result<Bytes> {
        match self {
            Self::Text(text) => Ok(text.slice(from..to)),
            Self::File(file) => file.read(from, to).await,
        }
    }
}

/// A body on its way: read from a file, cut at some byte, sent at some rate, or several of these.
struct Sending {
    content: Content,
    length: usize,
    sent: usize,
    cut_at: Option<usize>,
    /// In bytes per second.
    rate: Option<usize>,
    started: Instant,
    _place: Option<OwnedSemaphorePermit>,
}

/// What a cut depends on in the request.
#[derive(Clone, Copy)]
pub(crate) struct Caller {
    is_head: bool,
    version: Version,
}

impl Caller {
    pub(crate) fn of(request: &axum::http::request::Parts) -> Self {
        Self {
            is_head: request.method == Method::HEAD,
            version: request.version,
        }
    }

    /// Whether the client can tell a body of `length` bytes cut at `cut_at` from a whole one: a length says that more
    /// was to come, or the chunks of HTTP/1.1 have no end. The length is `None` for a stream.
    pub(crate) fn sees_a_cut(
        self,
        status: StatusCode,
        headers: &[(String, String)],
        cut_at: usize,
        length: Option<usize>,
    ) -> bool {
        let is_length = |name: &str| name.eq_ignore_ascii_case("content-length");
        let of_rule = headers.iter().find(|(name, _)| is_length(name));
        let announced = match of_rule {
            Some((_, value)) => value.trim().parse().ok(),
            None => length.filter(|length| *length > 0),
        };
        let has_body = !self.is_head
            && !status.is_informational()
            && status != StatusCode::NO_CONTENT
            && status != StatusCode::NOT_MODIFIED;
        has_body
            && match announced {
                Some(announced) => announced > cut_at,
                None => self.version >= Version::HTTP_11,
            }
    }
}

/// Where a fault cuts something `length` long.
pub(crate) fn cut_of(fault: Option<Fault>, length: usize) -> Option<usize> {
    match fault {
        Some(Fault::AfterHeaders) => Some(0),
        Some(Fault::MidBody) => Some(length / 2),
        Some(Fault::NoResponse) | None => None,
    }
}

/// The body of a response, and its length when it must be said since the body no longer says it. `None` when there is no
/// place for one more slow body.
pub(crate) fn body(
    content: Content,
    fault: Option<Fault>,
    bytes_per_second: Option<u32>,
    budget: Option<&StreamBudget>,
) -> Option<(Body, Option<usize>)> {
    let length = content.length();
    let content = match length {
        0 => Content::Text(Bytes::new()),
        _ => content,
    };
    let cut_at = cut_of(fault, length);
    let rate = bytes_per_second.filter(|_| length > 0);
    if let Content::Text(text) = &content
        && cut_at.is_none()
        && rate.is_none()
    {
        return Some((Body::from(text.clone()), None));
    }
    let place = match budget.filter(|_| rate.is_some()) {
        Some(budget) => Some(budget.open(content.places())?),
        None => None,
    };
    let rate = rate.map(|rate| rate_of(rate, length));
    let sending = Sending {
        content,
        length,
        sent: 0,
        cut_at,
        rate,
        started: Instant::now(),
        _place: place,
    };
    let stream = futures_util::stream::unfold(sending, |mut sending| async move {
        let end = sending.cut_at.unwrap_or(sending.length);
        if sending.sent >= end {
            sending.cut_at?;
            tokio::time::sleep(FLUSH).await;
            // The next read of the body ends it: the error closes the connection first.
            return Some((
                Err(std::io::Error::other("response cut by its rule")),
                sending,
            ));
        }
        let mut next = match (&sending.content, sending.rate) {
            (Content::Text(_), None) => end,
            _ => end.min(sending.sent + PIECE),
        };
        if let Some(rate) = sending.rate {
            // A client that reads a little now and then would hold its places for hours.
            let whole = Duration::from_secs_f64(end as f64 / rate as f64);
            if sending.started.elapsed() > whole + LATE {
                let late = std::io::Error::other("the client reads too slowly");
                sending.cut_at = Some(sending.sent);
                return Some((Err(late), sending));
            }
            // Ten times a second, or a byte at a time.
            next = next.min(sending.sent + (rate / 10).max(1));
            let due = Duration::from_secs_f64(next as f64 / rate as f64);
            tokio::time::sleep_until(sending.started + due).await;
        }
        // A file that cannot be read to its end closes the connection, as a cut does.
        let part = sending.content.part(sending.sent, next).await;
        sending.sent = next;
        Some((part, sending))
    });
    Some((Body::from_stream(stream), (length > 0).then_some(length)))
}

fn rate_of(asked: u32, length: usize) -> usize {
    (asked as usize).max(length.div_ceil(MAX_SLOW_SECONDS))
}

/// A rule, or one of its scenarios: group, service, rule, scenario.
type Key = (Option<String>, String, String, Option<String>);

struct Window {
    limit: CallLimit,
    since: Instant,
    calls: u32,
}

/// The calls that the rules with a limit took, in memory alone. The time of a limit starts with a call, and with the
/// first one that comes once it is over.
#[derive(Clone, Default)]
pub struct CallLimits(Arc<Mutex<HashMap<Key, Window>>>);

impl CallLimits {
    fn lock(&self) -> MutexGuard<'_, HashMap<Key, Window>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Counts a call; the seconds to wait when the rule takes no more.
    pub(crate) fn refuses(
        &self,
        service: &Service,
        answering: &Answering,
        limit: CallLimit,
        now: Instant,
    ) -> Option<u64> {
        let key = (
            service.group_name.clone(),
            service.name.clone(),
            answering.rule.name.clone(),
            answering.scenario_name().map(str::to_string),
        );
        let lasts = Duration::from_secs(limit.seconds.into());
        let fresh = || Window {
            limit,
            since: now,
            calls: 0,
        };
        let mut all = self.lock();
        let window = all.entry(key).or_insert_with(fresh);
        if window.limit != limit || now - window.since >= lasts {
            *window = fresh();
        }
        if window.calls >= limit.calls {
            let left = lasts.saturating_sub(now - window.since);
            return Some(left.as_secs_f64().ceil().max(1.0) as u64);
        }
        window.calls += 1;
        None
    }

    /// Follows a change of the configuration (`MockStore::on_change`): a rule that is not there any more, or not under
    /// this name, is forgotten.
    pub fn follow(&self, change: &ConfigChange<'_>) {
        let mut all = self.lock();
        let ConfigChange::Edited { after, .. } = change else {
            return all.clear();
        };
        all.retain(|key, _| has(after, key));
    }
}

fn has(config: &MockConfig, (group, service, rule, _): &Key) -> bool {
    let mut services = config.services.iter();
    let service = services.find(|one| one.group_name == *group && one.name == *service);
    service.is_some_and(|service| service.rules.iter().any(|one| one.name == *rule))
}

#[cfg(test)]
mod tests;
