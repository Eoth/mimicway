use crate::models::Service;
use crate::server::scenarios::Answering;
use crate::store::ConfigChange;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, RwLock};

const DEFAULT_MAX_ENTRIES: usize = 200;
/// Each entry may hold a body of `max_body_size()` bytes.
const MOST_ENTRIES: usize = 10_000;
const DEFAULT_MAX_BODY_SIZE: usize = 16 * 1024;

/// Largest body kept in `CapturedRequest::body`, in bytes (`REQUEST_LOG_MAX_BODY_SIZE`, 16 KiB by default, like
/// `messaging::message_log::max_body_size`). Bodies up to 10 MiB are buffered for matching; keeping them whole in
/// every entry would use memory for nothing the rule tester needs.
pub fn max_body_size() -> usize {
    max_body_size_in(crate::settings::env)
}

fn max_body_size_in(lookup: impl Fn(&str) -> Option<String>) -> usize {
    crate::settings::number(lookup, "REQUEST_LOG_MAX_BODY_SIZE", DEFAULT_MAX_BODY_SIZE)
}

/// Entries kept, the oldest dropped first (`REQUEST_LOG_MAX_ENTRIES`, 200 by default, from 1 to 10,000): a run of tests
/// that checks its calls (`server::verify`) may make more of them.
pub fn max_entries() -> usize {
    max_entries_in(crate::settings::env)
}

fn max_entries_in(lookup: impl Fn(&str) -> Option<String>) -> usize {
    crate::settings::number(lookup, "REQUEST_LOG_MAX_ENTRIES", DEFAULT_MAX_ENTRIES)
        .clamp(1, MOST_ENTRIES)
}

