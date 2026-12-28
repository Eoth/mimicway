//! Recording: a snapshot of a real backend taken in one go (decision 5,
//! `decisions/0005-a-recording-says-what-the-requests-said.md`). While a user records a service in proxy mode, each
//! exchange it relays is copied on its way, in memory only; saving the recording turns the copies into rules of the
//! service, one per distinct request (`rules`), and may switch it to mock mode, which then answers the same requests
//! without the backend.
//!
//! Observation (`server::observation`) keeps samples of the traffic to suggest rules: a few per path, cut at 16 KiB, and
//! only of responses whose size is known. A snapshot needs every exchange, whole, so it is a state of its own:
//!
//! - The exchange is copied while it goes by (`Tee`), never held back: a response of unknown size, which most
//!   application servers send, is recorded like any other, and what the caller receives waits for nothing.
//! - What the relay sends the backend differs from the caller's request in two ways (`Recorder::prepare`), so that the
//!   answer can be read and is whole: `Accept-Encoding: identity`, and on a `GET` or a `HEAD` no `If-None-Match` nor
//!   `If-Modified-Since` (on another method, they guard what the backend holds: a `PUT` made "only if absent").
//! - The copies are bounded: `MAX_REQUESTS` and `MAX_RECORDING_BYTES` for one recording, `MAX_HELD_BYTES` for all of
//!   them, the copies of the exchanges in progress included. An exchange counts for what its rule will weigh in the
//!   configuration (`weight`), so that what was recorded can be saved. Past a bound, the relay goes on and the recording
//!   says what it left out.
//! - A request sent again takes the place of the one before: the last answer is the one kept, and the recording says how
//!   many requests got another answer than before.
//!
//! Forgotten when it is saved or discarded, with its service (`follow`, through `ObservationState`), and at a restart.
use crate::server::observation::ServiceKey;
use crate::server::redaction::is_sensitive_header;
use crate::server::suggestion::is_kept_header;
use axum::body::{Body, Bytes, HttpBody};
use axum::http::{HeaderMap, Method, Request, header};
use axum::response::Response;
use std::collections::{BTreeMap, HashMap};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::task::{Context, Poll};

pub mod personal;
pub mod rules;
mod secrets;
pub mod suggested;

/// Distinct requests one recording keeps, a rule each at most: what a group may hold (`MAX_RULES_PER_GROUP`).
pub const MAX_REQUESTS: usize = 1_000;
/// Bytes one recording keeps, requests and answers together: what a configuration may hold (`MAX_CONFIG_BYTES`).
pub const MAX_RECORDING_BYTES: usize = 2 * 1024 * 1024;
/// Bytes held by all the recordings and by the copies of the exchanges in progress.
pub const MAX_HELD_BYTES: usize = 8 * 1024 * 1024;
/// Bytes of an answer read, for the personal values it holds, before its caller has its end; a longer one is read apart.
const MAX_READ_AT_ONCE: usize = 64 * 1024;
/// How long a save waits for the answers still being read.
const MAX_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// What a rule weighs in the configuration file beside its texts, and each of its conditions and headers.
const RULE_WEIGHT: usize = 600;
const CONDITION_WEIGHT: usize = 200;
const HEADER_WEIGHT: usize = 80;
/// Headers that tell an answer with a body from another one with the same status and the same body: what the caller does
/// next, or how it reads that body. The others are the server's own, too many and too varied to name those that change
/// on each call (a cache, a proxy, a rate limit, a policy with a random number).
const TELLING_HEADERS: [&str; 15] = [
    "allow",
    "content-disposition",
    "content-language",
    "content-location",
    "content-range",
    "content-type",
    "link",
    "location",
    "refresh",
    "retry-after",
    "www-authenticate",
    "x-next-page",
    "x-total",
    "x-total-count",
    "x-total-pages",
];
/// Headers of an answer without a body that say nothing of what was asked, by their name or a word of it: its headers
/// are all it says, so every other one tells it.
const CHANGING_HEADERS: [&str; 9] = [
    "age",
    "expires",
    "last-modified",
    "nel",
    "report-to",
    "server-timing",
    "via",
    "x-runtime",
    "x-timer",
];
const CALL_HEADERS: [&str; 22] = [
    "amz-cf",
    "amz-id",
    "amzn",
    "azure-ref",
    "cache",
    "cf-ray",
    "correlation",
    "envoy",
    "latency",
    "policy",
    "process-time",
    "ratelimit",
    "request-id",
    "requestid",
    "response-time",
    "served-by",
    "spanid",
    "trace-context",
    "trace-id",
    "traceid",
    "traceparent",
    "transaction-id",
];
/// Request headers a rule may read to tell two answers to one request apart: what the caller asks for, never who asks.
const NEGOTIATION_HEADERS: [&str; 4] = ["accept", "accept-language", "content-type", "soapaction"];

