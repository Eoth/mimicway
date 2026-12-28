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
use crate::models::{CallLimit, Fault, MockConfig, Service};
use crate::server::limits::StreamBudget;
use crate::server::scenarios::Answering;
use crate::store::{ConfigChange, PIECE, StoredFile};
use axum::body::{Body, Bytes};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::OwnedSemaphorePermit;
use tokio::time::Instant;

/// The longest a slow body takes: a longer one goes as fast as that asks.
const MAX_SLOW_SECONDS: usize = 600;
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
    fn length(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::File(file) => file.length(),
        }
    }

    /// The places of `MAX_OPEN_STREAMS` it takes when it is sent slowly: one for each MiB held meanwhile, at least one.
    fn places(&self) -> u32 {
        match self {
            Self::Text(text) => 1 + (text.len() >> 20) as u32,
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
    let cut_at = match fault {
        Some(Fault::AfterHeaders) => Some(0),
        Some(Fault::MidBody) => Some(length / 2),
        Some(Fault::NoResponse) | None => None,
    };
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
    let sending = Sending {
        content,
        length,
        sent: 0,
        cut_at,
        rate: rate.map(|rate| rate_of(rate, length)),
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
        let mut next = match sending.content {
            Content::Text(_) => end,
            Content::File(_) => end.min(sending.sent + PIECE),
        };
        if let Some(rate) = sending.rate {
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