/// A request Mimicway really received, kept so that the rule tester can replay a rule being edited against real
/// traffic, read-only. `path_params` holds the service-level parameters only, before the matching rule's sub-path
/// added its own: the tester recomputes the sub-path parameters for the draft rule, which may differ from the rule
/// that matched then.
///
/// Only requests handled by rules (mocked, unmatched, proxied by a rule) have one: their body is already buffered
/// for matching, so keeping it is a copy, not a new capture. A service-level proxy streams without buffering, and
/// building one there would add a full read of the body that does not happen today.
#[derive(Debug, Clone, Serialize)]
pub struct CapturedRequest {
    pub remaining_path: String,
    pub path_params: HashMap<String, String>,
    pub query_params: HashMap<String, String>,
    /// The query as it was written, for a request sent again (`server::api::drift`): `query_params` holds one value for
    /// each name.
    #[serde(skip)]
    pub query: Option<String>,
    pub headers: HashMap<String, String>,
    pub body: String,
    pub body_truncated: bool,
    pub content_type: Option<String>,
    /// The state the service was in, when it is not the one it starts in or when a rule reads it (`server::states`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

impl CapturedRequest {
    pub fn from_request_data(req: &crate::engine::matcher::RequestData) -> Self {
        let max = max_body_size();
        let truncated = req.body.len() > max;
        let slice = &req.body[..req.body.len().min(max)];
        Self {
            remaining_path: req.remaining_path.clone(),
            path_params: req.path_params.clone(),
            query_params: req.query_params.clone(),
            query: None,
            headers: crate::server::redaction::redact_headers(&req.headers),
            body: String::from_utf8_lossy(slice).into_owned(),
            body_truncated: truncated,
            content_type: req.content_type.clone(),
            state: req.state.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub timestamp: u64,
    pub service_name: String,
    /// The service's group, `None` when ungrouped: with the name, what identifies the service.
    pub group_name: Option<String>,
    pub method: String,
    pub path: String,
    pub mode: String,
    pub rule_matched: Option<String>,
    pub target_url: Option<String>,
    pub status: u16,
    pub captured: Option<Arc<CapturedRequest>>,
    /// The scenario of the rule that the request asked for (`server::scenarios`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scenario: Option<String>,
    /// Where the rule closed the connection; without a response, the status is 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fault: Option<crate::models::Fault>,
    /// The situation of the group that chose this scenario (`server::situations`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub situation: Option<String>,
    /// For a response sent as server-sent events: what the stream has sent so far, updated as it goes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<StreamRecord>,
    /// What the call did to a collection of the service, when no rule took it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection: Option<crate::server::collections::Done>,
    /// For a callback, which this entry then is: what was sent, and why nothing answered it. The method, the path and
    /// the target are its own; without an answer, the status is 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callback: Option<crate::server::callbacks::Sent>,
    /// From the arrival of the call to its answer; `timestamp` is when it was answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// The trace the application says this call is part of (`trace_of`): that of the other calls of one action.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<String>,
    /// The order in which the calls arrived, which their times do not tell within a millisecond. A callback has its own.
    pub arrival: u64,
}

/// The trace identifier of a `traceparent` header (W3C Trace Context), when the whole header is well formed: a version,
/// the trace, the calling span and the flags, in lowercase hexadecimal, neither identifier all zero.
pub fn trace_of(traceparent: &str) -> Option<&str> {
    let mut fields = traceparent.trim().split('-');
    let mut field = |length: usize| {
        let is_hex = |b| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        let field = fields.next()?;
        (field.len() == length && field.bytes().all(is_hex)).then_some(field)
    };
    let (version, trace, span, _flags) = (field(2)?, field(32)?, field(16)?, field(2)?);
    let is_set = |id: &str| id.bytes().any(|b| b != b'0');
    // Only a version to come may add fields.
    let is_whole = version != "00" || fields.next().is_none();
    (version != "ff" && is_set(trace) && is_set(span) && is_whole).then_some(trace)
}

/// The part of a log entry that a stream of events fills while it runs: the entry is written once, when the stream
/// opens, and reading the log shows how far it got.
#[derive(Debug, Clone, Default)]
pub struct StreamRecord(Arc<std::sync::Mutex<StreamProgress>>);

#[derive(Debug, Default, Serialize)]
pub struct StreamProgress {
    /// The events of the rule, the cut included when there is one.
    pub planned: usize,
    pub sent_count: usize,
    /// The events sent, in order, while their data fits in `max_body_size()` bytes; `sent_count` goes on counting.
    pub sent: Vec<SentEvent>,
    pub sent_truncated: bool,
    pub outcome: StreamOutcome,
}

#[derive(Debug, Serialize)]
pub struct SentEvent {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    pub data: String,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StreamOutcome {
    /// Events remain to be sent.
    #[default]
    Open,
    /// Every event was sent and the response ended.
    Ended,
    /// The connection was dropped where the rule cuts the stream.
    Cut,
    /// The client went away before the end.
    ClientGone,
}

impl StreamRecord {
    pub fn new(planned: usize) -> Self {
        Self(Arc::new(std::sync::Mutex::new(StreamProgress {
            planned,
            ..StreamProgress::default()
        })))
    }

    pub fn sent(&self, event: Option<&str>, data: &str) {
        let mut progress = self.0.lock().unwrap_or_else(|e| e.into_inner());
        progress.sent_count += 1;
        let kept: usize = progress.sent.iter().map(|e| e.data.len()).sum();
        if progress.sent_truncated || kept + data.len() > max_body_size() {
            progress.sent_truncated = true;
            return;
        }
        progress.sent.push(SentEvent {
            event: event.map(str::to_string),
            data: data.to_string(),
        });
    }

    /// Records how the stream finished; the first outcome stays, so that the end seen by the stream wins over the
    /// drop that follows it.
    pub fn finish(&self, outcome: StreamOutcome) {
        let mut progress = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if progress.outcome == StreamOutcome::Open {
            progress.outcome = outcome;
        }
    }

    pub fn outcome(&self) -> StreamOutcome {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).outcome
    }
}

impl Serialize for StreamRecord {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .serialize(serializer)
    }
}

/// How many requests each rule of a service took since the log was last cleared, and how many none took: what the
/// entries of the log no longer say once a service is busy. A rule taken is counted, whatever it then did: answered,
/// relayed or failed.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Hits {
    pub rules: HashMap<String, u64>,
    pub unmatched: u64,
}

/// By group, then by name: what identifies a service, looked up without copying either.
type HitsByService = HashMap<Option<String>, HashMap<String, Hits>>;

/// The entries, the oldest first, and how many calls of each service were dropped to make room since the log was last
/// cleared (by group, then by name).
#[derive(Default)]
struct Entries {
    kept: VecDeque<Arc<LogEntry>>,
    /// The calls that have arrived and are not logged yet, by arrival (`RequestLog::arrived`).
    in_progress: BTreeMap<u64, Arc<LogEntry>>,
    arrivals: u64,
    dropped: HashMap<Option<String>, HashMap<String, u64>>,
    forgotten: Forgotten,
}

/// When the calls of each service were last forgotten, counted in times that some were: a test that started again
/// learns from it that somebody else did since, and that the calls it is about to check may be gone.
struct Forgotten {
    /// Counted from the time this server started, so that a number given by an earlier one is older than any of its own.
    times: u64,
    /// The last time those of every service were.
    all: u64,
    of: HashMap<Option<String>, HashMap<String, u64>>,
}

/// Services whose time is kept. Past it, all of them are said to have been forgotten: a check is refused, not wrong.
const MAX_FORGOTTEN: usize = 10_000;

impl Default for Forgotten {
    fn default() -> Self {
        let start = RequestLog::now_ms();
        Self {
            times: start,
            all: start,
            of: HashMap::new(),
        }
    }
}

impl Forgotten {
    fn all(&mut self) {
        self.times += 1;
        self.all = self.times;
        self.of.clear();
    }