/// Why an exchange was relayed and not recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftOut {
    /// The answer is not text (an image, an archive, a text that is not UTF-8): a rule holds text.
    NotText,
    /// The backend compressed its answer although it was asked not to.
    Encoded,
    /// A part of a document (`206`), or a `304`, which has no body.
    Partial,
    /// Larger than one recording may hold.
    TooLarge,
    /// The recording is full (`MAX_REQUESTS`, `MAX_RECORDING_BYTES`), or all of them together (`MAX_HELD_BYTES`).
    Full,
    /// The request or its answer was cut before its end.
    Interrupted,
    /// Mimicway got no answer from the backend.
    NoAnswer,
    /// A method no rule answers.
    Method,
    /// It sent the caller to the same address with or without its final `/`: rules do not tell the two apart, and this
    /// answer given to both would send the caller round for ever.
    Slash,
    /// It came while the recording was being saved.
    Saving,
}

/// Bytes counted against `MAX_HELD_BYTES`, given back when dropped.
#[derive(Debug)]
struct Held {
    total: Arc<AtomicUsize>,
    bytes: usize,
}

impl Held {
    fn new(total: &Arc<AtomicUsize>) -> Self {
        Self {
            total: total.clone(),
            bytes: 0,
        }
    }

    /// Counts `more` bytes, unless they would pass the bound.
    fn grow(&mut self, more: usize) -> bool {
        let before = self.total.fetch_add(more, Ordering::Relaxed);
        if before + more > MAX_HELD_BYTES {
            self.total.fetch_sub(more, Ordering::Relaxed);
            return false;
        }
        self.bytes += more;
        true
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.total.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

/// One request of a recording, with the last answer it got.
#[derive(Debug)]
pub struct Entry {
    /// The order of its last call: the number its answer took when its caller had the end of it.
    seq: u64,
    method: String,
    /// The rest of the path after the service's listen path, as received: what a rule's sub-path is matched against.
    sub_path: String,
    /// The parameters of the service's listen path.
    path_params: BTreeMap<String, String>,
    query: BTreeMap<String, String>,
    /// `NEGOTIATION_HEADERS` as sent, by name.
    negotiation: BTreeMap<&'static str, String>,
    content_type: Option<String>,
    body: Vec<u8>,
    status: u16,
    headers: Vec<(String, String)>,
    answer: String,
    /// Mimicway's `Host` and whether the caller reached it over HTTPS: for the addresses in the answer's headers.
    own: Option<(String, bool)>,
    held: Held,
}

struct Recording {
    generation: u64,
    /// Its rules are being written: nothing more is recorded, and no other save may start.
    saving: bool,
    entries: Vec<Arc<Entry>>,
    /// The calls that sent the very request of each entry, in the order of the entries.
    calls_of: Vec<usize>,
    by_request: HashMap<[u8; 32], usize>,
    /// Bytes its entries hold.
    bytes: usize,
    /// Calls recorded, those of a request already known included.
    calls: u64,
    /// Requests sent again that got another answer than the time before.
    changed: usize,
    left_out: BTreeMap<LeftOut, usize>,
    /// What stands for the personal values it holds, drawn for it alone.
    seeds: personal::Seeds,
    /// What the user chose to replace or to keep.
    choices: personal::Choices,
    /// Shared with the recorder of each exchange still going by.
    going_by: Arc<()>,
    /// Shared with each long answer its caller has whole, still being read apart.
    reading: Arc<()>,
}

/// What a recording holds, read at one moment.
pub struct Snapshot {
    pub generation: u64,
    pub entries: Vec<Arc<Entry>>,
    /// The calls that sent the very request of each entry, in the order of the entries.
    pub calls_of: Vec<usize>,
    pub calls: u64,
    pub changed: usize,
    pub left_out: BTreeMap<LeftOut, usize>,
    pub seeds: personal::Seeds,
    pub choices: personal::Choices,
}

impl Recording {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            generation: self.generation,
            entries: self.entries.clone(),
            calls_of: self.calls_of.clone(),
            calls: self.calls,
            changed: self.changed,
            left_out: self.left_out.clone(),
            seeds: self.seeds.clone(),
            choices: self.choices.clone(),
        }
    }
}

