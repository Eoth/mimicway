// Observation of service-level proxy traffic (is_mocked=false), the input of rule suggestions
// (`server::suggestion`; see `intercept.rs::do_proxy` for where it plugs in). Two states, both in memory only,
// never in the configuration:
//
// - `ObservationToggle`: which services are observed right now, and in which mode: turned on and off by a user through
//   the API, and turned on in automatic mode by automatic mode itself for each service it creates, as part of the
//   user's observation, which it follows to manual mode. Until it is on for a service, its proxy stays pure streaming,
//   at no extra cost. In manual mode the relayed traffic is never changed; in automatic mode the relay sends the
//   application through Mimicway (`server::suggestion::links::relay`, decision 4) and `server::automatic` creates
//   services and saves rules.
// - `ObservationStore`: the exchanges (request and backend response) captured meanwhile, grouped by service, method,
//   literal path and SOAP operation, bounded twice (number of endpoints, exchanges per endpoint) so memory never grows unbounded.
//   Beside them, the relays that failed with their request (`FailedCall`), in a bounded list of their own: a failure never
//   pushes an exchange out, and suggestions never read one (a 502 written by Mimicway is not an answer of the backend).
//   Both are read back call by call through `calls` (the panel's list and the details of one call).
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, RwLock};

pub mod calls;

const DEFAULT_MAX_BODY_SIZE: usize = 16 * 1024;
const DEFAULT_MAX_BUFFER_SIZE: usize = 10 * 1024 * 1024;
const DEFAULT_SAMPLES_PER_KEY: usize = 8;
const DEFAULT_MAX_KEYS: usize = 200;
const DEFAULT_MAX_FAILED_CALLS: usize = 100;
/// Failed relays kept for one service, within `max_failed_calls()`: a caller sending calls that fail through one
/// observed service pushes out that service's oldest failures, never another service's.
pub(crate) const MAX_FAILED_CALLS_PER_SERVICE: usize = 20;
/// Distinct SOAP operations followed for one path of a service (one method): a service names a few dozen at most.
/// Past them, a new operation takes the place of the operation of that path updated least recently, as endpoints do in
/// the whole store: a caller inventing an operation per call turns one fixed path into this many endpoints at most,
/// and a real operation comes back as soon as it is called again.
pub(crate) const MAX_OPERATIONS_PER_PATH: usize = 32;

/// Largest body kept in an `ObservedExchange`, in bytes (request and response truncated separately), like
/// `request_log::max_body_size` and `message_log::max_body_size`.
pub fn max_body_size() -> usize {
    max_body_size_in(crate::settings::env)
}

fn max_body_size_in(lookup: impl Fn(&str) -> Option<String>) -> usize {
    crate::settings::number(
        lookup,
        "TRAFFIC_OBSERVATION_MAX_BODY_SIZE",
        DEFAULT_MAX_BODY_SIZE,
    )
}

/// Largest body, in bytes, that an exchange may have to be captured, judged on its Content-Length: a larger body, or
/// one of unknown size, is streamed as usual and the exchange is not observed. The same cap as the request body that
/// matching buffers (`intercept.rs`, 10 MiB).
pub fn max_buffer_size() -> usize {
    max_buffer_size_in(crate::settings::env)
}

fn max_buffer_size_in(lookup: impl Fn(&str) -> Option<String>) -> usize {
    crate::settings::number(
        lookup,
        "TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE",
        DEFAULT_MAX_BUFFER_SIZE,
    )
}

/// Exchanges kept per endpoint (service, method, path); beyond that, the oldest goes first, as in `RequestLog`.
pub fn samples_per_key() -> usize {
    samples_per_key_in(crate::settings::env)
}

fn samples_per_key_in(lookup: impl Fn(&str) -> Option<String>) -> usize {
    crate::settings::number(
        lookup,
        "TRAFFIC_OBSERVATION_SAMPLES_PER_KEY",
        DEFAULT_SAMPLES_PER_KEY,
    )
}

/// Endpoints followed at once, across all observed services; beyond that, the endpoint updated least recently makes
/// room for the new one.
pub fn max_keys() -> usize {
    max_keys_in(crate::settings::env)
}

fn max_keys_in(lookup: impl Fn(&str) -> Option<String>) -> usize {
    crate::settings::number(lookup, "TRAFFIC_OBSERVATION_MAX_KEYS", DEFAULT_MAX_KEYS)
}

/// Failed relays kept at once, across all observed services, each with its request (bodies cut at `max_body_size()`);
/// beyond that, the oldest goes first. Apart from the exchanges, so that a backend that stays down never pushes a good
/// sample out.
pub fn max_failed_calls() -> usize {
    max_failed_calls_in(crate::settings::env)
}