    fn these<'a>(&mut self, services: impl Iterator<Item = (Option<&'a str>, &'a str)>) {
        self.times += 1;
        for (group, name) in services {
            let of_group = self.of.entry(group.map(str::to_string)).or_default();
            of_group.insert(name.to_string(), self.times);
        }
        if self.of.values().map(HashMap::len).sum::<usize>() > MAX_FORGOTTEN {
            self.all();
        }
    }

    /// Whether some calls of these services were forgotten after that time.
    fn since(&self, time: u64, chosen: impl Fn(Option<&str>, &str) -> bool) -> bool {
        // A time to come is one of a server whose clock was ahead.
        time > self.times
            || self.all > time
            || self.of.iter().any(|(group, of_group)| {
                let mut of_group = of_group.iter();
                of_group.any(|(name, last)| *last > time && chosen(group.as_deref(), name))
            })
    }
}

impl Entries {
    /// Forgets the services `keeps` does not want (their group, their name).
    fn retain(&mut self, keeps: impl Fn(&Option<String>, &str) -> bool) {
        self.in_progress
            .retain(|_, entry| keeps(&entry.group_name, &entry.service_name));
        self.kept
            .retain(|entry| keeps(&entry.group_name, &entry.service_name));
        self.dropped.retain(|group, of_group| {
            of_group.retain(|name, _| keeps(group, name));
            !of_group.is_empty()
        });
    }

    fn push(&mut self, entry: LogEntry, max_entries: usize) {
        if self.kept.len() >= max_entries
            && let Some(oldest) = self.kept.pop_front()
            // A callback is not a call of the application.
            && oldest.callback.is_none()
        {
            let of_group = self.dropped.entry(oldest.group_name.clone());
            let of_service = of_group.or_default().entry(oldest.service_name.clone());
            *of_service.or_default() += 1;
        }
        self.kept.push_back(Arc::new(entry));
    }
}

tokio::task_local! {
    /// The call that the current task is answering.
    static ARRIVED: Arrived;
}

/// A call of a service between its arrival and its entry in the log, which is written with the answer. Without it, a
/// check made meanwhile would say that the call was never made, and so would any later one for a call whose client
/// went away before the answer: its entry is then written when this is dropped.
pub struct Arrived {
    log: RequestLog,
    number: u64,
}

impl Arrived {
    /// Answers the call with `answer`, within which every entry of a call written to the log is the one of this call.
    /// An answer given without an entry (a body over the limit, a body that stops midway) gets one here.
    pub async fn answer<R>(
        self,
        answer: impl Future<Output = axum::http::Response<R>>,
    ) -> axum::http::Response<R> {
        let logged = async {
            let response = answer.await;
            ARRIVED.with(|arrived| arrived.leave("refused", response.status().as_u16()));
            response
        };
        ARRIVED.scope(self, logged).await
    }

    pub(super) fn received(&self, captured: &Arc<CapturedRequest>) {
        let mut entries = self.log.entries.write().unwrap();
        if let Some(entry) = entries.in_progress.get_mut(&self.number) {
            Arc::make_mut(entry).captured = Some(captured.clone());
        }
    }

    /// Writes the entry of a call that has none yet.
    fn leave(&self, mode: &str, status: u16) {
        let mut entries = self.log.entries.write().unwrap();
        if let Some(entry) = entries.in_progress.remove(&self.number) {
            let now = RequestLog::now_ms();
            let entry = LogEntry {
                timestamp: now,
                duration_ms: Some(now.saturating_sub(entry.timestamp)),
                mode: mode.into(),
                status,
                ..Arc::unwrap_or_clone(entry)
            };
            entries.push(entry, self.log.max_entries);
        }
    }
}

impl Drop for Arrived {
    fn drop(&mut self) {
        self.leave("abandoned", 0);
    }
}

#[derive(Clone)]
pub struct RequestLog {
    entries: Arc<RwLock<Entries>>,
    max_entries: usize,
    hits: Arc<Mutex<HitsByService>>,
}

impl RequestLog {
    pub fn new() -> Self {
        Self::holding(max_entries())
    }

    pub(super) fn holding(max_entries: usize) -> Self {
        Self {
            entries: Arc::default(),
            max_entries,
            hits: Arc::default(),
        }
    }

    /// Counts a request for the rule that takes it, or for none.
    pub fn count(&self, service: &Service, rule: Option<&str>) {
        let mut hits = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        let known = hits
            .get_mut(&service.group_name)
            .and_then(|of_group| of_group.get_mut(&service.name));
        let of_service = match known {
            Some(of_service) => of_service,
            // The names are copied for the first request of a service only.
            None => hits
                .entry(service.group_name.clone())
                .or_default()
                .entry(service.name.clone())
                .or_default(),
        };
        let Some(rule) = rule else {
            of_service.unmatched += 1;
            return;
        };
        match of_service.rules.get_mut(rule) {
            Some(count) => *count += 1,
            None => drop(of_service.rules.insert(rule.to_string(), 1)),
        }
    }