/// A recording being saved (`RecordingState::save`): it goes on when this is dropped before `done`.
pub struct Saving {
    state: RecordingState,
    key: ServiceKey,
    pub snapshot: Snapshot,
}

impl Saving {
    /// Whether the recording is still there: discarded meanwhile, it is not to be written.
    pub fn goes_on(&self) -> bool {
        let active = self.state.active.read().unwrap();
        let recording = active.get(&self.key);
        recording.is_some_and(|r| r.generation == self.snapshot.generation)
    }

    /// Its rules are written: the recording is forgotten. Returns the calls answered since the save began or not yet
    /// answered, which no rule stands for.
    pub fn done(self) -> usize {
        let mut active = self.state.active.write().unwrap();
        let missed = |left_out: &BTreeMap<LeftOut, usize>| {
            left_out.get(&LeftOut::Saving).copied().unwrap_or_default()
        };
        match active.get(&self.key) {
            Some(recording) if recording.generation == self.snapshot.generation => {
                let missed = missed(&recording.left_out) - missed(&self.snapshot.left_out)
                    + (Arc::strong_count(&recording.going_by) - 1);
                active.remove(&self.key);
                missed
            }
            _ => 0,
        }
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        self.state
            .with(&self.key, self.snapshot.generation, |recording| {
                recording.saving = false;
            });
    }
}

/// The recordings in progress, by service.
#[derive(Clone, Default)]
pub struct RecordingState {
    active: Arc<RwLock<HashMap<ServiceKey, Recording>>>,
    held: Arc<AtomicUsize>,
    next_generation: Arc<std::sync::atomic::AtomicU64>,
    /// Answers that went by whole, all recordings together: their order.
    answered: Arc<std::sync::atomic::AtomicU64>,
    /// Told each time a long answer has been read.
    read: Arc<tokio::sync::Notify>,
}

/// A long answer being read apart, until it is dropped.
struct Reading {
    counted: Option<Arc<()>>,
    read: Arc<tokio::sync::Notify>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.counted = None;
        self.read.notify_waiters();
    }
}

impl RecordingState {
    fn reading(&self, key: &ServiceKey, generation: u64) -> Reading {
        let active = self.active.read().unwrap();
        let recording = active.get(key).filter(|r| r.generation == generation);
        Reading {
            counted: recording.map(|r| r.reading.clone()),
            read: self.read.clone(),
        }
    }

    /// Waits until the answers their callers already have are read, `MAX_WAIT` at most: who saves right after a call
    /// saves its answer too.
    pub async fn settled(&self, group: Option<&str>, name: &str) {
        let read = async {
            let key = Self::key(group, name);
            loop {
                let told = self.read.notified();
                let busy = {
                    let active = self.active.read().unwrap();
                    let recording = active.get(&key);
                    recording.is_some_and(|r| Arc::strong_count(&r.reading) > 1)
                };
                if !busy {
                    return;
                }
                told.await;
            }
        };
        let _ = tokio::time::timeout(MAX_WAIT, read).await;
    }

    fn key(group: Option<&str>, name: &str) -> ServiceKey {
        (group.map(str::to_string), name.to_string())
    }

    /// Starts recording a service; a recording already in progress goes on. `false` while one is being saved: it is
    /// about to be forgotten.
    pub fn start(&self, group: Option<&str>, name: &str) -> bool {
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        let mut active = self.active.write().unwrap();
        let recording = active
            .entry(Self::key(group, name))
            .or_insert_with(|| Recording {
                generation,
                saving: false,
                entries: Vec::new(),
                calls_of: Vec::new(),
                by_request: HashMap::new(),
                bytes: 0,
                calls: 0,
                changed: 0,
                left_out: BTreeMap::new(),
                seeds: personal::Seeds::drawn(),
                choices: personal::Choices::default(),
                going_by: Arc::default(),
                reading: Arc::default(),
            });
        !recording.saving
    }

    /// Ends the recording of a service and forgets it.
    pub fn stop(&self, group: Option<&str>, name: &str) {
        self.active.write().unwrap().remove(&Self::key(group, name));
    }