fn max_failed_calls_in(lookup: impl Fn(&str) -> Option<String>) -> usize {
    crate::settings::number(
        lookup,
        "TRAFFIC_OBSERVATION_MAX_FAILED_CALLS",
        DEFAULT_MAX_FAILED_CALLS,
    )
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn truncate_body(bytes: &[u8]) -> (String, bool) {
    let max = max_body_size();
    let truncated = bytes.len() > max;
    let slice = &bytes[..bytes.len().min(max)];
    (String::from_utf8_lossy(slice).into_owned(), truncated)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct ObservationKey {
    pub group_name: Option<String>,
    pub service_name: String,
    pub method: String,
    /// The literal rest of the path after the service's listen path: what a rule's sub-path is matched against, so a
    /// rule suggested from it matches the calls it comes from. `/orders/1` and `/orders/2` are two endpoints here;
    /// suggestions group them under a route pattern (`server::suggestion`).
    pub sub_path: String,
    /// The SOAP operation the request names (`suggestion::request_operation`), `None` for any other request: the
    /// operations of one address are endpoints of their own, as paths are, so that each keeps its own samples instead
    /// of the busiest one pushing the others out.
    pub operation: Option<String>,
}

/// Bytes of a side of a kept call outside its body: for the request its path, query, the parameters of its listen
/// path, its `Host` and its headers (names and values) with their media type; for the response its headers and media
/// type. Only HTTP's own limit on a head (hyper's, a few hundred KiB) bounded them before; past this bound, values are
/// cut in that order and the call is marked (`request_head_truncated`, `response_head_truncated`): it is read whole
/// nowhere (no suggestion is drawn from it, no command copied), and shown as cut.
pub(crate) const MAX_HEAD_SIZE: usize = 16 * 1024;

/// `text` cut to what `left` allows, at a character boundary; `left` lowered by what it keeps.
fn keep_within(text: &mut String, left: &mut usize) -> bool {
    if text.len() <= *left {
        *left -= text.len();
        return false;
    }
    let mut end = *left;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    *left = 0;
    true
}

/// Headers kept within `left`, by name: a header whose name does not fit is left out, a value is cut to what remains.
fn headers_within(headers: &mut HashMap<String, String>, left: &mut usize) -> bool {
    let mut names: Vec<String> = headers.keys().cloned().collect();
    names.sort();
    let mut cut = false;
    for name in names {
        if name.len() > *left {
            headers.remove(&name);
            cut = true;
            continue;
        }
        *left -= name.len();
        if let Some(value) = headers.get_mut(&name) {
            cut |= keep_within(value, left);
        }
    }
    cut
}

/// An exchange whose two sides were both buffered within `max_buffer_size()`. A partial one (a response too large
/// or of unknown size) is never stored (see `ProxyClient::forward_with_capture`).
#[derive(Debug, Clone, Serialize)]
pub struct ObservedExchange {
    /// Given by the store when it records the exchange (0 before): the order of every call kept, exchanges and failed
    /// relays together, and the identifier the API reads one call by.
    pub id: u64,
    pub timestamp: u64,
    /// The whole path the caller requested, service prefix included, as Mimicway received it; empty when not known.
    pub request_path: String,
    /// The query as the caller wrote it, `None` without `?`.
    pub request_query: Option<String>,
    pub request_query_params: HashMap<String, String>,
    pub request_headers: HashMap<String, String>,
    /// The request body as text, a byte that is not UTF-8 replaced (`from_utf8_lossy`): read it only when
    /// `request_body_utf8` holds, the rules that will match the request read its bytes.
    pub request_body: String,
    pub request_body_truncated: bool,
    /// The size of the whole request body, in bytes, before it was cut at `max_body_size()`.
    pub request_body_size: usize,
    /// Whether the whole request body was UTF-8 text. A body in another encoding (a SOAP envelope in ISO-8859-1) is not
    /// the text kept above: conditions read the bytes the mock receives, and no XPath condition reads a body that is
    /// not UTF-8 (`MatchEngine::extract_xpath`), so suggestions read no field and no operation in it.
    pub request_body_utf8: bool,
    pub request_content_type: Option<String>,
    /// The parameters the service's listen path captured (`/v1/users/{id}`), empty when it names none.
    pub request_path_params: HashMap<String, String>,
    /// Mimicway's own address as the caller reached it (the request's `Host`), when it sent one: an address of Mimicway
    /// in a response is not another backend (`suggestion::links`).
    pub request_host: Option<String>,
    /// Whether the request outside its body was cut at `MAX_HEAD_SIZE` (`bound_heads`).
    pub request_head_truncated: bool,
    pub response_status: u16,
    pub response_headers: HashMap<String, String>,
    /// Whether the response's headers were cut at `MAX_HEAD_SIZE`.
    pub response_head_truncated: bool,
    pub response_body: String,
    pub response_body_truncated: bool,
    pub response_body_size: usize,
    /// Whether the whole response body was UTF-8 text, as for the request.
    pub response_body_utf8: bool,
    pub response_content_type: Option<String>,
    /// What the relay of automatic mode changed in the response the application got (the response above is the
    /// backend's own); `None` in manual mode.
    pub rewrite: Option<crate::server::suggestion::links::relay::Rewrite>,
}

impl ObservedExchange {
    // One argument per part of the exchange, request then response, as the proxy captured them.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        request_query_params: HashMap<String, String>,
        request_headers: HashMap<String, String>,
        request_body: &[u8],
        request_content_type: Option<String>,
        response_status: u16,
        response_headers: HashMap<String, String>,
        response_body: &[u8],
        response_content_type: Option<String>,
    ) -> Self {
        let (req_body, req_truncated) = truncate_body(request_body);
        let (resp_body, resp_truncated) = truncate_body(response_body);
        Self {
            id: 0,
            timestamp: now_ms(),
            request_path: String::new(),
            request_query: None,
            request_query_params,
            request_headers: crate::server::redaction::redact_headers(&request_headers),
            request_body: req_body,
            request_body_truncated: req_truncated,
            request_body_size: request_body.len(),
            request_body_utf8: std::str::from_utf8(request_body).is_ok(),
            request_content_type,
            request_path_params: HashMap::new(),
            request_host: None,
            request_head_truncated: false,
            response_status,
            response_head_truncated: false,
            response_headers: crate::server::redaction::redact_headers(&response_headers),
            response_body: resp_body,
            response_body_truncated: resp_truncated,
            response_body_size: response_body.len(),
            response_body_utf8: std::str::from_utf8(response_body).is_ok(),
            response_content_type,
            rewrite: None,
        }
    }
}

impl ObservedExchange {
    /// Cuts each side outside its body to `MAX_HEAD_SIZE` (see there), and marks a side cut. The query parameters are
    /// read again from a query that was cut, so that they never say more than the query kept.
    pub(crate) fn bound_heads(&mut self) {
        let mut left = MAX_HEAD_SIZE;
        let mut cut = keep_within(&mut self.request_path, &mut left);
        let mut query_cut = false;
        if let Some(query) = &mut self.request_query {
            query_cut = keep_within(query, &mut left);
        }
        if query_cut {
            self.request_query_params =
                url::form_urlencoded::parse(self.request_query.as_deref().unwrap_or("").as_bytes())
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect();
        }
        cut |= query_cut;
        cut |= headers_within(&mut self.request_path_params, &mut left);
        if let Some(host) = &mut self.request_host {
            cut |= keep_within(host, &mut left);
        }
        if let Some(content_type) = &mut self.request_content_type {
            cut |= keep_within(content_type, &mut left);
        }
        cut |= headers_within(&mut self.request_headers, &mut left);
        self.request_head_truncated |= cut;

        let mut left = MAX_HEAD_SIZE;
        let mut cut = false;
        if let Some(content_type) = &mut self.response_content_type {
            cut |= keep_within(content_type, &mut left);
        }
        cut |= headers_within(&mut self.response_headers, &mut left);
        self.response_head_truncated |= cut;
    }
}

/// A relay of an observed service that got no response to hand back, kept with the request as it was buffered.
#[derive(Debug, Clone)]
pub struct FailedCall {
    pub group_name: Option<String>,
    pub service_name: String,
    pub method: String,
    /// The SOAP operation the request names, as for an exchange's endpoint.
    pub operation: Option<String>,
    /// The request, in an exchange whose response side is empty (status 0, no header, no body): the relay got none.
    /// It never enters an endpoint, so suggestions never read it.
    pub request: ObservedExchange,
    pub cause: crate::engine::FailureCause,
    /// The HTTP client's own words for the failure, without the URL.
    pub detail: Option<String>,
    /// What Mimicway answered the caller instead (502, or 504 after a timeout).
    pub status: u16,
    /// The URL the relay aimed at, its credentials removed, without the query.
    pub target: String,
}

#[derive(Default)]
struct Bucket {
    /// The endpoint's place in `key_order`: the sequence number of its last update.
    seq: u64,
    exchanges: VecDeque<ObservedExchange>,
}

impl ObservationInner {
    fn next_id(&mut self, group: Option<&str>, name: &str) -> u64 {
        let next = self
            .next_ids
            .entry((group.map(str::to_string), name.to_string()))
            .or_insert(0);
        *next += 1;
        *next - 1
    }
}

#[derive(Default)]
struct ObservationInner {
    buckets: HashMap<ObservationKey, Bucket>,
    // Endpoints by last update (first = least recent), to evict when `max_keys()` is reached. Recording an exchange
    // moves its endpoint to a new, larger sequence number, found through its bucket: no scan of the order.
    key_order: BTreeMap<u64, ObservationKey>,
    next_seq: u64,
    /// The next identifier of a call of each service, exchange or failure: in the order its calls came, and telling
    /// nothing of the other services (how many calls they had). Forgotten with the service's calls.
    next_ids: HashMap<ServiceKey, u64>,
    /// Failed relays by service, oldest first, each with its sequence number: `MAX_FAILED_CALLS_PER_SERVICE` of one
    /// service at most, so that neither counting a service's nor dropping its oldest scans the others.
    failures: HashMap<ServiceKey, VecDeque<(u64, FailedCall)>>,
    /// Every failed relay by sequence number (first = oldest), `max_failed_calls()` at most, to drop the oldest of all.
    failure_order: BTreeMap<u64, ServiceKey>,
}

/// The bounded store of observed exchanges, by service, method and path (see the top of this file for both bounds).
#[derive(Clone)]
pub struct ObservationStore {
    inner: Arc<RwLock<ObservationInner>>,
}

impl ObservationStore {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(ObservationInner::default())),
        }
    }

    pub fn record(&self, key: ObservationKey, exchange: ObservedExchange) {
        self.record_within(key, exchange, max_keys(), samples_per_key());
    }

    /// `record` with its two bounds given, so that tests and the scale test (`scale_probe`) can set them without changing
    /// the environment.
    pub(crate) fn record_within(
        &self,
        key: ObservationKey,
        exchange: ObservedExchange,
        max_keys: usize,
        samples_per_key: usize,
    ) {
        self.record_within_if(key, exchange, max_keys, samples_per_key, || true);
    }

    /// `record_within`, only if `accept` holds once the store is locked: nothing that forgets a service can come
    /// between the check and the recording (`ObservationState::record`).
    fn record_within_if(
        &self,
        mut key: ObservationKey,
        mut exchange: ObservedExchange,
        max_keys: usize,
        samples_per_key: usize,
        accept: impl FnOnce() -> bool,
    ) {
        exchange.bound_heads();
        // The endpoint's path is a part of the request's path: the same bound, so that a key never holds more.
        let mut left = MAX_HEAD_SIZE;
        exchange.request_head_truncated |= keep_within(&mut key.sub_path, &mut left);
        let mut guard = self.inner.write().unwrap();
        if !accept() {
            return;
        }
        let inner = &mut *guard;
        let seq = inner.next_seq;
        inner.next_seq += 1;
        exchange.id = inner.next_id(key.group_name.as_deref(), &key.service_name);

        // A new operation of a path that already has `MAX_OPERATIONS_PER_PATH`: the operation of that path updated least
        // recently leaves its place. Counted over the endpoints followed, `max_keys` at most, and only when the endpoint
        // is new.
        if key.operation.is_some() && !inner.buckets.contains_key(&key) {
            let operations: Vec<(u64, &ObservationKey)> = inner
                .buckets
                .iter()
                .filter(|(k, _)| {
                    k.operation.is_some()
                        && k.sub_path == key.sub_path
                        && k.method == key.method
                        && k.service_name == key.service_name
                        && k.group_name == key.group_name
                })
                .map(|(k, bucket)| (bucket.seq, k))
                .collect();
            if operations.len() >= MAX_OPERATIONS_PER_PATH
                && let Some(&(oldest, _)) = operations.iter().min_by_key(|(seq, _)| *seq)
                && let Some(evicted) = inner.key_order.remove(&oldest)
            {
                inner.buckets.remove(&evicted);
            }
        }

        let bucket = match inner.buckets.get_mut(&key) {
            Some(bucket) => {
                inner.key_order.remove(&bucket.seq);
                inner.key_order.insert(seq, key);
                bucket.seq = seq;
                bucket
            }
            None => {
                if inner.buckets.len() >= max_keys
                    && let Some((_, evicted)) = inner.key_order.pop_first()
                {
                    inner.buckets.remove(&evicted);
                }
                inner.key_order.insert(seq, key.clone());
                inner.buckets.entry(key).or_insert(Bucket {
                    seq,
                    exchanges: VecDeque::new(),
                })
            }
        };
        if bucket.exchanges.len() >= samples_per_key {
            bucket.exchanges.pop_front();
        }
        bucket.exchanges.push_back(exchange);
    }

    pub fn record_failure(&self, call: FailedCall) {
        self.record_failure_within(call, max_failed_calls());
    }

    /// `record_failure` with its bound given, like `record_within`. The exchanges are never touched.
    pub(crate) fn record_failure_within(&self, call: FailedCall, max_failed_calls: usize) {
        self.record_failure_within_if(call, max_failed_calls, || true);
    }

    fn record_failure_within_if(
        &self,
        mut call: FailedCall,
        max_failed_calls: usize,
        accept: impl FnOnce() -> bool,
    ) {
        if max_failed_calls == 0 {
            return;
        }
        call.request.bound_heads();
        let mut left = MAX_HEAD_SIZE;
        if let Some(operation) = &mut call.operation {
            call.request.request_head_truncated |= keep_within(operation, &mut left);
        }
        // The target holds the path of the request after the service's own.
        let mut left = MAX_HEAD_SIZE;
        call.request.request_head_truncated |= keep_within(&mut call.target, &mut left);
        let mut guard = self.inner.write().unwrap();
        if !accept() {
            return;
        }
        let inner = &mut *guard;
        call.request.id = inner.next_id(call.group_name.as_deref(), &call.service_name);
        let seq = inner.next_seq;
        inner.next_seq += 1;
        let service: ServiceKey = (call.group_name.clone(), call.service_name.clone());
        let own = inner.failures.get(&service).map_or(0, VecDeque::len);
        if own >= MAX_FAILED_CALLS_PER_SERVICE.min(max_failed_calls) {
            if let Some((oldest, _)) = inner
                .failures
                .get_mut(&service)
                .and_then(VecDeque::pop_front)
            {
                inner.failure_order.remove(&oldest);
            }
        } else if inner.failure_order.len() >= max_failed_calls
            && let Some((_, owner)) = inner.failure_order.pop_first()
            && let Some(theirs) = inner.failures.get_mut(&owner)
        {
            theirs.pop_front();
            if theirs.is_empty() {
                inner.failures.remove(&owner);
            }
        }
        inner.failure_order.insert(seq, service.clone());
        inner
            .failures
            .entry(service)
            .or_default()
            .push_back((seq, call));
    }

    /// The calls kept for a service, exchanges and failed relays together, the most recent first.
    pub fn calls(&self, group: Option<&str>, service_name: &str) -> Vec<calls::CallSummary> {
        let inner = self.inner.read().unwrap();
        let exchanges = inner
            .buckets
            .iter()
            .filter(|(k, _)| k.group_name.as_deref() == group && k.service_name == service_name)
            .flat_map(|(key, bucket)| {
                bucket
                    .exchanges
                    .iter()
                    .map(move |e| calls::CallSummary::of_exchange(key, e))
            });
        let service: ServiceKey = (group.map(str::to_string), service_name.to_string());
        let failures = inner
            .failures
            .get(&service)
            .into_iter()
            .flatten()
            .map(|(_, f)| calls::CallSummary::of_failure(f));
        let mut list: Vec<calls::CallSummary> = exchanges.chain(failures).collect();
        list.sort_unstable_by_key(|call| std::cmp::Reverse(call.id));
        list
    }

    /// One call kept for a service, whole as it was kept; `None` when no call of that service has this identifier (any
    /// more).
    pub fn call(
        &self,
        group: Option<&str>,
        service_name: &str,
        id: u64,
    ) -> Option<calls::CallDetail> {
        let inner = self.inner.read().unwrap();
        let exchange = inner
            .buckets
            .iter()
            .filter(|(k, _)| k.group_name.as_deref() == group && k.service_name == service_name)
            .find_map(|(key, bucket)| {
                let exchange = bucket.exchanges.iter().find(|e| e.id == id)?;
                Some(calls::CallDetail::of_exchange(key, exchange))
            });
        exchange.or_else(|| {
            let service: ServiceKey = (group.map(str::to_string), service_name.to_string());
            inner
                .failures
                .get(&service)?
                .iter()
                .find(|(_, f)| f.request.id == id)
                .map(|(_, f)| calls::CallDetail::of_failure(f))
        })
    }

    /// The exchanges kept for an endpoint, oldest first; empty for an unknown endpoint.
    pub fn observations(&self, key: &ObservationKey) -> Vec<ObservedExchange> {
        let inner = self.inner.read().unwrap();
        inner
            .buckets
            .get(key)
            .map(|b| b.exchanges.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// How many endpoints are followed (diagnosis, tests).
    pub fn key_count(&self) -> usize {
        self.inner.read().unwrap().buckets.len()
    }

    /// Forgets every call kept for a service, exchanges and failed relays, and only those.
    pub fn forget_service(&self, group: Option<&str>, service_name: &str) {
        let mut guard = self.inner.write().unwrap();
        let inner = &mut *guard;
        let belongs =
            |k: &ObservationKey| k.group_name.as_deref() == group && k.service_name == service_name;
        inner.buckets.retain(|k, _| !belongs(k));
        inner.key_order.retain(|_, k| !belongs(k));
        let theirs = |(g, n): &ServiceKey| g.as_deref() == group && n == service_name;
        inner.failures.retain(|k, _| !theirs(k));
        inner.failure_order.retain(|_, k| !theirs(k));
        inner
            .next_ids
            .retain(|(g, n), _| !(g.as_deref() == group && n == service_name));
    }

    pub fn clear(&self) {
        *self.inner.write().unwrap() = ObservationInner::default();
    }

    /// Keeps the calls of the services `kept` names (group, name), and forgets every other one.
    pub fn retain_services(&self, kept: impl Fn(Option<&str>, &str) -> bool) {
        let mut guard = self.inner.write().unwrap();
        let inner = &mut *guard;
        inner
            .buckets
            .retain(|k, _| kept(k.group_name.as_deref(), &k.service_name));
        inner
            .key_order
            .retain(|_, k| kept(k.group_name.as_deref(), &k.service_name));
        inner.failures.retain(|(g, n), _| kept(g.as_deref(), n));
        inner
            .failure_order
            .retain(|_, (g, n)| kept(g.as_deref(), n));
        inner.next_ids.retain(|(g, n), _| kept(g.as_deref(), n));
    }

    /// Every endpoint followed for a service, so that suggestions (`server::suggestion`) know which method and path to
    /// examine.
    pub fn keys_for_service(&self, group: Option<&str>, service_name: &str) -> Vec<ObservationKey> {
        let inner = self.inner.read().unwrap();
        inner
            .buckets
            .keys()
            .filter(|k| k.group_name.as_deref() == group && k.service_name == service_name)
            .cloned()
            .collect()
    }
}

impl Default for ObservationStore {
    fn default() -> Self {
        Self::new()
    }
}

/// A service's identity (group name, name), as `service_matches` in api.rs defines it.
pub(crate) type ServiceKey = (Option<String>, String);

/// How a service is observed (decision 4, `decisions/0004-automatic-observation-rewrites-the-relayed-addresses.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ObservationMode {
    /// The relayed traffic is never changed; nothing is created without a click.
    #[default]
    Manual,
    /// The relay replaces, in the responses, the addresses that a service of Mimicway reaches as written by that
    /// service's address (`server::suggestion::links::relay`); a proxy service is created in front of each address no
    /// service reaches, and the suggested rules are saved (`server::automatic`).
    Automatic,
}