    /// What was counted for a service, each of its rules included: a rule no request took is at zero.
    pub fn hits(&self, service: &Service) -> Hits {
        let hits = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        let of_service = hits
            .get(&service.group_name)
            .and_then(|of_group| of_group.get(&service.name));
        let count = |rule: &str| of_service.and_then(|hits| hits.rules.get(rule));
        let rules = service.rules.iter().map(|rule| &rule.name);
        Hits {
            rules: rules
                .map(|name| (name.clone(), count(name).copied().unwrap_or(0)))
                .collect(),
            unmatched: of_service.map_or(0, |hits| hits.unmatched),
        }
    }

    /// Follows a change of the configuration (`MockStore::on_change`): the entries and the counts of a service that is
    /// gone, or has another name or group, go with it, and so does the count of such a rule. A service created later
    /// under that name, whose users may be others, shows none of them, nor what was still being answered when the
    /// first one went.
    pub fn follow(&self, change: &ConfigChange<'_>) {
        let (before, after) = match change {
            ConfigChange::Replaced(_) => {
                return self.clear(None);
            }
            ConfigChange::Edited { before, after } => (before, after),
        };
        let known: HashSet<(&Option<String>, &str)> = before
            .services
            .iter()
            .map(|service| (&service.group_name, service.name.as_str()))
            .collect();
        let services: HashMap<(&Option<String>, &str), &Service> = after
            .services
            .iter()
            .filter(|service| known.contains(&(&service.group_name, service.name.as_str())))
            .map(|service| ((&service.group_name, service.name.as_str()), service))
            .collect();
        let mut entries = self.entries.write().unwrap();
        let stays = |group: &Option<String>, name: &str| services.contains_key(&(group, name));
        entries.retain(stays);
        let gone = known.iter().filter(|(group, name)| !stays(group, name));
        let mut gone: Vec<_> = gone
            .map(|(group, name)| (group.as_deref(), *name))
            .collect();
        if !gone.is_empty() {
            // A service renamed, or whose group is: who asks about the new name is told as well.
            let there = after.services.iter();
            let there = there.filter(|service| !stays(&service.group_name, &service.name));
            gone.extend(there.map(|one| (one.group_name.as_deref(), one.name.as_str())));
            entries.forgotten.these(gone.into_iter());
        }
        drop(entries);
        let mut hits = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        hits.retain(|group, of_group| {
            of_group.retain(|name, of_service| {
                let Some(service) = services.get(&(group, name.as_str())) else {
                    return false;
                };
                let rules: HashSet<&str> = service.rules.iter().map(|r| r.name.as_str()).collect();
                of_service
                    .rules
                    .retain(|rule, _| rules.contains(rule.as_str()));
                true
            });
            !of_group.is_empty()
        });
    }

    /// Forgets the entries, the calls in progress and the counts of these services (their group, their name), or of all.
    pub fn clear(&self, services: Option<&HashSet<(Option<&str>, &str)>>) {
        let chosen = |group: Option<&str>, name: &str| {
            services.is_none_or(|services| services.contains(&(group, name)))
        };
        let mut entries = self.entries.write().unwrap();
        match services {
            None => entries.forgotten.all(),
            Some(services) => entries.forgotten.these(services.iter().copied()),
        }
        entries.retain(|group, name| !chosen(group.as_deref(), name));
        let mut hits = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        hits.retain(|group, of_group| {
            of_group.retain(|name, _| !chosen(group.as_deref(), name));
            !of_group.is_empty()
        });
    }

    pub fn push(&self, mut entry: LogEntry) {
        let mut entries = self.entries.write().unwrap();
        if entry.callback.is_none() {
            let known = ARRIVED.try_with(|arrived| entries.in_progress.remove(&arrived.number));
            // Forgotten since it arrived, with its service or by a reset: it belongs to what was before. Outside a call
            // of a service, as in tests, there is nothing to look at.
            if matches!(known, Ok(None)) {
                return;
            }
            if let Ok(Some(arrived)) = known {
                entry.duration_ms = Some(entry.timestamp.saturating_sub(arrived.timestamp));
                entry.trace = arrived.trace.clone();
                entry.arrival = arrived.arrival;
            }
        }
        if entry.arrival == 0 {
            entries.arrivals += 1;
            entry.arrival = entries.arrivals;
        }
        entries.push(entry, self.max_entries);
    }