    /// Ends every recording but those of the services `kept` names.
    pub fn retain(&self, kept: impl Fn(Option<&str>, &str) -> bool) {
        self.active
            .write()
            .unwrap()
            .retain(|(g, n), _| kept(g.as_deref(), n));
    }

    /// The generation of the recording of a service and what counts its exchanges, `None` when it is not recorded. Read for every request of a
    /// service in proxy mode: a scan of the few recordings in progress, without allocating.
    fn going_by(&self, group: Option<&str>, name: &str) -> Option<(u64, Arc<()>)> {
        self.active
            .read()
            .unwrap()
            .iter()
            .find(|((g, n), _)| g.as_deref() == group && n == name)
            .map(|(_, recording)| (recording.generation, recording.going_by.clone()))
    }

    pub fn is_recording(&self, group: Option<&str>, name: &str) -> bool {
        self.going_by(group, name).is_some()
    }

    pub fn snapshot(&self, group: Option<&str>, name: &str) -> Option<Snapshot> {
        let active = self.active.read().unwrap();
        active.get(&Self::key(group, name)).map(Recording::snapshot)
    }

    /// What a recording holds, to write its rules: nothing more is recorded from here on. `None` when there is none, or
    /// when it is being saved already.
    pub fn save(&self, group: Option<&str>, name: &str) -> Option<Saving> {
        let key = Self::key(group, name);
        let mut active = self.active.write().unwrap();
        let recording = active.get_mut(&key).filter(|r| !r.saving)?;
        recording.saving = true;
        Some(Saving {
            state: self.clone(),
            snapshot: recording.snapshot(),
            key,
        })
    }

    /// Changes what the user chose for the fields of a recording. `None` when there is none, or when it is being saved.
    pub fn choose<T>(
        &self,
        group: Option<&str>,
        name: &str,
        change: impl FnOnce(&mut personal::Choices) -> T,
    ) -> Option<T> {
        let mut active = self.active.write().unwrap();
        let recording = active.get_mut(&Self::key(group, name));
        recording
            .filter(|r| !r.saving)
            .map(|recording| change(&mut recording.choices))
    }

    /// Bytes held at this moment (tests).
    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.held.load(Ordering::Relaxed)
    }

    /// What records the exchange of one request of a service, `None` while it is not recorded.
    pub fn recorder(
        &self,
        group: Option<&str>,
        name: &str,
        target: &str,
        sub_path: &str,
        path_params: &HashMap<String, String>,
    ) -> Option<Recorder> {
        let (generation, going_by) = self.going_by(group, name)?;
        Some(Recorder {
            state: self.clone(),
            key: Self::key(group, name),
            generation,
            going_by: Some(going_by),
            target: target.to_string(),
            sub_path: sub_path.to_string(),
            path_params: path_params.clone().into_iter().collect(),
            head: None,
            body: Arc::default(),
            said: false,
        })
    }

    /// Runs `change` on the recording of `key`, if it is still the one of `generation`.
    fn with(&self, key: &ServiceKey, generation: u64, change: impl FnOnce(&mut Recording)) {
        let mut active = self.active.write().unwrap();
        if let Some(recording) = active.get_mut(key).filter(|r| r.generation == generation) {
            change(recording);
        }
    }

    fn keep(&self, key: &ServiceKey, generation: u64, entry: Entry) {
        let digest = entry.digest();
        let size = entry.held.bytes;
        self.with(key, generation, |recording| {
            if recording.saving {
                *recording.left_out.entry(LeftOut::Saving).or_default() += 1;
                return;
            }
            let known = recording.by_request.get(&digest).copied();
            let replaced = known.map_or(0, |at| recording.entries[at].held.bytes);
            let bytes = recording.bytes - replaced + size;
            let full = bytes > MAX_RECORDING_BYTES
                || (known.is_none() && recording.entries.len() >= MAX_REQUESTS);
            if full {
                *recording.left_out.entry(LeftOut::Full).or_default() += 1;
                return;
            }
            recording.bytes = bytes;
            recording.calls += 1;
            match known {
                Some(at) => {
                    let before = &recording.entries[at];
                    if before.answered() != entry.answered() {
                        recording.changed += 1;
                    }
                    recording.calls_of[at] += 1;
                    // A long answer is read after a short one that came later: the last one stays.
                    if before.seq > entry.seq {
                        recording.bytes = recording.bytes - size + replaced;
                        return;
                    }
                    recording.entries[at] = Arc::new(entry);
                }
                None => {
                    recording.by_request.insert(digest, recording.entries.len());
                    recording.entries.push(Arc::new(entry));
                    recording.calls_of.push(1);
                }
            }
        });
    }
}