/// A service under observation: the generation it was turned on with, and its mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observed {
    pub generation: u64,
    pub mode: ObservationMode,
}

/// Who turned automatic mode on, when authentication is on: automatic mode lasts while they may create a service in
/// the service's group (`ObservationState::follow`), and each service it creates is checked against that right again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub username: String,
    /// The same, as the audit log names them.
    pub who: crate::store::audit::Who,
    pub super_admin: bool,
}

impl Owner {
    /// Whether this owner may create a service in `group` of `config`, as `check_service_scope` (api.rs) judges it:
    /// a super-admin anywhere, a group admin in their group, nobody else, and outside any group super-admins only.
    pub fn may_create_in(&self, config: &crate::models::MockConfig, group: Option<&str>) -> bool {
        self.super_admin
            || group.is_some_and(|group| {
                let mut groups = config.groups.iter();
                groups.any(|g| g.name == group && g.admins.contains(&self.username))
            })
    }
}

/// A service's observation: its generation and mode, and in automatic mode who turned it on (with authentication on)
/// and the service whose automatic observation it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watch {
    pub observed: Observed,
    pub owner: Option<Owner>,
    /// In automatic mode, the service a user turned automatic mode on for: itself, or for a service automatic mode
    /// created, the service whose observation created it, and so on up. What one observation may create is counted
    /// against it (`server::automatic::MAX_SERVICES_PER_OBSERVATION`). `None` in manual mode.
    pub root: Option<crate::models::ObservationRef>,
}