    /// Notes a call of a service as soon as it arrives.
    pub fn arrived(
        &self,
        service: &Service,
        method: &str,
        path: &str,
        trace: Option<&str>,
    ) -> Arrived {
        let mut entry = LogEntry {
            timestamp: Self::now_ms(),
            service_name: service.name.clone(),
            group_name: service.group_name.clone(),
            method: method.into(),
            path: path.into(),
            mode: "in-progress".into(),
            rule_matched: None,
            target_url: None,
            status: 0,
            captured: None,
            scenario: None,
            fault: None,
            situation: None,
            stream: None,
            collection: None,
            callback: None,
            duration_ms: None,
            trace: trace.map(String::from),
            arrival: 0,
        };
        let mut entries = self.entries.write().unwrap();
        entries.arrivals += 1;
        let number = entries.arrivals;
        entry.arrival = number;
        entries.in_progress.insert(number, Arc::new(entry));
        Arrived {
            log: self.clone(),
            number,
        }
    }

    /// Notes what the call being answered holds, once its body has come.
    pub fn received(&self, captured: &Arc<CapturedRequest>) {
        let _ = ARRIVED.try_with(|arrived| arrived.received(captured));
    }

    pub fn recent(&self, limit: usize) -> Vec<Arc<LogEntry>> {
        let entries = self.entries.read().unwrap();
        entries.kept.iter().rev().take(limit).cloned().collect()
    }

    /// The time to give to `forgotten_since` for what is forgotten from now on.
    pub fn time(&self) -> u64 {
        self.entries.read().unwrap().forgotten.times
    }

    /// Whether calls of the services `chosen` says were forgotten after that `time`.
    pub fn forgotten_since(&self, time: u64, chosen: impl Fn(Option<&str>, &str) -> bool) -> bool {
        let entries = self.entries.read().unwrap();
        entries.forgotten.since(time, chosen)
    }

    /// The entries of the services `chosen` says (their group, their name), the latest first, the calls still in
    /// progress before them, and how many calls of these the log dropped since it was last cleared.
    pub fn of_services(
        &self,
        chosen: impl Fn(Option<&str>, &str) -> bool,
    ) -> (Vec<Arc<LogEntry>>, u64) {
        let entries = self.entries.read().unwrap();
        let kept = entries.in_progress.values().rev();
        let kept = kept.chain(entries.kept.iter().rev());
        let kept = kept.filter(|e| chosen(e.group_name.as_deref(), &e.service_name));
        let dropped = entries.dropped.iter().flat_map(|(group, of_group)| {
            let of_group = of_group.iter();
            of_group.map(move |(name, count)| (group.as_deref(), name, count))
        });
        let dropped = dropped.filter(|(group, name, _)| chosen(*group, name));
        (
            kept.cloned().collect(),
            dropped.map(|(.., count)| count).sum(),
        )
    }

    fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    }

    pub fn log_mock(
        &self,
        service: &crate::models::Service,
        method: &str,
        path: &str,
        answering: Answering<'_>,
        status: u16,
        captured: Option<Arc<CapturedRequest>>,
    ) {
        self.push(LogEntry {
            timestamp: Self::now_ms(),
            service_name: service.name.clone(),
            group_name: service.group_name.clone(),
            method: method.into(),
            path: path.into(),
            mode: "mock".into(),
            rule_matched: Some(answering.rule.name.clone()),
            target_url: None,
            status,
            captured,
            scenario: answering.scenario_name().map(String::from),
            fault: answering.fault,
            situation: answering.situation.map(String::from),
            stream: None,
            collection: None,
            callback: None,
            duration_ms: None,
            trace: None,
            arrival: 0,
        });
    }

    /// Logs a mocked request that a collection of the service answered.
    pub fn log_collection(
        &self,
        service: &crate::models::Service,
        method: &str,
        path: &str,
        done: crate::server::collections::Done,
        status: u16,
        captured: Option<Arc<CapturedRequest>>,
    ) {
        self.push(LogEntry {
            timestamp: Self::now_ms(),
            service_name: service.name.clone(),
            group_name: service.group_name.clone(),
            method: method.into(),
            path: path.into(),
            mode: "collection".into(),
            rule_matched: None,
            target_url: None,
            status,
            captured,
            scenario: None,
            fault: None,
            situation: None,
            stream: None,
            collection: Some(done),
            callback: None,
            duration_ms: None,
            trace: None,
            arrival: 0,
        });
    }

    /// Logs a callback that a rule made (its group, its service, its name), once it is answered or has failed.
    pub fn log_callback(
        &self,
        (group, service, rule): (Option<&str>, &str, &str),
        method: &str,
        target: &str,
        status: u16,
        sent: crate::server::callbacks::Sent,
    ) {
        let path = url::Url::parse(target).map(|url| url.path().to_string());
        self.push(LogEntry {
            timestamp: Self::now_ms(),
            service_name: service.into(),
            group_name: group.map(String::from),
            method: method.into(),
            path: path.unwrap_or_default(),
            mode: "callback".into(),
            rule_matched: Some(rule.into()),
            target_url: Some(target.into()),
            status,
            captured: None,
            scenario: None,
            fault: None,
            situation: None,
            stream: None,
            collection: None,
            callback: Some(sent),
            duration_ms: None,
            trace: None,
            arrival: 0,
        });
    }

    /// Logs a mocked request answered with a stream of events, once, and returns the record the stream fills.
    #[allow(clippy::too_many_arguments)]
    pub fn log_stream(
        &self,
        service: &crate::models::Service,
        method: &str,
        path: &str,
        answering: Answering<'_>,
        status: u16,
        captured: Option<Arc<CapturedRequest>>,
        planned: usize,
    ) -> StreamRecord {
        let record = StreamRecord::new(planned);
        self.push(LogEntry {
            collection: None,
            callback: None,
            duration_ms: None,
            trace: None,
            arrival: 0,
            timestamp: Self::now_ms(),
            service_name: service.name.clone(),
            group_name: service.group_name.clone(),
            method: method.into(),
            path: path.into(),
            mode: "mock".into(),
            rule_matched: Some(answering.rule.name.clone()),
            target_url: None,
            status,
            captured,
            scenario: answering.scenario_name().map(String::from),
            fault: answering.fault,
            situation: answering.situation.map(String::from),
            stream: Some(record.clone()),
        });
        record
    }

    pub fn log_proxy(
        &self,
        service: &crate::models::Service,
        method: &str,
        path: &str,
        target: &str,
        status: u16,
        captured: Option<Arc<CapturedRequest>>,
    ) {
        self.push(LogEntry {
            timestamp: Self::now_ms(),
            service_name: service.name.clone(),
            group_name: service.group_name.clone(),
            method: method.into(),
            path: path.into(),
            mode: "proxy".into(),
            rule_matched: None,
            target_url: Some(crate::server::redaction::redact_url_credentials(target)),
            status,
            captured,
            scenario: None,
            fault: None,
            situation: None,
            stream: None,
            collection: None,
            callback: None,
            duration_ms: None,
            trace: None,
            arrival: 0,
        });
    }

    pub fn log_no_rule(
        &self,
        service: &crate::models::Service,
        method: &str,
        path: &str,
        captured: Option<Arc<CapturedRequest>>,
    ) {
        self.push(LogEntry {
            timestamp: Self::now_ms(),
            service_name: service.name.clone(),
            group_name: service.group_name.clone(),
            method: method.into(),
            path: path.into(),
            mode: "no-rule".into(),
            rule_matched: None,
            target_url: None,
            status: 404,
            captured,
            scenario: None,
            fault: None,
            situation: None,
            stream: None,
            collection: None,
            callback: None,
            duration_ms: None,
            trace: None,
            arrival: 0,
        });
    }
}

impl Default for RequestLog {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svc() -> crate::models::Service {
        crate::server::test_support::mock_service("svc", "")
    }
    use crate::engine::matcher::RequestData;
    use crate::models::MockConfig;
    use crate::settings::vars;

    fn service(group: Option<&str>, name: &str, rules: &[&str]) -> Service {
        let mut service = crate::server::test_support::mock_service(name, "");
        service.group_name = group.map(str::to_string);
        let model = service.rules[0].clone();
        let named = |name: &&str| crate::models::Rule {
            name: name.to_string(),
            ..model.clone()
        };
        service.rules = rules.iter().map(named).collect();
        service
    }

    fn counted(log: &RequestLog, service: &Service) -> (Vec<(String, u64)>, u64) {
        let hits = log.hits(service);
        let mut rules: Vec<_> = hits.rules.into_iter().collect();
        rules.sort();
        (rules, hits.unmatched)
    }

    #[tokio::test]
    async fn the_order_of_arrival_is_kept_whichever_answer_comes_first() {
        let log = RequestLog::holding(10);
        let service = svc();
        let slow = log.arrived(&service, "GET", "/slow", None);
        let fast = log.arrived(&service, "GET", "/fast", None);
        for (arrived, path) in [(fast, "/fast"), (slow, "/slow")] {
            let answer = async {
                log.log_no_rule(&service, "GET", path, None);
                axum::http::Response::new(())
            };
            arrived.answer(answer).await;
        }
        // Without a call, as a callback is.
        log.log_no_rule(&service, "GET", "/later", None);
        drop(log.arrived(&service, "GET", "/left", None));
        let entries = log.entries.read().unwrap();
        let order = entries
            .kept
            .iter()
            .map(|one| (one.path.as_str(), one.arrival));
        assert_eq!(
            order.collect::<Vec<_>>(),
            [("/fast", 2), ("/slow", 1), ("/later", 3), ("/left", 4)]
        );
    }