impl Entry {
    /// What its answer says: its status, its body, and the headers a rule keeps that tell it from another one.
    fn answered(&self) -> (u16, &str, Vec<(&str, &str)>) {
        let telling = |name: &str| match self.answer.is_empty() {
            true => {
                !CHANGING_HEADERS.contains(&name)
                    && !CALL_HEADERS.iter().any(|word| name.contains(word))
            }
            false => TELLING_HEADERS.contains(&name),
        };
        let headers = self
            .headers
            .iter()
            .filter(|(name, _)| is_kept_header(name) && telling(name))
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        (self.status, &self.answer, headers)
    }

    fn answer_type(&self) -> Option<&str> {
        let mut headers = self.headers.iter();
        let (_, value) = headers.find(|(name, _)| name.eq_ignore_ascii_case("content-type"))?;
        Some(value)
    }

    /// Whether it asked for the service's WSDL (`intercept::is_wsdl_request`).
    fn asks_wsdl(&self) -> bool {
        self.query
            .keys()
            .any(|name| name.eq_ignore_ascii_case("wsdl"))
    }

    /// What makes two requests the same one: everything a rule may read of it.
    fn digest(&self) -> [u8; 32] {
        let mut context = ring::digest::Context::new(&ring::digest::SHA256);
        // Each part after its length, each list after its count, so that no two requests give one text.
        let mut part = |text: &[u8]| {
            context.update(&(text.len() as u64).to_le_bytes());
            context.update(text);
        };
        part(self.method.as_bytes());
        let segments = crate::engine::matcher::path_segments(&self.sub_path);
        part(&segments.len().to_le_bytes());
        for segment in &segments {
            part(segment.as_bytes());
        }
        for values in [&self.path_params, &self.query] {
            part(&values.len().to_le_bytes());
            for (name, value) in values {
                part(name.as_bytes());
                part(value.as_bytes());
            }
        }
        part(&self.negotiation.len().to_le_bytes());
        for (name, value) in &self.negotiation {
            part(name.as_bytes());
            part(value.as_bytes());
        }
        part(&self.body);
        let mut digest = [0; 32];
        digest.copy_from_slice(context.finish().as_ref());
        digest
    }

    /// The request as the rules of a service read it, with the headers the recording kept.
    pub(super) fn request(&self) -> crate::engine::RequestData {
        let mut headers: HashMap<String, String> = self
            .negotiation
            .iter()
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect();
        headers.extend(
            self.content_type
                .iter()
                .map(|value| ("content-type".to_string(), value.clone())),
        );
        crate::engine::RequestData {
            tables: Default::default(),
            state: None,
            query_params: self.query.clone().into_iter().collect(),
            headers,
            body: self.body.clone(),
            content_type: self.content_type.clone(),
            path_params: self.path_params.clone().into_iter().collect(),
            method: self.method.clone(),
            remaining_path: self.sub_path.clone(),
        }
    }
}

/// The head of a request, read before it is relayed.
struct RequestHead {
    method: String,
    query: BTreeMap<String, String>,
    negotiation: BTreeMap<&'static str, String>,
    content_type: Option<String>,
    own: Option<(String, bool)>,
    /// The path asked, as the caller wrote it.
    path: String,
}

/// A body copied whole, with the bytes it counts for; the reason when it was not.
type Copied = Result<(Vec<u8>, Held), LeftOut>;

/// Records the exchange of one request (`RecordingState::recorder`): `prepare` before the relay, `record` after it.
pub struct Recorder {
    state: RecordingState,
    key: ServiceKey,
    generation: u64,
    /// Held until the recording knows what became of this exchange.
    going_by: Option<Arc<()>>,
    /// The address of the backend.
    target: String,
    sub_path: String,
    path_params: BTreeMap<String, String>,
    head: Option<RequestHead>,
    /// The request's body, once it went by whole.
    body: Arc<Mutex<Option<Copied>>>,
    /// The recording knows what became of this exchange.
    said: bool,
}