/// The services under observation, turned on and off by a user; automatic mode also turns it on, in automatic mode,
/// for each service it creates. Each time observation is turned on for a service it gets a generation of its own, drawn
/// from one counter: a relay reads it when it starts, and what it captured is kept only if the generation is still the
/// same when it ends (`ObservationState::record`), so that a relay still running when observation stopped, or started
/// again, keeps nothing. Changing the mode of a service already observed keeps its generation, and so what was observed.
#[derive(Clone)]
pub struct ObservationToggle {
    active: Arc<RwLock<HashMap<ServiceKey, Watch>>>,
    next_generation: Arc<std::sync::atomic::AtomicU64>,
}

impl ObservationToggle {
    pub fn new() -> Self {
        Self {
            active: Arc::new(RwLock::new(HashMap::new())),
            next_generation: Arc::default(),
        }
    }

    fn key(group: Option<&str>, name: &str) -> ServiceKey {
        (group.map(|g| g.to_string()), name.to_string())
    }

    /// Turns observation on in `mode`; a service already observed keeps its generation and takes `mode`.
    pub fn enable(&self, group: Option<&str>, name: &str, mode: ObservationMode) {
        self.enable_by(group, name, mode, None);
    }

    /// `enable`, remembering who turned automatic mode on (`None` without authentication, or in manual mode). A service
    /// turned to automatic mode by a user is the root of its own automatic observation, unless it already was in
    /// automatic mode: it then keeps its root.
    pub fn enable_by(
        &self,
        group: Option<&str>,
        name: &str,
        mode: ObservationMode,
        owner: Option<Owner>,
    ) {
        let own_root = crate::models::ObservationRef {
            name: name.to_string(),
            group_name: group.map(str::to_string),
        };
        self.put(group, name, mode, owner, own_root, false);
    }

    /// Observes in automatic mode a service that automatic mode created, as part of the automatic observation of
    /// `root`, for `owner`.
    pub fn enable_created(
        &self,
        group: Option<&str>,
        name: &str,
        owner: Option<Owner>,
        root: crate::models::ObservationRef,
    ) {
        self.put(group, name, ObservationMode::Automatic, owner, root, true);
    }

    /// `enable_by` and `enable_created`: `replace_root` gives an automatic observation `root` even when it had one.
    fn put(
        &self,
        group: Option<&str>,
        name: &str,
        mode: ObservationMode,
        owner: Option<Owner>,
        root: crate::models::ObservationRef,
        replace_root: bool,
    ) {
        let generation = self
            .next_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let automatic = mode == ObservationMode::Automatic;
        let owner = owner.filter(|_| automatic);
        let mut active = self.active.write().unwrap();
        active
            .entry(Self::key(group, name))
            .and_modify(|watch| {
                watch.observed.mode = mode;
                watch.owner = owner.clone();
                watch.root = match watch.root.take() {
                    Some(kept) if automatic && !replace_root => Some(kept),
                    _ => automatic.then(|| root.clone()),
                };
            })
            .or_insert_with(|| Watch {
                observed: Observed { generation, mode },
                owner,
                root: automatic.then_some(root),
            });
        Self::settle(&mut active);
    }

    /// Returns to manual mode every observation whose root is no longer an automatic observation of its own: a service
    /// automatic mode created is observed in automatic mode only while the observation it belongs to is, whatever ended
    /// it (stopped, switched to manual mode, its service deleted or renamed, its owner's right gone). Run under the
    /// switch's lock after every change, so that a service created by a relay that ends after its observation did is
    /// never left in automatic mode.
    fn settle(active: &mut HashMap<ServiceKey, Watch>) {
        let alive: Vec<crate::models::ObservationRef> = active
            .iter()
            .filter(|((group, name), watch)| {
                watch.observed.mode == ObservationMode::Automatic
                    && watch
                        .root
                        .as_ref()
                        .is_some_and(|r| r.group_name == *group && r.name == *name)
            })
            .filter_map(|(_, watch)| watch.root.clone())
            .collect();
        for watch in active.values_mut() {
            if watch.root.as_ref().is_some_and(|r| !alive.contains(r)) {
                watch.observed.mode = ObservationMode::Manual;
                watch.owner = None;
                watch.root = None;
            }
        }
    }

    /// Returns to manual mode every automatic observation whose owner may no longer create a service in its group,
    /// as `allowed` (owner, group) says.
    fn demote(&self, allowed: impl Fn(&Owner, Option<&str>) -> bool) {
        let mut active = self.active.write().unwrap();
        for ((group, _), watch) in active.iter_mut() {
            if let Some(who) = &watch.owner
                && !allowed(who, group.as_deref())
            {
                watch.observed.mode = ObservationMode::Manual;
                watch.owner = None;
                watch.root = None;
            }
        }
        Self::settle(&mut active);
    }

    /// Returns to manual mode every service observed as part of the automatic observation of `root`: when a user
    /// switches that service to manual mode, or stops observing it, nothing more is created for it.
    pub fn demote_observation(&self, root: &crate::models::ObservationRef) {
        for watch in self.active.write().unwrap().values_mut() {
            if watch.root.as_ref() == Some(root) {
                watch.observed.mode = ObservationMode::Manual;
                watch.owner = None;
                watch.root = None;
            }
        }
    }

    pub fn disable(&self, group: Option<&str>, name: &str) {
        let mut active = self.active.write().unwrap();
        active.remove(&Self::key(group, name));
        Self::settle(&mut active);
    }

    /// The generation of a service's observation, `None` when it is not observed, without allocating: called on every
    /// request of a service-level proxy, observed or not. A linear scan rather than a lookup, which would need a
    /// `(Option<String>, String)` key built per call; users observe a handful of services at most.
    pub fn generation(&self, group: Option<&str>, name: &str) -> Option<u64> {
        self.observed(group, name).map(|o| o.generation)
    }

    /// A service's observation, its owner and its root, `None` when it is not observed: what a refused change puts back
    /// (`restore`), and what automatic mode reads before it creates or saves anything.
    pub fn watch(&self, group: Option<&str>, name: &str) -> Option<Watch> {
        self.active
            .read()
            .unwrap()
            .get(&Self::key(group, name))
            .cloned()
    }

    /// Puts back a service's observation as `watch` had it, generation included, or stops it for `None`.
    pub fn restore(&self, group: Option<&str>, name: &str, watch: Option<Watch>) {
        let mut active = self.active.write().unwrap();
        match watch {
            Some(watch) => active.insert(Self::key(group, name), watch),
            None => active.remove(&Self::key(group, name)),
        };
        Self::settle(&mut active);
    }

    /// `generation`, with the mode: what a relay reads when it starts.
    pub fn observed(&self, group: Option<&str>, name: &str) -> Option<Observed> {
        self.active
            .read()
            .unwrap()
            .iter()
            .find(|((g, n), _)| g.as_deref() == group && n == name)
            .map(|(_, watch)| watch.observed)
    }

    pub fn is_enabled(&self, group: Option<&str>, name: &str) -> bool {
        self.generation(group, name).is_some()
    }

    /// The services under observation, with their observation (status API, diagnosis).
    pub fn active_services(&self) -> Vec<(ServiceKey, Watch)> {
        self.active
            .read()
            .unwrap()
            .iter()
            .map(|(key, watch)| (key.clone(), watch.clone()))
            .collect()
    }

    /// When the whole configuration is replaced: otherwise a service created again afterwards would start out observed.
    pub fn clear_all(&self) {
        self.active.write().unwrap().clear();
    }

    /// Keeps observing the services `kept` names (group, name), and stops every other one.
    pub fn retain(&self, kept: impl Fn(Option<&str>, &str) -> bool) {
        let mut active = self.active.write().unwrap();
        active.retain(|(g, n), _| kept(g.as_deref(), n));
        Self::settle(&mut active);
    }
}

impl Default for ObservationToggle {
    fn default() -> Self {
        Self::new()
    }
}

/// Both observation states in one `AppState` field, like `messaging::MessagingState`, with what automatic mode keeps
/// beside them (`server::automatic`) and the recordings (`server::recording`).
#[derive(Clone)]
pub struct ObservationState {
    pub toggle: ObservationToggle,
    pub store: ObservationStore,
    pub automatic: crate::server::automatic::AutomaticState,
    /// The recordings in progress, which follow the identity of their service as observation does.
    pub recording: crate::server::recording::RecordingState,
    /// What stands for the personal values in the suggested rules (`recording::suggested`): drawn when the server starts
    /// and never written, one for all the services, so that a customer keeps one fake name along a chain of them, and the
    /// rules automatic mode saves stay the same from one call to the next.
    pub seeds: crate::server::recording::personal::Seeds,
}

impl ObservationState {
    pub fn new() -> Self {
        Self {
            toggle: ObservationToggle::new(),
            store: ObservationStore::new(),
            automatic: Default::default(),
            recording: Default::default(),
            seeds: crate::server::recording::personal::Seeds::drawn(),
        }
    }

    /// Stops observing a service and forgets what was observed, when a user turns observation off (a change of the
    /// configuration goes through `follow`): suggestions only ever read the traffic observed since observation was
    /// last turned on, and a service created later under the same name never inherits another one's traffic.
    pub fn stop(&self, group: Option<&str>, name: &str) {
        self.toggle.disable(group, name);
        self.store.forget_service(group, name);
        self.automatic.forget(group, name);
    }