    #[test]
    fn a_trace_is_read_from_a_header_that_is_well_formed_and_from_no_other() {
        let trace = "4bf92f3577b34da6a3ce929d0e0e4736";
        let parent = |version: &str, trace: &str| format!("{version}-{trace}-00f067aa0ba902b7-01");
        assert_eq!(trace_of(&parent("00", trace)), Some(trace));
        // A later version may add fields.
        assert_eq!(trace_of(&(parent("01", trace) + "-more")), Some(trace));
        for wrong in [
            parent("ff", trace),
            parent("0", trace),
            parent("00", &"0".repeat(32)),
            parent("00", &trace[1..]),
            parent("00", &trace.to_uppercase()),
            parent("00", "alice@example.com"),
            trace.to_string(),
            format!("00-{trace}"),
            format!("00-{trace}-"),
            format!("00-{trace}-zz-01"),
            format!("00-{trace}-00f067aa0ba902b7"),
            format!("00-{trace}-{}-01", "0".repeat(16)),
            parent("00", trace) + "-more",
            String::new(),
        ] {
            assert_eq!(trace_of(&wrong), None, "{wrong}");
        }
    }

    #[test]
    fn requests_are_counted_per_rule_of_a_service_and_of_its_group() {
        let log = RequestLog::new();
        let orders = service(None, "orders", &["a", "b"]);
        let same_name = service(Some("g"), "orders", &["a"]);
        for rule in [Some("a"), Some("a"), None] {
            log.count(&orders, rule);
        }
        log.count(&same_name, Some("a"));
        assert_eq!(
            counted(&log, &orders),
            (vec![("a".into(), 2), ("b".into(), 0)], 1)
        );
        assert_eq!(counted(&log, &same_name), (vec![("a".into(), 1)], 0));
        log.clear(Some(&HashSet::from([(None, "orders")])));
        assert_eq!(
            counted(&log, &orders),
            (vec![("a".into(), 0), ("b".into(), 0)], 0)
        );
        assert_eq!(counted(&log, &same_name), (vec![("a".into(), 1)], 0));
    }

    fn config(services: Vec<Service>) -> MockConfig {
        MockConfig {
            services,
            ..MockConfig::empty()
        }
    }

    #[test]
    fn a_count_goes_with_its_rule_and_its_service() {
        let log = RequestLog::new();
        let orders = service(Some("g"), "orders", &["a", "b"]);
        let mut before = config(vec![orders.clone()]);
        let mut follow = |services: Vec<Service>| {
            let after = config(services);
            log.follow(&ConfigChange::Edited {
                before: &before,
                after: &after,
            });
            before = after;
        };
        for rule in [Some("a"), Some("b"), None] {
            log.count(&orders, rule);
        }
        // `b` renamed, then given back its name: it starts again.
        follow(vec![service(Some("g"), "orders", &["a", "c"])]);
        follow(vec![orders.clone()]);
        assert_eq!(
            counted(&log, &orders),
            (vec![("a".into(), 1), ("b".into(), 0)], 1)
        );
        // Moved out of its group and back.
        follow(vec![service(None, "orders", &["a", "b"])]);
        follow(vec![orders.clone()]);
        assert_eq!(counted(&log, &orders).1, 0);
        log.count(&orders, None);
        log.follow(&ConfigChange::Replaced(&MockConfig::empty()));
        assert_eq!(counted(&log, &orders).1, 0);
    }