/// A caller gone before the relay had an answer: its exchange is counted like one cut later.
impl Drop for Recorder {
    fn drop(&mut self) {
        if !self.said {
            self.leave_out(LeftOut::Interrupted);
        }
    }
}

/// The value of a header as the rules read it (`intercept::extract_headers`): the last one sent.
fn text(headers: &HeaderMap, name: &str) -> Option<String> {
    let mut values = headers.get_all(name).iter();
    values
        .rfind(|value| value.to_str().is_ok())
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

/// What a text weighs in the configuration file, which indents each of its lines and escapes its control characters.
fn weight(text: &str) -> usize {
    let extra = |b: u8| match b {
        b'\n' => 24,
        b'"' | b'\\' => 1,
        0..=31 | 127 => 5,
        _ => 0,
    };
    text.len() + text.bytes().map(extra).sum::<usize>()
}

/// Whether `location` leads back to the address asked but for its final `/`. That address has two forms: the
/// backend's (`target` then `sub_path`), and Mimicway's, the one the caller follows a relative location from
/// (`own_path`, at the host `own`).
fn only_moves_the_slash(asked: &AskedAddress, location: &str) -> bool {
    let ends = if asked.own_path.ends_with('/') {
        "/"
    } else {
        ""
    };
    let mut backend = asked.target.trim_end_matches('/').to_string();
    let sub_path = asked.sub_path.trim_matches('/');
    if !sub_path.is_empty() {
        backend.push('/');
        backend.push_str(sub_path);
    }
    backend.push_str(ends);
    let mimicway = asked
        .own
        .map(|host| format!("http://{host}{}", asked.own_path));
    let leads_back = |address: String| {
        let Ok(address) = url::Url::parse(&address) else {
            return false;
        };
        let Ok(to) = address.join(location) else {
            return false;
        };
        let port = to.scheme() != address.scheme()
            || to.port_or_known_default() == address.port_or_known_default();
        to.host_str() == address.host_str()
            && port
            && to.path() != address.path()
            && to.path().trim_end_matches('/') == address.path().trim_end_matches('/')
    };
    leads_back(backend) || mimicway.is_some_and(leads_back)
}

/// The address a caller asked, as the backend and as the caller know it.
struct AskedAddress<'a> {
    target: &'a str,
    sub_path: &'a str,
    /// Mimicway's `Host`, and the path the caller asked there.
    own: Option<&'a str>,
    own_path: &'a str,
}

fn declared_length(headers: &HeaderMap) -> Option<u64> {
    text(headers, "content-length").and_then(|value| value.trim().parse().ok())
}

impl Recorder {
    /// The request to relay: the caller's, its body copied as it is read, asking the backend for its whole answer in
    /// clear (module comment).
    pub fn prepare(&mut self, req: Request<Body>) -> Request<Body> {
        let (mut parts, body) = req.into_parts();
        let query = parts
            .uri
            .query()
            .map(|q| {
                url::form_urlencoded::parse(q.as_bytes())
                    .into_owned()
                    .collect()
            })
            .unwrap_or_default();
        self.head = Some(RequestHead {
            method: parts.method.to_string(),
            query,
            negotiation: NEGOTIATION_HEADERS
                .into_iter()
                .filter(|name| !is_sensitive_header(name))
                .filter_map(|name| Some((name, text(&parts.headers, name)?)))
                .collect(),
            content_type: text(&parts.headers, "content-type"),
            own: text(&parts.headers, "host").map(|host| {
                let https = text(&parts.headers, "x-forwarded-proto").as_deref() == Some("https");
                (host, https)
            }),
            path: parts.uri.path().to_string(),
        });
        let length = declared_length(&parts.headers);
        parts.headers.insert(
            header::ACCEPT_ENCODING,
            axum::http::HeaderValue::from_static("identity"),
        );
        if matches!(parts.method, Method::GET | Method::HEAD) {
            parts.headers.remove(header::IF_NONE_MATCH);
            parts.headers.remove(header::IF_MODIFIED_SINCE);
        }
        let slot = self.body.clone();
        let copy = Copy::new(&self.state.held);
        let tee = Tee::new(body, length, copy, move |copied| {
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(copied);
        });
        Request::from_parts(parts, Body::new(tee))
    }