    /// `stop` for every service, when the whole configuration is reset.
    pub fn stop_all(&self) {
        self.toggle.clear_all();
        self.store.clear();
        self.automatic.retain(|_, _| false);
        self.recording.retain(|_, _| false);
    }

    /// The exchanges observed for a service, by endpoint, nothing while it is not observed, and without the calls cut
    /// at `MAX_HEAD_SIZE` (read whole nowhere: their values may be the start of what was sent): what suggestions and
    /// the list of backends read.
    pub fn endpoints(
        &self,
        group: Option<&str>,
        name: &str,
    ) -> Vec<(ObservationKey, Vec<ObservedExchange>)> {
        // A service no longer observed reads nothing, whatever a relay still running may have left.
        if !self.toggle.is_enabled(group, name) {
            return Vec::new();
        }
        self.store
            .keys_for_service(group, name)
            .into_iter()
            .map(|key| {
                let mut observations = self.store.observations(&key);
                observations.retain(|e| !e.request_head_truncated && !e.response_head_truncated);
                (key, observations)
            })
            .filter(|(_, observations)| !observations.is_empty())
            .collect()
    }

    /// Keeps an exchange of a relay that started while observation had `generation`, only if it still has: the store is
    /// locked while the switch is read, and turning observation off forgets the store after the switch, so a relay
    /// that ends after observation stopped, or started again, keeps nothing. Lock order: store, then switch; nothing
    /// holds the switch while it waits for the store.
    pub fn record(&self, key: ObservationKey, exchange: ObservedExchange, generation: u64) {
        let (group, name) = (key.group_name.clone(), key.service_name.clone());
        self.store
            .record_within_if(key, exchange, max_keys(), samples_per_key(), || {
                self.toggle.generation(group.as_deref(), &name) == Some(generation)
            });
    }

    /// `record` for a relay that failed.
    pub fn record_failure(&self, call: FailedCall, generation: u64) {
        let (group, name) = (call.group_name.clone(), call.service_name.clone());
        self.store
            .record_failure_within_if(call, max_failed_calls(), || {
                self.toggle.generation(group.as_deref(), &name) == Some(generation)
            });
    }

    /// Follows a change of the configuration, whatever made it (`MockStore::on_change`): a service whose identity
    /// (group, name) is gone, renamed, moved, deleted, or left out of its group when the group is renamed or deleted,
    /// stops being observed and its calls are forgotten, under that identity and under any new one; a replacement of
    /// the whole configuration (import, restore, reset) forgets everything. A service created later under an identity
    /// that was forgotten starts out unobserved, with nothing of the traffic of the one before.
    pub fn follow(&self, change: crate::store::ConfigChange<'_>) {
        match change {
            crate::store::ConfigChange::Replaced(_) => self.stop_all(),
            crate::store::ConfigChange::Edited { after, .. } => {
                let exists = |group: Option<&str>, name: &str| {
                    after
                        .services
                        .iter()
                        .any(|s| s.group_name.as_deref() == group && s.name == name)
                };
                self.toggle.retain(exists);
                self.store.retain_services(exists);
                self.automatic.retain(exists);
                self.recording.retain(exists);
                // The right that turned automatic mode on (`check_service_scope`), read again in the new configuration.
                self.toggle
                    .demote(|owner, group| owner.may_create_in(after, group));
            }
        }
    }
}