    #[test]
    fn an_entry_goes_with_its_service() {
        let log = RequestLog::new();
        let (orders, same_name) = (
            service(Some("g"), "orders", &[]),
            service(None, "orders", &[]),
        );
        let mut before = config(vec![orders.clone(), same_name.clone()]);
        let mut follow = |services: Vec<Service>| {
            let after = config(services);
            log.follow(&ConfigChange::Edited {
                before: &before,
                after: &after,
            });
            before = after;
        };
        log.log_no_rule(&orders, "GET", "/orders", None);
        log.log_no_rule(&same_name, "GET", "/orders", None);
        follow(vec![same_name.clone(), orders.clone()]);
        assert_eq!(log.recent(9).len(), 2);
        // Deleted, then created again: nothing of what the first one received, an answer that came late included.
        follow(vec![same_name.clone()]);
        log.log_no_rule(&orders, "GET", "/late", None);
        log.count(&orders, None);
        follow(vec![same_name.clone(), orders.clone()]);
        let left = log.recent(9);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].group_name, None);
        assert_eq!(counted(&log, &orders).1, 0);
        log.follow(&ConfigChange::Replaced(&MockConfig::empty()));
        assert!(log.recent(9).is_empty());
    }

    fn req_data(body: &[u8]) -> RequestData {
        RequestData {
            tables: Default::default(),
            state: None,
            query_params: HashMap::from([("id".to_string(), "42".to_string())]),
            headers: HashMap::from([("x-env".to_string(), "prod".to_string())]),
            body: body.to_vec(),
            content_type: Some("application/json".into()),
            path_params: HashMap::from([("svcParam".to_string(), "abc".to_string())]),
            method: "GET".into(),
            remaining_path: "/orders/1".into(),
        }
    }

    #[test]
    fn max_body_size_default_is_16kb() {
        assert_eq!(max_body_size_in(vars(&[])), 16 * 1024);
    }

    #[test]
    fn max_body_size_from_env() {
        let lookup = vars(&[("REQUEST_LOG_MAX_BODY_SIZE", "10")]);
        assert_eq!(max_body_size_in(lookup), 10);
    }

    #[test]
    fn captured_request_preserves_full_detail_under_limit() {
        let data = req_data(b"{\"a\":1}");
        let captured = CapturedRequest::from_request_data(&data);
        assert_eq!(captured.body, "{\"a\":1}");
        assert!(!captured.body_truncated);
        assert_eq!(captured.query_params.get("id").unwrap(), "42");
        assert_eq!(captured.path_params.get("svcParam").unwrap(), "abc");
        assert_eq!(captured.remaining_path, "/orders/1");
        assert_eq!(captured.content_type.as_deref(), Some("application/json"));
    }

    #[test]
    fn captured_request_truncates_body_beyond_max_size() {
        let mut body = vec![b'0'; DEFAULT_MAX_BODY_SIZE];
        body.extend_from_slice(b"beyond");
        let captured = CapturedRequest::from_request_data(&req_data(&body));
        assert!(captured.body_truncated);
        assert_eq!(captured.body.len(), DEFAULT_MAX_BODY_SIZE);
        assert!(!captured.body.contains("beyond"));
    }

    #[test]
    fn log_mock_stores_captured_detail() {
        let log = RequestLog::new();
        let captured = CapturedRequest::from_request_data(&req_data(b"body"));
        let rule = serde_json::from_value(serde_json::json!({
            "name": "rule-1", "method": "GET", "sub_path": null, "action": "mock", "script": null,
            "conditions": {"all_of": [], "any_of": []},
            "response": {"status": 200, "headers": [], "body": []}
        }))
        .unwrap();
        log.log_mock(
            &svc(),
            "GET",
            "/svc/orders/1",
            Answering {
                rule: &rule,
                scenario: None,
                fault: None,
                situation: None,
            },
            200,
            Some(captured.into()),
        );
        let entries = log.recent(1);
        assert!(entries[0].captured.is_some());
        assert_eq!(
            entries[0].captured.as_ref().unwrap().remaining_path,
            "/orders/1"
        );
    }

    #[test]
    fn log_proxy_service_level_has_no_captured_detail() {
        let log = RequestLog::new();
        log.log_proxy(
            &svc(),
            "GET",
            "/svc/orders/1",
            "http://backend/orders/1",
            200,
            None,
        );
        let entries = log.recent(1);
        assert!(entries[0].captured.is_none());
    }

    #[test]
    fn log_no_rule_stores_captured_detail() {
        let log = RequestLog::new();
        let captured = Arc::new(CapturedRequest::from_request_data(&req_data(b"")));
        log.log_no_rule(&svc(), "GET", "/svc/unknown", Some(captured));
        let entries = log.recent(1);
        assert!(entries[0].captured.is_some());
    }

    #[test]
    fn entry_count_bounded_by_max_entries() {
        let log = RequestLog::new();
        for i in 0..(DEFAULT_MAX_ENTRIES + 20) {
            log.log_no_rule(&svc(), "GET", &format!("/svc/{i}"), None);
        }
        assert_eq!(log.recent(usize::MAX).len(), DEFAULT_MAX_ENTRIES);
        let entries = log.recent(1);
        assert_eq!(
            entries[0].path,
            format!("/svc/{}", DEFAULT_MAX_ENTRIES + 19)
        );
    }

    #[test]
    fn a_time_given_by_a_server_before_this_one_is_past() {
        let earlier = RequestLog::new();
        earlier.clear(None);
        let given = earlier.time();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let log = RequestLog::new();
        assert!(log.forgotten_since(given, |_, _| true));
        assert!(!log.forgotten_since(log.time(), |_, _| true));
        log.clear(None);
        assert!(!log.forgotten_since(log.time(), |_, _| true));
    }

    #[test]
    fn recent_returns_most_recent_first() {
        let log = RequestLog::new();
        log.log_no_rule(&svc(), "GET", "/svc/first", None);
        log.log_no_rule(&svc(), "GET", "/svc/second", None);
        let entries = log.recent(10);
        assert_eq!(entries[0].path, "/svc/second");
        assert_eq!(entries[1].path, "/svc/first");
    }
}