    /// The response of the relay, copied as the caller reads it, and recorded once it went by whole.
    pub fn record(mut self, resp: Response) -> Response {
        let relayed = resp
            .extensions()
            .get::<crate::engine::RelayedResponse>()
            .is_some();
        let (parts, body) = resp.into_parts();
        let Some(head) = &self.head else {
            return Response::from_parts(parts, body);
        };
        let encoded = parts
            .headers
            .get_all(header::CONTENT_ENCODING)
            .iter()
            .any(|value| !value.as_bytes().eq_ignore_ascii_case(b"identity"));
        let refused = if !relayed {
            Some(LeftOut::NoAnswer)
        } else if !crate::server::validation::VALID_METHODS.contains(&head.method.as_str()) {
            Some(LeftOut::Method)
        } else if matches!(parts.status.as_u16(), 206 | 304) {
            Some(LeftOut::Partial)
        } else if encoded {
            Some(LeftOut::Encoded)
        } else if parts.status.is_redirection()
            && text(&parts.headers, "location").is_some_and(|to| {
                only_moves_the_slash(
                    &AskedAddress {
                        target: &self.target,
                        sub_path: &self.sub_path,
                        own: head.own.as_ref().map(|(host, _)| host.as_str()),
                        own_path: &head.path,
                    },
                    &to,
                )
            })
        {
            Some(LeftOut::Slash)
        } else if declared_length(&parts.headers).is_some_and(|n| n > MAX_RECORDING_BYTES as u64)
            && head.method != "HEAD"
        {
            Some(LeftOut::TooLarge)
        } else {
            None
        };
        if let Some(reason) = refused {
            self.leave_out(reason);
            return Response::from_parts(parts, body);
        }
        // Without a body, the response is never read to its end: it is whole already.
        let bodiless = head.method == "HEAD" || parts.status.as_u16() == 204;
        let length = if bodiless {
            Some(0)
        } else {
            declared_length(&parts.headers)
        };
        let status = parts.status.as_u16();
        let headers: Vec<(String, String)> = parts
            .headers
            .iter()
            .filter_map(|(name, value)| {
                let value = std::str::from_utf8(value.as_bytes()).ok()?;
                Some((name.to_string(), value.to_string()))
            })
            .collect();
        let copy = Copy::new(&self.state.held);
        let tee = Tee::new(body, length, copy, move |copied| {
            let seq = self.state.answered.fetch_add(1, Ordering::Relaxed);
            // Reading a long answer takes a while, which its caller must not wait for.
            let long = matches!(&copied, Ok((answer, _)) if answer.len() > MAX_READ_AT_ONCE);
            match tokio::runtime::Handle::try_current() {
                Ok(runtime) if long => {
                    let reading = self.state.reading(&self.key, self.generation);
                    runtime.spawn_blocking(move || {
                        self.finish(seq, status, headers, copied);
                        drop(reading);
                    });
                }
                _ => self.finish(seq, status, headers, copied),
            }
        });
        Response::from_parts(parts, Body::new(tee))
    }

    fn leave_out(&mut self, reason: LeftOut) {
        self.said = true;
        self.going_by = None;
        self.state.with(&self.key, self.generation, |recording| {
            *recording.left_out.entry(reason).or_default() += 1;
        });
    }

    fn finish(mut self, seq: u64, status: u16, headers: Vec<(String, String)>, copied: Copied) {
        let request = self
            .body
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or(Err(LeftOut::Interrupted));
        let (Some(head), (body, mut held), (answer, answer_held)) = (match (request, copied) {
            (Ok(request), Ok(answer)) => (self.head.take(), request, answer),
            (Err(reason), _) | (_, Err(reason)) => return self.leave_out(reason),
        }) else {
            return;
        };
        let Ok(answer) = String::from_utf8(answer) else {
            return self.leave_out(LeftOut::NotText);
        };
        let parameters = head.query.iter().chain(&self.path_params);
        let conditions = parameters
            .map(|(k, v)| CONDITION_WEIGHT + k.len() + weight(v))
            .chain(head.negotiation.values().map(|v| v.len()));
        // The fields of a body, not read yet: no more than the signs that set one apart in each format (two values of a
        // JSON body have a comma between them), nor than a rule asks for.
        let count = |sign: u8| body.iter().filter(|b| **b == sign).count();
        let signs = (count(b',') + 1).max(count(b'<')).max(count(b'='));
        let fields = match body.is_empty() {
            true => 0,
            false => signs.min(rules::MAX_CONDITIONS),
        };
        // An end of line may be written `\n` or `%0A` there, and weigh as one in the condition that reads it.
        let written = body.iter().filter(|b| matches!(b, b'\\' | b'%')).count();
        let escaped =
            24 * written + std::str::from_utf8(&body).map_or(0, |text| weight(text) - text.len());
        let answer_type = headers
            .iter()
            .find(|(name, _)| name == "content-type")
            .map(|(_, value)| value.as_str());
        let size = RULE_WEIGHT
            + escaped
            + conditions.sum::<usize>()
            + fields * CONDITION_WEIGHT
            + headers
                .iter()
                .map(|(k, v)| HEADER_WEIGHT + k.len() + weight(v))
                .sum::<usize>()
            + (weight(&answer) - answer.len())
            + personal::weight(&answer, answer_type)
            + 2 * self.sub_path.len();
        if !held.grow(size) {
            return self.leave_out(LeftOut::Full);
        }
        held.absorb(answer_held);
        let entry = Entry {
            seq,
            method: head.method,
            sub_path: std::mem::take(&mut self.sub_path),
            path_params: std::mem::take(&mut self.path_params),
            query: head.query,
            negotiation: head.negotiation,
            content_type: head.content_type,
            body,
            status,
            headers,
            answer,
            own: head.own,
            held,
        };
        self.said = true;
        self.going_by = None;
        self.state.keep(&self.key, self.generation, entry);
    }
}