impl Default for ObservationState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::vars;

    fn sample_key(path: &str) -> ObservationKey {
        ObservationKey {
            group_name: None,
            service_name: "svc".into(),
            method: "GET".into(),
            sub_path: path.into(),
            operation: None,
        }
    }

    fn sample_exchange(body: &[u8]) -> ObservedExchange {
        ObservedExchange::new(
            HashMap::new(),
            HashMap::new(),
            body,
            Some("application/json".into()),
            200,
            HashMap::new(),
            body,
            Some("application/json".into()),
        )
    }

    #[test]
    fn toggle_starts_disabled() {
        let toggle = ObservationToggle::new();
        assert!(!toggle.is_enabled(None, "svc"));
    }

    #[test]
    fn toggle_enable_disable_round_trip() {
        let toggle = ObservationToggle::new();
        toggle.enable(None, "svc", ObservationMode::Manual);
        assert!(toggle.is_enabled(None, "svc"));
        toggle.disable(None, "svc");
        assert!(!toggle.is_enabled(None, "svc"));
    }

    #[test]
    fn toggle_distinguishes_group_scope() {
        let toggle = ObservationToggle::new();
        toggle.enable(Some("teamA"), "svc", ObservationMode::Manual);
        assert!(toggle.is_enabled(Some("teamA"), "svc"));
        assert!(!toggle.is_enabled(None, "svc"));
        assert!(!toggle.is_enabled(Some("teamB"), "svc"));
    }

    #[test]
    fn toggle_active_services_lists_enabled_only() {
        let toggle = ObservationToggle::new();
        toggle.enable(None, "svc-a", ObservationMode::Manual);
        toggle.enable(Some("g"), "svc-b", ObservationMode::Automatic);
        let mut active: Vec<_> = toggle
            .active_services()
            .into_iter()
            .map(|(key, watch)| (key, watch.observed.mode))
            .collect();
        active.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            active,
            vec![
                ((None, "svc-a".to_string()), ObservationMode::Manual),
                (
                    (Some("g".to_string()), "svc-b".to_string()),
                    ObservationMode::Automatic
                )
            ]
        );
    }

    #[test]
    fn an_observation_read_by_watch_is_put_back_whole_by_restore() {
        let toggle = ObservationToggle::new();
        let alice = Owner {
            username: "alice".into(),
            who: crate::store::audit::Who::User("alice".into()),
            super_admin: false,
        };
        let carol = Owner {
            username: "carol".into(),
            who: crate::store::audit::Who::User("carol".into()),
            super_admin: false,
        };
        assert_eq!(toggle.watch(None, "svc"), None);
        toggle.enable_by(None, "svc", ObservationMode::Automatic, Some(alice.clone()));
        let before = toggle.watch(None, "svc").unwrap();
        assert_eq!(before.owner, Some(alice.clone()));
        let own_root = crate::models::ObservationRef {
            name: "svc".into(),
            group_name: None,
        };
        assert_eq!(before.root, Some(own_root.clone()));
        toggle.enable_by(None, "svc", ObservationMode::Automatic, Some(carol));
        toggle.restore(None, "svc", Some(before.clone()));
        assert_eq!(toggle.watch(None, "svc"), Some(before));
        toggle.enable_by(None, "svc", ObservationMode::Manual, Some(alice));
        let manual = toggle.watch(None, "svc").unwrap();
        assert_eq!(manual.owner, None, "manual mode has no owner");
        assert_eq!(manual.root, None, "nor an observation it belongs to");
        toggle.restore(None, "svc", None);
        assert_eq!(toggle.watch(None, "svc"), None);
    }

    #[test]
    fn a_service_automatic_mode_created_belongs_to_its_observation_until_that_one_is_switched_to_manual()
     {
        let toggle = ObservationToggle::new();
        let root = crate::models::ObservationRef {
            name: "directory".into(),
            group_name: Some("g".into()),
        };
        toggle.enable(Some("g"), "directory", ObservationMode::Automatic);
        toggle.enable_created(Some("g"), "orders", None, root.clone());
        toggle.enable(Some("g"), "other", ObservationMode::Automatic);
        assert_eq!(
            toggle.watch(Some("g"), "orders").unwrap().root,
            Some(root.clone())
        );
        // Turned to automatic mode again by a user, a service keeps the observation it belongs to.
        toggle.enable(Some("g"), "orders", ObservationMode::Automatic);
        assert_eq!(
            toggle.watch(Some("g"), "orders").unwrap().root,
            Some(root.clone())
        );
        toggle.demote_observation(&root);
        for name in ["directory", "orders"] {
            let watch = toggle.watch(Some("g"), name).unwrap();
            assert_eq!(watch.observed.mode, ObservationMode::Manual, "{name}");
            assert_eq!(watch.root, None, "{name}");
        }
        let other = toggle.watch(Some("g"), "other").unwrap();
        assert_eq!(
            other.observed.mode,
            ObservationMode::Automatic,
            "another observation is left alone"
        );
    }

    #[test]
    fn the_services_an_observation_created_return_to_manual_mode_whenever_it_ends() {
        let root = crate::models::ObservationRef {
            name: "directory".into(),
            group_name: Some("g".into()),
        };
        let mode = |toggle: &ObservationToggle, name: &str| {
            toggle.watch(Some("g"), name).map(|w| w.observed.mode)
        };
        let start = || {
            let toggle = ObservationToggle::new();
            toggle.enable(Some("g"), "directory", ObservationMode::Automatic);
            toggle.enable_created(Some("g"), "orders", None, root.clone());
            toggle
        };
        // Stopped by a user.
        let toggle = start();
        toggle.disable(Some("g"), "directory");
        assert_eq!(mode(&toggle, "orders"), Some(ObservationMode::Manual));
        // Gone with the service, deleted or renamed (`follow`).
        let toggle = start();
        toggle.retain(|_, name| name != "directory");
        assert_eq!(mode(&toggle, "orders"), Some(ObservationMode::Manual));
        // Switched to manual mode, by a user or because its owner lost the right.
        let toggle = start();
        toggle.enable(Some("g"), "directory", ObservationMode::Manual);
        assert_eq!(mode(&toggle, "orders"), Some(ObservationMode::Manual));
        // A service created by a relay that ends after the observation did is observed in manual mode only.
        let toggle = start();
        toggle.disable(Some("g"), "directory");
        toggle.enable_created(Some("g"), "stock", None, root.clone());
        assert_eq!(mode(&toggle, "stock"), Some(ObservationMode::Manual));
        assert_eq!(toggle.watch(Some("g"), "stock").unwrap().root, None);
    }

    #[test]
    fn changing_the_mode_of_an_observed_service_keeps_its_generation_and_what_it_observed() {
        let state = ObservationState::new();
        state.toggle.enable(None, "svc", ObservationMode::Manual);
        let first = state.toggle.observed(None, "svc").unwrap();
        assert_eq!(first.mode, ObservationMode::Manual);
        state.record(sample_key("/a"), sample_exchange(b"kept"), first.generation);

        state.toggle.enable(None, "svc", ObservationMode::Automatic);
        let now = state.toggle.observed(None, "svc").unwrap();
        assert_eq!(now.generation, first.generation);
        assert_eq!(now.mode, ObservationMode::Automatic);
        assert_eq!(state.store.calls(None, "svc").len(), 1);

        state.toggle.enable(None, "svc", ObservationMode::Manual);
        assert_eq!(
            state.toggle.observed(None, "svc"),
            Some(Observed {
                generation: first.generation,
                mode: ObservationMode::Manual
            })
        );
        state.stop(None, "svc");
        assert_eq!(state.toggle.observed(None, "svc"), None);
    }

    #[test]
    fn toggle_clear_all_disables_every_service() {
        let toggle = ObservationToggle::new();
        toggle.enable(None, "svc-a", ObservationMode::Manual);
        toggle.enable(Some("g"), "svc-b", ObservationMode::Manual);
        toggle.clear_all();
        assert!(toggle.active_services().is_empty());
        assert!(!toggle.is_enabled(None, "svc-a"));
        assert!(!toggle.is_enabled(Some("g"), "svc-b"));
    }

    #[test]
    fn store_records_and_returns_observations_in_order() {
        let store = ObservationStore::new();
        let key = sample_key("/orders/1");
        store.record(key.clone(), sample_exchange(b"{\"a\":1}"));
        store.record(key.clone(), sample_exchange(b"{\"a\":2}"));
        let observed = store.observations(&key);
        assert_eq!(observed.len(), 2);
        assert_eq!(observed[0].response_body, "{\"a\":1}");
        assert_eq!(observed[1].response_body, "{\"a\":2}");
    }

    #[test]
    fn store_unknown_key_returns_empty() {
        let store = ObservationStore::new();
        assert!(store.observations(&sample_key("/unknown")).is_empty());
    }

    // The bounds below are the defaults: tests never change the process environment (see crate::settings).

    #[test]
    fn store_bounds_samples_per_key() {
        let store = ObservationStore::new();
        let key = sample_key("/orders/1");
        for i in 0..=DEFAULT_SAMPLES_PER_KEY {
            store.record(key.clone(), sample_exchange(i.to_string().as_bytes()));
        }
        let observed = store.observations(&key);
        assert_eq!(
            observed.len(),
            DEFAULT_SAMPLES_PER_KEY,
            "capped at the sample limit, the oldest evicted"
        );
        assert_eq!(observed[0].response_body, "1");
        assert_eq!(
            observed[DEFAULT_SAMPLES_PER_KEY - 1].response_body,
            DEFAULT_SAMPLES_PER_KEY.to_string()
        );
    }

    #[test]
    fn store_bounds_distinct_keys() {
        let store = ObservationStore::new();
        for i in 0..=DEFAULT_MAX_KEYS {
            store.record(sample_key(&format!("/{i}")), sample_exchange(b"x"));
        }
        assert_eq!(
            store.key_count(),
            DEFAULT_MAX_KEYS,
            "capped at the endpoint limit"
        );
        assert!(
            store.observations(&sample_key("/0")).is_empty(),
            "the endpoint updated least recently must be evicted"
        );
        assert!(
            !store
                .observations(&sample_key(&format!("/{DEFAULT_MAX_KEYS}")))
                .is_empty()
        );
    }

    #[test]
    fn store_touching_existing_key_protects_it_from_eviction() {
        let store = ObservationStore::new();
        for i in 0..DEFAULT_MAX_KEYS {
            store.record(sample_key(&format!("/{i}")), sample_exchange(b"x"));
        }
        // Touch /0 again: it becomes the most recent, so /1 is the oldest and goes instead of /0.
        store.record(sample_key("/0"), sample_exchange(b"again"));
        store.record(sample_key("/new"), sample_exchange(b"x"));
        assert!(!store.observations(&sample_key("/0")).is_empty());
        assert!(store.observations(&sample_key("/1")).is_empty());
    }

    #[test]
    fn forgetting_a_service_keeps_the_others_and_their_eviction_order() {
        let store = ObservationStore::new();
        let other = |path: &str| ObservationKey {
            service_name: "other".into(),
            ..sample_key(path)
        };
        store.record(sample_key("/a"), sample_exchange(b"x"));
        store.record(other("/b"), sample_exchange(b"x"));
        store.record(
            ObservationKey {
                group_name: Some("g".into()),
                ..sample_key("/c")
            },
            sample_exchange(b"x"),
        );

        store.forget_service(None, "svc");

        assert!(store.observations(&sample_key("/a")).is_empty());
        assert_eq!(
            store.key_count(),
            2,
            "same name in a group, other service kept"
        );
        // The forgotten endpoint left the eviction order too: filling the store evicts the others, never a ghost.
        for i in 0..DEFAULT_MAX_KEYS - 2 {
            store.record(other(&format!("/fill{i}")), sample_exchange(b"x"));
        }
        assert_eq!(store.key_count(), DEFAULT_MAX_KEYS);
        store.record(other("/one-more"), sample_exchange(b"x"));
        assert_eq!(store.key_count(), DEFAULT_MAX_KEYS);
        assert!(
            store.observations(&other("/b")).is_empty(),
            "the oldest left"
        );
    }

    /// The eviction order as it was first written, a scan of a list by last update: the reference the store must agree
    /// with, whatever it uses to find an endpoint's place.
    #[derive(Default)]
    struct ReferenceStore {
        order: VecDeque<ObservationKey>,
        buckets: HashMap<ObservationKey, VecDeque<String>>,
    }

    impl ReferenceStore {
        fn record(&mut self, key: ObservationKey, body: String, max_keys: usize, cap: usize) {
            if !self.buckets.contains_key(&key)
                && self.buckets.len() >= max_keys
                && let Some(evicted) = self.order.pop_front()
            {
                self.buckets.remove(&evicted);
            }
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
            self.order.push_back(key.clone());
            let bucket = self.buckets.entry(key).or_default();
            if bucket.len() >= cap {
                bucket.pop_front();
            }
            bucket.push_back(body);
        }

        fn forget_service(&mut self, (group, name): (Option<&str>, &str)) {
            let belongs =
                |k: &ObservationKey| k.group_name.as_deref() == group && k.service_name == name;
            self.buckets.retain(|k, _| !belongs(k));
            self.order.retain(|k| !belongs(k));
        }
    }

    #[derive(Debug, Clone)]
    enum Op {
        Record { service: usize, path: usize },
        Forget { service: usize },
    }

    /// A service is its group and its name: the same name in a group is another service.
    const SERVICES: [(Option<&str>, &str); 3] =
        [(None, "svc"), (Some("g"), "svc"), (None, "other")];
    const PATHS: usize = 5;

    fn key_of(service: usize, path: usize) -> ObservationKey {
        let (group, name) = SERVICES[service];
        ObservationKey {
            group_name: group.map(str::to_string),
            service_name: name.into(),
            ..sample_key(&format!("/{path}"))
        }
    }

    fn arb_op() -> impl proptest::strategy::Strategy<Value = Op> {
        use proptest::prelude::*;
        prop_oneof![
            8 => (0..SERVICES.len(), 0..PATHS).prop_map(|(service, path)| Op::Record { service, path }),
            1 => (0..SERVICES.len()).prop_map(|service| Op::Forget { service }),
        ]
    }

    #[test]
    fn eviction_agrees_with_a_scan_of_the_endpoints_by_last_update() {
        use proptest::prelude::*;
        use proptest::test_runner::TestRunner;
        let config = crate::test_seed::config(512, 0x6f62_7365_7276_6564);
        let strategy = (0..5usize, 0..4usize, prop::collection::vec(arb_op(), 0..40));
        let result = TestRunner::new(config).run(&strategy, |(max_keys, cap, ops)| {
            let store = ObservationStore::new();
            let mut reference = ReferenceStore::default();
            for (i, op) in ops.iter().enumerate() {
                match *op {
                    Op::Record { service, path } => {
                        let body = i.to_string();
                        store.record_within(
                            key_of(service, path),
                            sample_exchange(body.as_bytes()),
                            max_keys,
                            cap,
                        );
                        reference.record(key_of(service, path), body, max_keys, cap);
                    }
                    Op::Forget { service } => {
                        let (group, name) = SERVICES[service];
                        store.forget_service(group, name);
                        reference.forget_service(SERVICES[service]);
                    }
                }
                prop_assert_eq!(store.key_count(), reference.buckets.len());
                for service in 0..SERVICES.len() {
                    for path in 0..PATHS {
                        let key = key_of(service, path);
                        let kept: Vec<String> = store
                            .observations(&key)
                            .into_iter()
                            .map(|e| e.response_body)
                            .collect();
                        let expected: Vec<String> = reference
                            .buckets
                            .get(&key)
                            .map(|b| b.iter().cloned().collect())
                            .unwrap_or_default();
                        prop_assert_eq!(kept, expected, "{:?} after {:?}", key, &ops[..=i]);
                    }
                }
            }
            Ok(())
        });
        if let Err(e) = result {
            panic!("{e}");
        }
    }

    #[test]
    fn stopping_turns_observation_off_and_forgets_the_service() {
        let state = ObservationState::new();
        state.toggle.enable(None, "svc", ObservationMode::Manual);
        state.store.record(sample_key("/a"), sample_exchange(b"x"));
        state.stop(None, "svc");
        assert!(!state.toggle.is_enabled(None, "svc"));
        assert_eq!(state.store.key_count(), 0);

        state
            .toggle
            .enable(Some("g"), "svc", ObservationMode::Manual);
        state.store.record(sample_key("/a"), sample_exchange(b"x"));
        state.stop_all();
        assert!(state.toggle.active_services().is_empty());
        assert_eq!(state.store.key_count(), 0);
    }

    #[test]
    fn exchange_truncates_bodies_beyond_max_size() {
        let mut body = vec![b'0'; DEFAULT_MAX_BODY_SIZE];
        body.extend_from_slice(b"beyond");
        let exchange = sample_exchange(&body);
        assert!(exchange.request_body_truncated);
        assert_eq!(exchange.request_body.len(), DEFAULT_MAX_BODY_SIZE);
        assert!(exchange.response_body_truncated);
        assert_eq!(exchange.response_body.len(), DEFAULT_MAX_BODY_SIZE);
    }

    #[test]
    fn limits_default_without_their_variables() {
        assert_eq!(max_body_size_in(vars(&[])), 16 * 1024);
        assert_eq!(max_buffer_size_in(vars(&[])), 10 * 1024 * 1024);
        assert_eq!(samples_per_key_in(vars(&[])), 8);
        assert_eq!(max_keys_in(vars(&[])), 200);
        assert_eq!(max_failed_calls_in(vars(&[])), 100);
    }

    #[test]
    fn limits_follow_their_variables() {
        let lookup = vars(&[
            ("TRAFFIC_OBSERVATION_MAX_BODY_SIZE", "3"),
            ("TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE", "4"),
            ("TRAFFIC_OBSERVATION_SAMPLES_PER_KEY", "5"),
            ("TRAFFIC_OBSERVATION_MAX_KEYS", "6"),
            ("TRAFFIC_OBSERVATION_MAX_FAILED_CALLS", "7"),
        ]);
        assert_eq!(max_body_size_in(&lookup), 3);
        assert_eq!(max_buffer_size_in(&lookup), 4);
        assert_eq!(samples_per_key_in(&lookup), 5);
        assert_eq!(max_keys_in(&lookup), 6);
        assert_eq!(max_failed_calls_in(&lookup), 7);
    }

    #[test]
    fn a_path_follows_so_many_operations_and_the_least_recent_leaves_its_place() {
        // A caller invents operations first; the real ones, called after, are each followed again as they come.
        let store = ObservationStore::new();
        let key = |operation: &str| ObservationKey {
            operation: Some(operation.to_string()),
            ..sample_key("/ws")
        };
        for invented in 0..MAX_OPERATIONS_PER_PATH {
            store.record_within(
                key(&format!("Op{invented}")),
                sample_exchange(b"<x/>"),
                1000,
                8,
            );
        }
        for real in ["GetStatus", "Book"] {
            store.record_within(key(real), sample_exchange(b"<x/>"), 1000, 8);
            store.record_within(key(real), sample_exchange(b"<x/>"), 1000, 8);
        }
        assert_eq!(store.key_count(), MAX_OPERATIONS_PER_PATH);
        assert_eq!(store.observations(&key("GetStatus")).len(), 2);
        assert_eq!(store.observations(&key("Book")).len(), 2);
        assert!(store.observations(&key("Op0")).is_empty());
        assert!(store.observations(&key("Op1")).is_empty());
        assert_eq!(store.observations(&key("Op2")).len(), 1);
        assert!(store.observations(&sample_key("/ws")).is_empty());
        // Another path has operations of its own.
        let other = ObservationKey {
            operation: Some("Op99".into()),
            ..sample_key("/ws/other")
        };
        store.record_within(other.clone(), sample_exchange(b"<x/>"), 1000, 8);
        assert_eq!(store.observations(&other).len(), 1);
        assert_eq!(store.observations(&key("Op2")).len(), 1);
    }

    fn failed_call(group: Option<&str>, name: &str, body: &[u8]) -> FailedCall {
        let mut request = ObservedExchange::new(
            HashMap::new(),
            HashMap::new(),
            body,
            None,
            0,
            HashMap::new(),
            b"",
            None,
        );
        request.request_path = format!("/{name}/ws");
        FailedCall {
            group_name: group.map(str::to_string),
            service_name: name.into(),
            method: "POST".into(),
            operation: None,
            request,
            cause: crate::engine::FailureCause::Unreachable,
            detail: Some("Connection refused".into()),
            status: 502,
            target: "http://backend.test/ws".into(),
        }
    }

    // The two lists never push each other out: a backend that stays down keeps every good sample, and a busy service
    // keeps every failure.
    #[test]
    fn failed_relays_are_bounded_apart_from_the_exchanges() {
        let store = ObservationStore::new();
        for i in 0..3 {
            store.record_within(sample_key(&format!("/{i}")), sample_exchange(b"ok"), 3, 1);
        }
        for i in 0..10 {
            store.record_failure_within(failed_call(None, "svc", i.to_string().as_bytes()), 4);
        }
        assert_eq!(store.key_count(), 3, "no exchange pushed out by a failure");
        let failures: Vec<String> = store
            .calls(None, "svc")
            .into_iter()
            .filter(|c| c.failure.is_some())
            .map(|c| store.call(None, "svc", c.id).unwrap().request.body.text)
            .collect();
        assert_eq!(
            failures,
            ["9", "8", "7", "6"],
            "the four latest, most recent first"
        );
        for i in 3..6 {
            store.record_within(sample_key(&format!("/{i}")), sample_exchange(b"ok"), 3, 1);
        }
        assert_eq!(
            store.calls(None, "svc").len(),
            3 + 4,
            "no failure pushed out by an exchange"
        );
        store.record_failure_within(failed_call(None, "svc", b"never"), 0);
        assert_eq!(
            store.calls(None, "svc").len(),
            7,
            "a bound of 0 keeps no failure"
        );
    }

    // One list per service, a service being its group and its name, exchanges and failures in the order they came.
    #[test]
    fn the_calls_of_a_service_come_most_recent_first_and_only_theirs() {
        let store = ObservationStore::new();
        let grouped = |path: &str| ObservationKey {
            group_name: Some("g".into()),
            ..sample_key(path)
        };
        store.record(sample_key("/a"), sample_exchange(b"first"));
        store.record_failure(failed_call(None, "svc", b"second"));
        store.record(grouped("/a"), sample_exchange(b"other service"));
        store.record_failure(failed_call(Some("g"), "svc", b"other service"));
        store.record(sample_key("/b"), sample_exchange(b"third"));
        store.record(sample_key("/a"), sample_exchange(b"fourth"));

        let calls = store.calls(None, "svc");
        let bodies: Vec<String> = calls
            .iter()
            .map(|c| store.call(None, "svc", c.id).unwrap().request.body.text)
            .collect();
        assert_eq!(bodies, ["fourth", "third", "second", "first"]);
        assert_eq!(calls[2].status, None);
        assert_eq!(
            calls[2].failure,
            Some(crate::engine::FailureCause::Unreachable)
        );
        assert_eq!(calls[0].status, Some(200));
        assert_eq!(calls[0].failure, None);
        assert_eq!(store.calls(Some("g"), "svc").len(), 2);
        // An identifier reads a call of the service it is asked for, never one of another service.
        for other in store.calls(Some("g"), "svc") {
            let own = store.call(Some("g"), "svc", other.id).unwrap();
            assert_eq!(own.request.body.text, "other service");
            if let Some(mine) = store.call(None, "svc", other.id) {
                assert_ne!(mine.request.body.text, "other service");
            }
        }
        assert!(store.call(None, "svc", u64::MAX).is_none());
    }

    #[test]
    fn a_failed_relay_reads_back_with_its_request_and_why_no_response_came() {
        let store = ObservationStore::new();
        store.record_failure(failed_call(None, "svc", b"<Envelope/>"));
        let id = store.calls(None, "svc")[0].id;
        let call = store.call(None, "svc", id).unwrap();
        assert!(call.response.is_none());
        let failure = call.failure.unwrap();
        assert_eq!(failure.cause, crate::engine::FailureCause::Unreachable);
        assert_eq!(failure.status, 502);
        assert_eq!(failure.detail.as_deref(), Some("Connection refused"));
        assert_eq!(failure.target, "http://backend.test/ws");
        assert_eq!(call.method, "POST");
        assert_eq!(call.request.path, "/svc/ws");
        assert_eq!(call.request.body.text, "<Envelope/>");
        assert_eq!(call.request.body.size, 11);
    }

    #[test]
    fn stopping_forgets_the_failed_relays_of_the_service_only() {
        let state = ObservationState::new();
        state.store.record_failure(failed_call(None, "svc", b"x"));
        state
            .store
            .record_failure(failed_call(Some("g"), "svc", b"x"));
        state.stop(None, "svc");
        assert!(state.store.calls(None, "svc").is_empty());
        assert_eq!(state.store.calls(Some("g"), "svc").len(), 1);
        state.stop_all();
        assert!(state.store.calls(Some("g"), "svc").is_empty());
    }

    // What the panel says of a body: its real size beside the part kept, and whether the text kept is the original.
    #[test]
    fn a_kept_body_says_its_whole_size_and_whether_it_was_utf8() {
        let mut body = vec![b'a'; DEFAULT_MAX_BODY_SIZE];
        body.extend_from_slice(b"\xE9t\xE9");
        let exchange = sample_exchange(&body);
        let store = ObservationStore::new();
        store.record(sample_key("/a"), exchange);
        let id = store.calls(None, "svc")[0].id;
        let call = store.call(None, "svc", id).unwrap();
        for kept in [&call.request.body, &call.response.as_ref().unwrap().body] {
            assert!(kept.truncated);
            assert_eq!(kept.size, DEFAULT_MAX_BODY_SIZE + 3);
            assert_eq!(kept.text.len(), DEFAULT_MAX_BODY_SIZE);
            assert!(!kept.utf8);
        }
        let plain = sample_exchange("été".as_bytes());
        assert!(plain.request_body_utf8 && plain.response_body_utf8);
        assert_eq!(plain.request_body_size, 5);
        assert_eq!(plain.response_body_size, 5);
    }

    #[test]
    fn a_relay_keeps_its_capture_only_while_its_generation_of_observation_lasts() {
        let state = ObservationState::new();
        state.toggle.enable(None, "svc", ObservationMode::Manual);
        let first = state.toggle.generation(None, "svc").unwrap();
        state.toggle.enable(None, "svc", ObservationMode::Manual);
        assert_eq!(
            state.toggle.generation(None, "svc"),
            Some(first),
            "turned on again: the same"
        );
        state.record(sample_key("/a"), sample_exchange(b"kept"), first);
        state.record_failure(failed_call(None, "svc", b"kept"), first);
        assert_eq!(state.store.calls(None, "svc").len(), 2);

        state.stop(None, "svc");
        state.record(sample_key("/a"), sample_exchange(b"late"), first);
        state.record_failure(failed_call(None, "svc", b"late"), first);
        assert!(
            state.store.calls(None, "svc").is_empty(),
            "stopped: nothing kept"
        );

        state.toggle.enable(None, "svc", ObservationMode::Manual);
        let second = state.toggle.generation(None, "svc").unwrap();
        assert_ne!(second, first);
        state.record(sample_key("/a"), sample_exchange(b"late"), first);
        state.record_failure(failed_call(None, "svc", b"late"), first);
        assert!(
            state.store.calls(None, "svc").is_empty(),
            "started again: the old relay keeps nothing"
        );
        state.record(sample_key("/a"), sample_exchange(b"new"), second);
        assert_eq!(state.store.calls(None, "svc").len(), 1);
        assert_eq!(state.toggle.generation(Some("g"), "svc"), None);
    }

    // A caller flooding one observed service with calls that fail pushes out that service's oldest failures only.
    #[test]
    fn one_service_keeps_so_many_failures_and_never_pushes_out_another_ones() {
        let store = ObservationStore::new();
        for i in 0..3 {
            store.record_failure_within(failed_call(None, "quiet", i.to_string().as_bytes()), 100);
        }
        for i in 0..150 {
            store.record_failure_within(failed_call(None, "busy", i.to_string().as_bytes()), 100);
        }
        assert_eq!(store.calls(None, "quiet").len(), 3);
        let busy: Vec<String> = store
            .calls(None, "busy")
            .into_iter()
            .map(|c| store.call(None, "busy", c.id).unwrap().request.body.text)
            .collect();
        assert_eq!(busy.len(), MAX_FAILED_CALLS_PER_SERVICE);
        assert_eq!(busy[0], "149");
        assert_eq!(busy[MAX_FAILED_CALLS_PER_SERVICE - 1], "130");
        // The global bound still holds, below the share of a service too.
        let small = ObservationStore::new();
        for i in 0..10 {
            small.record_failure_within(failed_call(None, "busy", i.to_string().as_bytes()), 4);
        }
        assert_eq!(small.calls(None, "busy").len(), 4);
    }

    // Reading the calls of one service tells nothing of how many calls another one had.
    #[test]
    fn the_identifiers_of_a_service_tell_nothing_of_the_others() {
        let store = ObservationStore::new();
        let other = |path: &str| ObservationKey {
            service_name: "other".into(),
            ..sample_key(path)
        };
        for round in 0..3 {
            for i in 0..10 {
                store.record(other(&format!("/{i}")), sample_exchange(b"x"));
                store.record_failure(failed_call(None, "other", b"x"));
            }
            store.record(sample_key("/a"), sample_exchange(b"x"));
            if round == 1 {
                store.record_failure(failed_call(None, "svc", b"x"));
            }
        }
        let mut ids: Vec<u64> = store.calls(None, "svc").iter().map(|c| c.id).collect();
        ids.reverse();
        assert_eq!(
            ids,
            [0, 1, 2, 3],
            "one count per service, in the order its calls came"
        );
        // Forgotten with the service: observed again, it starts over.
        store.forget_service(None, "svc");
        store.record(sample_key("/a"), sample_exchange(b"x"));
        assert_eq!(store.calls(None, "svc")[0].id, 0);
    }

    // What a call holds outside its bodies, at the edge of its bound and one byte past it.
    #[test]
    fn a_call_keeps_so_much_outside_its_bodies_and_says_when_it_was_cut() {
        let exchange = |path_len: usize, header_len: usize| {
            let mut e = ObservedExchange::new(
                HashMap::new(),
                [("x-big".to_string(), "h".repeat(header_len))].into(),
                b"",
                None,
                200,
                [("x-long".to_string(), "r".repeat(MAX_HEAD_SIZE))].into(),
                b"",
                None,
            );
            e.request_path = format!("/{}", "p".repeat(path_len - 1));
            e.request_query = Some("a=1&b=2".into());
            e.request_query_params = [("a".into(), "1".into()), ("b".into(), "2".into())].into();
            e
        };
        // Path, query and one header: exactly the bound.
        let at_bound = MAX_HEAD_SIZE - "a=1&b=2".len() - "x-big".len() - 100;
        let mut e = exchange(at_bound, 100);
        e.bound_heads();
        assert!(!e.request_head_truncated);
        assert_eq!(e.request_headers["x-big"].len(), 100);
        assert!(
            e.response_head_truncated,
            "the response: its header name over the bound"
        );
        assert_eq!(
            e.response_headers["x-long"].len(),
            MAX_HEAD_SIZE - "x-long".len()
        );

        let mut e = exchange(at_bound, 101);
        e.bound_heads();
        assert!(e.request_head_truncated);
        assert_eq!(
            e.request_headers["x-big"].len(),
            100,
            "cut to what remained"
        );

        // A path over the bound alone: the path cut, the query and its parameters gone with it, the header left out.
        let mut e = exchange(MAX_HEAD_SIZE + 10, 1);
        e.bound_heads();
        assert!(e.request_head_truncated);
        assert_eq!(e.request_path.len(), MAX_HEAD_SIZE);
        assert_eq!(e.request_query.as_deref(), Some(""));
        assert!(e.request_query_params.is_empty());
        assert!(e.request_headers.is_empty());

        // Through the store: the key of the endpoint and the target of a failure are bounded too.
        let store = ObservationStore::new();
        let mut key = sample_key(&"k".repeat(MAX_HEAD_SIZE * 2));
        key.sub_path.insert(0, '/');
        store.record(key, exchange(10, 1));
        let mut failed = failed_call(None, "svc", b"x");
        failed.target = format!("http://backend.test/{}", "t".repeat(MAX_HEAD_SIZE));
        store.record_failure(failed);
        for call in store.calls(None, "svc") {
            let detail = store.call(None, "svc", call.id).unwrap();
            assert!(detail.request.head_truncated, "{call:?}");
            if let Some(failure) = detail.failure {
                assert_eq!(failure.target.len(), MAX_HEAD_SIZE);
            }
        }
        assert!(store.keys_for_service(None, "svc")[0].sub_path.len() <= MAX_HEAD_SIZE);
    }
}