impl Held {
    /// Takes over what `other` counts.
    fn absorb(&mut self, mut other: Held) {
        self.bytes += std::mem::take(&mut other.bytes);
    }
}

/// The copy of a body in progress; the reason once it was given up, its bytes given back.
struct Copy {
    bytes: Result<(Vec<u8>, Held), LeftOut>,
}

impl Copy {
    fn new(total: &Arc<AtomicUsize>) -> Self {
        Self {
            bytes: Ok((Vec::new(), Held::new(total))),
        }
    }

    fn push(&mut self, chunk: &[u8]) {
        let Ok((bytes, held)) = &mut self.bytes else {
            return;
        };
        if bytes.len() + chunk.len() > MAX_RECORDING_BYTES {
            self.bytes = Err(LeftOut::TooLarge);
        } else if !held.grow(chunk.len()) {
            self.bytes = Err(LeftOut::Full);
        } else {
            bytes.extend_from_slice(chunk);
        }
    }
}

/// What a `Tee` calls once, with the copy of the body or why there is none.
type Done = Box<dyn FnOnce(Copied) + Send>;

/// A body that goes by unchanged while a copy of it is taken. `done` is called once: with the copy when the body ended,
/// or when the bytes its `Content-Length` announced went by (its reader then asks for nothing more); with
/// `LeftOut::Interrupted` when it failed or was dropped before.
struct Tee {
    inner: Body,
    /// Bytes still to come, when the length is known.
    left: Option<u64>,
    pending: Option<(Copy, Done)>,
}

impl Tee {
    fn new(
        inner: Body,
        length: Option<u64>,
        copy: Copy,
        done: impl FnOnce(Copied) + Send + 'static,
    ) -> Self {
        let mut tee = Self {
            left: length,
            pending: Some((copy, Box::new(done))),
            inner,
        };
        if tee.inner.is_end_stream() || tee.left == Some(0) {
            tee.end(true);
        }
        tee
    }

    fn end(&mut self, whole: bool) {
        if let Some((copy, done)) = self.pending.take() {
            done(if whole {
                copy.bytes
            } else {
                Err(LeftOut::Interrupted)
            });
        }
    }
}

impl HttpBody for Tee {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, axum::Error>>> {
        let polled = Pin::new(&mut self.inner).poll_frame(cx);
        match &polled {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    if let Some((copy, _)) = &mut self.pending {
                        copy.push(data);
                    }
                    self.left = self.left.map(|n| n.saturating_sub(data.len() as u64));
                }
                if self.left == Some(0) || self.inner.is_end_stream() {
                    self.end(true);
                }
            }
            Poll::Ready(Some(Err(_))) => self.end(false),
            // A body shorter than announced is a connection cut: the client fails on it, and so does its copy.
            Poll::Ready(None) => {
                let whole = self.left.is_none_or(|n| n == 0);
                self.end(whole);
            }
            Poll::Pending => {}
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.inner.size_hint()
    }
}

impl Drop for Tee {
    fn drop(&mut self) {
        self.end(false);
    }
}

#[cfg(test)]
mod tests;
