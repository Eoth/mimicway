use axum::body::Body;
use axum::http::{Request, Response, StatusCode};
use futures_util::StreamExt;
use reqwest::Client;
use serde::Serialize;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

mod targets;
pub use targets::AllowedTargets;
pub(crate) use targets::Objection;
pub(crate) use targets::Range as AddressRange;
pub(crate) use targets::is_special;

/// How long the server a callback is sent to has to answer, the connection included.
const CALLBACK_TIMEOUT: Duration = Duration::from_secs(10);
const PING_TIMEOUT: Duration = Duration::from_secs(3);

/// Whether a service's real target can be reached over the network, judged on a TCP connection only: reachable
/// when the socket opened before the timeout, unreachable on a timeout, a refused connection or a DNS failure. No
/// HTTP request is sent (see `ProxyClient::ping`).
#[derive(Debug, Clone, Serialize)]
pub struct PingStatus {
    pub reachable: bool,
    /// The relay sends nothing to this target, so no connection was opened to it either; `error` says why.
    pub refused: bool,
    pub checked_at: u64,
    pub error: Option<String>,
}

/// Why `ProxyClient::ping_connect` opened no connection: the list of allowed targets, or the network.
enum PingFailure {
    Refused(String),
    Unreachable(String),
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// A client, and the targets it connects within.
type Guarded = (Client, Arc<AllowedTargets>);

#[derive(Clone)]
pub struct ProxyClient {
    client: Client,
    /// `PROXY_ALLOWED_TARGETS` when set (decision 3); `None` allows every target.
    targets: Option<Arc<AllowedTargets>>,
    /// The keys of the hop marks this client puts on what it sends (`hop_mark`), drawn when it is built: another
    /// instance, or another client, never computes the same marks.
    hops: std::hash::RandomState,
    /// What sends the callbacks when no list is set (`call_back`), each built at its first one: where loopback addresses
    /// are refused, then where they are not.
    callbacks: Arc<[std::sync::OnceLock<Guarded>; 2]>,
}

/// The header in which each relay marks the request it sends on (`ProxyClient::hop_mark`), after the marks of the
/// relays before it, which it passes on as they came.
pub const HOP_HEADER: &str = "mimicway-hop";

/// The service that relays a request (group name and name), which `do_proxy` puts in the request's extensions for its
/// hop mark (`ProxyClient::hop_mark`). A request without one is marked as relayed by a service without a name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelayingService {
    pub group: Option<String>,
    pub name: String,
}

impl RelayingService {
    fn of(extensions: &axum::http::Extensions) -> Self {
        extensions.get::<Self>().cloned().unwrap_or_default()
    }
}

/// The body of a relay refused because the request came back to the instance that relayed it. Written in English, like
/// every response of a service.
pub const RELAY_LOOP: &str = "This request came back to the service of Mimicway that relayed it: the target of this \
service leads back to it, under this address or another one, and relaying it again would loop. The request was not \
forwarded. Point the target at the real backend.";

/// The most relays a request goes through, this Mimicway's and any other's: one that arrives with this many marks is
/// refused. A round whose path grows at each turn never shows a service the path it sent; it only shows its length.
/// The bound is above any chain of services built on purpose, and low enough for the answer to name the loop: each
/// relay adds three headers, and a server that reads a hundred at most (hyper, Mimicway's own) would answer a 431 that
/// names nothing after some thirty relays, sooner when the caller sends many.
pub const MAX_HOPS: usize = 16;

/// The body of a relay refused because the request already went through `MAX_HOPS` of them.
pub const RELAY_TOO_LONG: &str = "This request already went through 16 relays of Mimicway, the most it accepts: \
services whose targets lead to each other probably relay it in a loop. The request was not forwarded. Point the \
targets of these services at the real backends.";

/// The hop marks a request carries, from every `mimicway-hop` line and from values an intermediary folded into one
/// with commas.
pub(crate) fn hop_marks(headers: &axum::http::HeaderMap) -> impl Iterator<Item = &str> {
    headers
        .get_all(HOP_HEADER)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(',').map(str::trim))
        .filter(|mark| !mark.is_empty())
}

/// What a relay answers instead of the backend's response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyError {
    /// The backend could not be reached or read: 502, or 504 after a timeout.
    Upstream(StatusCode),
    /// The target is outside `PROXY_ALLOWED_TARGETS`: nothing was sent to it.
    Refused,
}

/// The body of a relay refused by `PROXY_ALLOWED_TARGETS`. Written in English, like every response of a service.
pub const REFUSED_TARGET: &str = "The target of this service is outside the targets this server may relay to \
(PROXY_ALLOWED_TARGETS): the request was not forwarded.";

impl ProxyError {
    pub fn status(self) -> StatusCode {
        match self {
            ProxyError::Upstream(status) => status,
            ProxyError::Refused => StatusCode::BAD_GATEWAY,
        }
    }
}

/// Why an observed relay got no response to hand back, for the person reading the call afterwards
/// (`server::observation`); the interface says each in plain words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCause {
    /// The target is outside `PROXY_ALLOWED_TARGETS`: nothing was sent.
    RefusedTarget,
    /// No connection could be opened: nothing listens on the port, the name does not resolve, the network is down.
    Unreachable,
    /// The backend did not answer, or stopped sending, within the relay's timeouts.
    Timeout,
    /// The backend began to answer, then the connection broke before the end of its body.
    Interrupted,
    /// Any other failure of the HTTP client (a response that is not HTTP, say).
    Other,
}

impl FailureCause {
    /// Of an error of the HTTP client, sending a request or reading the body of a response (`reading`).
    fn of(e: &reqwest::Error, reading: bool) -> Self {
        if targets::refused_in(e) {
            FailureCause::RefusedTarget
        } else if e.is_timeout() {
            FailureCause::Timeout
        } else if reading {
            FailureCause::Interrupted
        } else if e.is_connect() {
            FailureCause::Unreachable
        } else {
            FailureCause::Other
        }
    }
}

/// Marks, among its extensions, a response that came from the backend: an answer Mimicway wrote itself (a relay that
/// failed or was refused) carries none, and a recording leaves it out (`server::recording`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct RelayedResponse;

/// What `forward_with_capture` answers when the relay fails: the error the caller gets, and for observation, why, the
/// HTTP client's own words, and the request as it was buffered.
#[derive(Debug)]
pub struct RelayFailure {
    pub error: ProxyError,
    pub cause: FailureCause,
    /// The innermost error of the HTTP client (`Connection refused (os error 111)`), never the URL.
    pub detail: Option<String>,
    /// `None` when the request was never buffered: streamed because too large or of unknown size, or unreadable. Boxed:
    /// the error stays small on the way back, where the success carries the response.
    pub request: Option<Box<CapturedRequestRaw>>,
}

impl RelayFailure {
    fn without_request(error: ProxyError) -> Self {
        Self {
            error,
            cause: FailureCause::Other,
            detail: None,
            request: None,
        }
    }

    /// A failure of the HTTP client, sending the request or reading the response's body (`reading`): the error is the
    /// one `forward()` gives for the same failure.
    fn of_client(
        e: reqwest::Error,
        url: &str,
        what: &str,
        reading: bool,
        request: CapturedRequestRaw,
    ) -> Self {
        let cause = FailureCause::of(&e, reading);
        let detail = innermost_error(&e);
        Self {
            error: ProxyClient::send_error(e, url, what),
            cause,
            detail: Some(detail),
            request: Some(Box::new(request)),
        }
    }
}

/// Whether `targets` admits the host of `url` when it is written as an address, as the HTTP client reads it. A name is
/// judged when it resolves (`targets::Gate`).
fn admits_as_written(targets: &AllowedTargets, url: &str) -> bool {
    let address = match reqwest::Url::parse(url).map(|u| u.host().map(|h| h.to_owned())) {
        Ok(Some(url::Host::Ipv4(address))) => std::net::IpAddr::V4(address),
        Ok(Some(url::Host::Ipv6(address))) => std::net::IpAddr::V6(address),
        _ => return true,
    };
    targets.admits(address, false)
}

/// A relayed URL as the server log may show it: without its `user:password@` and without its query nor its fragment,
/// where a caller puts credentials too (`?api_key=…`). The path stays, to tell which call failed.
pub(crate) fn loggable_url(url: &str) -> String {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    crate::server::redaction::redact_url_credentials(&url[..end])
}

/// The last error of a chain of sources, as its own `Display` gives it: what the system said
/// (`Connection refused (os error 111)`) rather than what the HTTP client was doing.
fn innermost_error(error: &(dyn std::error::Error + 'static)) -> String {
    let mut current = error;
    while let Some(source) = current.source() {
        current = source;
    }
    current.to_string()
}

impl axum::response::IntoResponse for ProxyError {
    fn into_response(self) -> axum::response::Response {
        match self {
            ProxyError::Upstream(status) => status.into_response(),
            ProxyError::Refused => (StatusCode::BAD_GATEWAY, REFUSED_TARGET).into_response(),
        }
    }
}

impl Default for ProxyClient {
    fn default() -> Self {
        Self::new()
    }
}

/// Longest silence accepted from a proxied backend between two reads (`PROXY_READ_TIMEOUT_SECS`, default 120 s).
/// An idle limit rather than a total one, so that long downloads and event streams that keep sending still work.
fn read_timeout_from_env() -> Duration {
    read_timeout(std::env::var("PROXY_READ_TIMEOUT_SECS").ok().as_deref())
}

/// A whole number of seconds above zero, blanks around allowed; anything else gives the default.
fn read_timeout(setting: Option<&str>) -> Duration {
    let secs = setting
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|s| *s > 0)
        .unwrap_or(120);
    Duration::from_secs(secs)
}

impl ProxyClient {
    /// `PROXY_READ_TIMEOUT_SECS` as it is read.
    pub(crate) fn read_timeout_secs() -> u64 {
        read_timeout_from_env().as_secs()
    }

    pub fn new() -> Self {
        Self::with_timeouts(Duration::from_secs(10), read_timeout_from_env())
    }

    /// Without these bounds, a backend that accepts the connection and never answers held the client's request
    /// (and a task) open forever.
    pub fn with_timeouts(connect: Duration, read: Duration) -> Self {
        Self::build(connect, read, None)
    }

    /// A client that connects only where `targets` allows (`PROXY_ALLOWED_TARGETS`), with the usual timeouts.
    pub fn restricted(targets: AllowedTargets) -> Self {
        Self::build(
            Duration::from_secs(10),
            read_timeout_from_env(),
            Some(Arc::new(targets)),
        )
    }

    /// With a list, names resolve through `targets::Gate`, and the system's proxy variables are ignored: a connection
    /// through an HTTP proxy would reach the proxy's address, not the target's, and the target would be resolved by
    /// the proxy, out of reach of the list. Redirects are never followed: a redirect to an address would reach a
    /// connection that neither `Gate` (never asked for an address) nor `check_address` (the first URL only) judged.
    fn build(connect: Duration, read: Duration, targets: Option<Arc<AllowedTargets>>) -> Self {
        Self {
            client: Self::client(connect, read, targets.as_ref()),
            targets,
            hops: std::hash::RandomState::new(),
            callbacks: Arc::default(),
        }
    }

    fn client(connect: Duration, read: Duration, targets: Option<&Arc<AllowedTargets>>) -> Client {
        let mut builder = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(connect)
            .read_timeout(read);
        if let Some(targets) = targets {
            builder = builder
                .no_proxy()
                .dns_resolver(Arc::new(targets::Gate(Arc::clone(targets))));
        }
        builder.build().expect("reqwest client")
    }

    /// The mark this client puts on a request that `service` relays with `method` to `url`: a hash of the service, the
    /// method, and the path and query sent, keyed by keys drawn when the client was built. Sixteen hexadecimal digits
    /// that name neither the instance, nor the service, nor the target, nor the caller.
    pub fn hop_mark(&self, service: &RelayingService, method: &str, url: &str) -> String {
        use std::hash::BuildHasher;
        let sent = url::Url::parse(url)
            .map(|u| u[url::Position::BeforePath..url::Position::AfterQuery].to_owned())
            .unwrap_or_else(|_| url.to_owned());
        let key = (
            service.group.as_deref(),
            service.name.as_str(),
            method,
            sent.as_str(),
        );
        format!("{:016x}", self.hops.hash_one(key))
    }

    /// Why a request that `service` is about to relay to `url` is in a loop, as the body of the answer that refuses it:
    /// it came back to this service (`came_back`), or it went through as many relays as a request may (`MAX_HOPS`).
    pub fn relay_loop(
        &self,
        service: &RelayingService,
        method: &str,
        arrival: &str,
        url: &str,
        headers: &axum::http::HeaderMap,
    ) -> Option<&'static str> {
        if self.came_back(service, method, arrival, url, headers) {
            Some(RELAY_LOOP)
        } else if hop_marks(headers).count() >= MAX_HOPS {
            Some(RELAY_TOO_LONG)
        } else {
            None
        }
    }

    /// True when a request that `service` is about to relay to `url` is one it relayed itself: it carries the mark of
    /// its own method, path and query (`arrival`, as received), so it came straight back to this service, under
    /// whatever address; or the mark of the request it would send now, so it went round other relays and comes back
    /// the same. Another instance, or another service of this one, never computes the same marks: a chain of them
    /// relays, even through a backend that passes on every header it receives.
    fn came_back(
        &self,
        service: &RelayingService,
        method: &str,
        arrival: &str,
        url: &str,
        headers: &axum::http::HeaderMap,
    ) -> bool {
        if hop_marks(headers).next().is_none() {
            return false;
        }
        // The arrival is a path and query, which the URL parser reads only after an origin.
        let came = self.hop_mark(service, method, &format!("http://h{arrival}"));
        let going = self.hop_mark(service, method, url);
        hop_marks(headers).any(|mark| mark == came || mark == going)
    }

    /// The list this client connects within, if any.
    pub fn allowed_targets(&self) -> Option<&AllowedTargets> {
        self.targets.as_deref()
    }

    /// A target written as an address never reaches the resolver (`targets::Gate`): it is judged here, on the URL as
    /// the HTTP client reads it, before anything is sent.
    fn check_address(&self, url: &str) -> Result<(), ProxyError> {
        match &self.targets {
            Some(targets) if !admits_as_written(targets, url) => {
                tracing::warn!(url = %loggable_url(url), "proxy target refused");
                Err(ProxyError::Refused)
            }
            _ => Ok(()),
        }
    }

    /// Sends the callback of a rule (`server::callbacks`) and gives the status of the answer, whose body is not read.
    /// The address may come from the request that the rule answered, so from anyone who calls a service: with no list
    /// set, the special addresses (link-local, cloud metadata) are refused all the same, the loopback ones as well
    /// unless `to_loopback`, and the system's proxy variables are ignored, as with a list.
    pub async fn call_back(
        &self,
        method: reqwest::Method,
        url: url::Url,
        headers: axum::http::HeaderMap,
        body: String,
        to_loopback: bool,
    ) -> Result<StatusCode, (FailureCause, String)> {
        let everywhere = || {
            let targets = Arc::new(AllowedTargets::everywhere(to_loopback));
            let client = Self::client(CALLBACK_TIMEOUT, CALLBACK_TIMEOUT, Some(&targets));
            (client, targets)
        };
        let (client, targets) = match &self.targets {
            Some(targets) => (&self.client, targets),
            None => {
                let of_its_own = &self.callbacks[usize::from(to_loopback)];
                let (client, targets) = of_its_own.get_or_init(everywhere);
                (client, targets)
            }
        };
        if !admits_as_written(targets, url.as_str()) {
            return Err((FailureCause::RefusedTarget, String::new()));
        }
        let request = client
            .request(method, url)
            .headers(headers)
            .timeout(CALLBACK_TIMEOUT);
        let answer = request.body(body).send().await;
        answer
            .map(|answer| answer.status())
            .map_err(|e| (FailureCause::of(&e, false), innermost_error(&e)))
    }

    /// The error of a request the HTTP client could not send: `Refused` when the resolver found no address the list
    /// admits.
    fn send_error(e: reqwest::Error, url: &str, what: &str) -> ProxyError {
        let url = loggable_url(url);
        if targets::refused_in(&e) {
            tracing::warn!(url = %url, "proxy target refused");
            return ProxyError::Refused;
        }
        let status = upstream_error_status(&e);
        tracing::error!(error = %e.without_url(), url = %url, "{what}");
        ProxyError::Upstream(status)
    }

    /// Opens a TCP connection to the target's host and port (the URL's port, else its scheme's) and closes it. Nothing
    /// else: no HTTP request, no TLS handshake, no call to any route of the backend, so the answer says whether the
    /// socket opened in time, not whether the API works. A target the relay refuses (`target_refusal`,
    /// `PROXY_ALLOWED_TARGETS`) is not connected to, and the answer says so.
    pub async fn ping(&self, url: &str) -> PingStatus {
        let failed = |refused: bool, error: String| PingStatus {
            reachable: false,
            refused,
            checked_at: now_ms(),
            error: Some(error),
        };
        // Judged as the relay of a call to `/` would be: with a space after its host, a target saved before saving
        // refused one still answers calls to the service's own address, where nothing is appended, and no other.
        if let Some(refusal) = target_refusal(url, &target_url(url, "/", None)) {
            return failed(true, refusal.message());
        }
        let Some((host, port)) = host_and_port(url) else {
            return failed(true, TargetRefusal::NoHost.message());
        };

        match tokio::time::timeout(PING_TIMEOUT, self.ping_connect(&host, port)).await {
            Ok(Ok(())) => PingStatus {
                reachable: true,
                refused: false,
                checked_at: now_ms(),
                error: None,
            },
            Ok(Err(PingFailure::Refused(e))) => failed(true, e),
            Ok(Err(PingFailure::Unreachable(e))) => failed(false, e),
            Err(_elapsed) => failed(
                false,
                crate::i18n::tr("no answer after {0} s", &[&PING_TIMEOUT.as_secs()]),
            ),
        }
    }

    /// Opens and drops one TCP connection, to the addresses the list admits when there is one.
    async fn ping_connect(&self, host: &url::Host<String>, port: u16) -> Result<(), PingFailure> {
        let unreachable = |e: std::io::Error| PingFailure::Unreachable(e.to_string());
        let addresses: Vec<SocketAddr> = match (&self.targets, host) {
            (Some(targets), host) => match targets.connectable(borrowed(host), port).await {
                Ok(addresses) => addresses,
                Err(targets::Blocked::Unresolved(e)) => return Err(unreachable(e)),
                Err(targets::Blocked::Refused(addresses)) => {
                    let objection = match addresses.is_empty() {
                        true => Objection::Outside {
                            host: host.to_string(),
                        },
                        false => Objection::ResolvesOutside {
                            host: host.to_string(),
                            addresses,
                        },
                    };
                    return Err(PingFailure::Refused(objection.message()));
                }
            },
            (None, url::Host::Ipv4(address)) => vec![SocketAddr::new((*address).into(), port)],
            (None, url::Host::Ipv6(address)) => vec![SocketAddr::new((*address).into(), port)],
            (None, url::Host::Domain(name)) => tokio::net::lookup_host((name.as_str(), port))
                .await
                .map_err(unreachable)?
                .collect(),
        };
        tokio::net::TcpStream::connect(&addresses[..])
            .await
            .map(drop)
            .map_err(unreachable)
    }

    pub async fn forward(
        &self,
        target_base: &str,
        remaining_path: &str,
        req: Request<Body>,
    ) -> Result<Response<Body>, ProxyError> {
        let (parts, body) = req.into_parts();

        let url = target_url(target_base, remaining_path, parts.uri.query());
        self.check_address(&url)?;

        let method = reqwest::Method::from_bytes(parts.method.as_str().as_bytes())
            .unwrap_or(reqwest::Method::GET);
        let mut builder = self.client.request(method, &url);

        let original_host = parts
            .headers
            .get("host")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();

        for (name, value) in &parts.headers {
            if !is_hop_by_hop(name.as_str()) {
                builder = builder.header(name, value);
            }
        }

        let mark = self.hop_mark(
            &RelayingService::of(&parts.extensions),
            parts.method.as_str(),
            &url,
        );
        for (name, value) in forwarding_headers(&original_host, &mark) {
            builder = builder.header(name, value);
        }

        let req_stream = http_body_util::BodyStream::new(body).filter_map(|result| async move {
            match result {
                Ok(frame) => frame.into_data().ok().map(Ok),
                Err(e) => Some(Err(std::io::Error::other(e))),
            }
        });
        builder = builder.body(reqwest::Body::wrap_stream(req_stream));

        let upstream_resp = builder
            .send()
            .await
            .map_err(|e| Self::send_error(e, &url, "proxy forward failed"))?;

        let status = StatusCode::from_u16(upstream_resp.status().as_u16())
            .unwrap_or(StatusCode::BAD_GATEWAY);

        let mut response = Response::builder()
            .status(status)
            .extension(RelayedResponse);
        for (name, value) in upstream_resp.headers() {
            if !is_hop_by_hop(name.as_str()) {
                response = response.header(name, value);
            }
        }

        let resp_stream = upstream_resp.bytes_stream();
        response
            .body(Body::from_stream(resp_stream))
            .map_err(|_| ProxyError::Upstream(StatusCode::INTERNAL_SERVER_ERROR))
    }

    /// `forward()`, plus a copy of the request and the response for traffic observation (`server::observation`). Only
    /// called for a service a user chose to observe; the default path never captures.
    ///
    /// Each side is captured only when its size is known and within `max_buffer`:
    /// - a request with a larger Content-Length, or sent in chunks (size unknown), goes through `forward()` unchanged
    ///   and returns no capture; a request with neither header (a GET without body, typically) has an empty body and is
    ///   captured;
    /// - a response with the same problem (checked once the backend answered) is still streamed to the client, and no
    ///   capture is returned.
    ///
    /// Either way the client gets exactly what `forward()` would have sent; only the capture is missing. The one
    /// exception is malformed HTTP that hyper never lets through on a real connection: a request with neither header
    /// carrying a body larger than `max_buffer` would get 413.
    ///
    /// A captured request is buffered before its target is judged or anything is sent, so that a relay that fails
    /// (target refused, backend unreachable or silent, response cut) still hands back the request with its error.
    pub async fn forward_with_capture(
        &self,
        target_base: &str,
        remaining_path: &str,
        req: Request<Body>,
        max_buffer: usize,
    ) -> Result<(Response<Body>, Option<ProxyCaptureRaw>), RelayFailure> {
        let (parts, body) = req.into_parts();

        let request_content_length = parts
            .headers
            .get(axum::http::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<usize>().ok());
        // With neither Content-Length nor chunked encoding, HTTP defines the body as empty: safe to buffer. Only a body of
        // truly unknown size (chunked) falls back to plain streaming.
        let is_chunked = parts
            .headers
            .get(axum::http::header::TRANSFER_ENCODING)
            .is_some();
        let capturable_request = match request_content_length {
            Some(n) => n <= max_buffer,
            None => !is_chunked,
        };

        if !capturable_request {
            let rebuilt = Request::from_parts(parts, body);
            let resp = self
                .forward(target_base, remaining_path, rebuilt)
                .await
                .map_err(RelayFailure::without_request)?;
            return Ok((resp, None));
        }

        let request_query_params: HashMap<String, String> = parts
            .uri
            .query()
            .map(|q| {
                url::form_urlencoded::parse(q.as_bytes())
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect()
            })
            .unwrap_or_default();
        let url = target_url(target_base, remaining_path, parts.uri.query());

        let method = reqwest::Method::from_bytes(parts.method.as_str().as_bytes())
            .unwrap_or(reqwest::Method::GET);
        let mut builder = self.client.request(method, &url);

        let original_host = parts
            .headers
            .get("host")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let request_content_type = parts
            .headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());

        let mut request_headers = HashMap::new();
        for (name, value) in &parts.headers {
            let name_str = name.as_str();
            if is_hop_by_hop(name_str) {
                continue;
            }
            builder = builder.header(name, value);
            if let Ok(v) = value.to_str() {
                request_headers.insert(name_str.to_string(), v.to_string());
            }
        }
        let mark = self.hop_mark(
            &RelayingService::of(&parts.extensions),
            parts.method.as_str(),
            &url,
        );
        for (name, value) in forwarding_headers(&original_host, &mark) {
            builder = builder.header(name, value);
        }

        let body_bytes = axum::body::to_bytes(body, max_buffer).await.map_err(|e| {
            tracing::error!(error = %e, "observed request body exceeds capture buffer");
            RelayFailure::without_request(ProxyError::Upstream(StatusCode::PAYLOAD_TOO_LARGE))
        })?;
        builder = builder.body(body_bytes.clone());
        let request = CapturedRequestRaw {
            host: (!original_host.is_empty()).then_some(original_host),
            query: parts.uri.query().map(str::to_string),
            query_params: request_query_params,
            headers: request_headers,
            body: body_bytes.to_vec(),
            content_type: request_content_type,
        };
        if let Err(error) = self.check_address(&url) {
            return Err(RelayFailure {
                error,
                cause: FailureCause::RefusedTarget,
                detail: None,
                request: Some(Box::new(request)),
            });
        }

        let upstream_resp = match builder.send().await {
            Ok(resp) => resp,
            Err(e) => {
                let what = "proxy forward (observed) failed";
                return Err(RelayFailure::of_client(e, &url, what, false, request));
            }
        };

        let status = StatusCode::from_u16(upstream_resp.status().as_u16())
            .unwrap_or(StatusCode::BAD_GATEWAY);
        let response_content_type = upstream_resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let response_content_length = upstream_resp.content_length();

        let mut response_builder = Response::builder()
            .status(status)
            .extension(RelayedResponse);
        let mut response_headers = HashMap::new();
        for (name, value) in upstream_resp.headers() {
            let name_str = name.as_str();
            if is_hop_by_hop(name_str) {
                continue;
            }
            response_builder = response_builder.header(name, value);
            if let Ok(v) = value.to_str() {
                response_headers.insert(name_str.to_string(), v.to_string());
            }
        }

        // A response the builder refuses cannot come from hyper, which parsed it: the same answer as `forward()`.
        let unbuildable = |_| {
            RelayFailure::without_request(ProxyError::Upstream(StatusCode::INTERNAL_SERVER_ERROR))
        };
        if !matches!(response_content_length, Some(n) if (n as usize) <= max_buffer) {
            let resp_stream = upstream_resp.bytes_stream();
            let resp = response_builder
                .body(Body::from_stream(resp_stream))
                .map_err(unbuildable)?;
            return Ok((resp, None));
        }

        let response_bytes = match upstream_resp.bytes().await {
            Ok(bytes) => bytes,
            Err(e) => {
                let what = "reading observed response body failed";
                return Err(RelayFailure::of_client(e, &url, what, true, request));
            }
        };
        let resp = response_builder
            .body(Body::from(response_bytes.clone()))
            .map_err(unbuildable)?;

        let capture = ProxyCaptureRaw {
            request,
            response_status: status.as_u16(),
            response_headers,
            response_body: response_bytes,
            response_content_type,
        };
        Ok((resp, Some(capture)))
    }
}

/// The raw request and response captured by `ProxyClient::forward_with_capture` when both sides could be buffered,
/// complete; truncating them for storage (`server::observation::max_body_size`) is the caller's job.
#[derive(Debug, Clone)]
pub struct ProxyCaptureRaw {
    pub request: CapturedRequestRaw,
    pub response_status: u16,
    pub response_headers: HashMap<String, String>,
    /// The very bytes relayed, shared with the response's body rather than copied.
    pub response_body: axum::body::Bytes,
    pub response_content_type: Option<String>,
}

/// The request side of an observed relay, as the caller sent it (hop-by-hop headers left out, the forwarding headers
/// not added), complete.
#[derive(Debug, Clone)]
pub struct CapturedRequestRaw {
    /// The request's `Host`: Mimicway's own address as the caller reached it, which the relayed request does not carry
    /// (the backend gets its own host, and this one in `X-Forwarded-Host`).
    pub host: Option<String>,
    /// The query as the caller wrote it, `None` without `?`: order, repeated names and encoding kept.
    pub query: Option<String>,
    pub query_params: HashMap<String, String>,
    /// The headers whose value is visible ASCII; one value per name.
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
    pub content_type: Option<String>,
}

/// The backend URL a request is relayed to. One slash is taken from the start of the path, not all: a path that
/// starts with empty segments (`//a`) reaches the backend as the caller wrote it. An empty query (`?`) is kept. A
/// request to the service's own address (nothing left of the path) reaches the target as written, without a slash
/// added: a target is often the address of one endpoint (`/ws/Orders`), which may not answer at `/ws/Orders/`.
pub(crate) fn target_url(target_base: &str, remaining_path: &str, query: Option<&str>) -> String {
    if remaining_path.is_empty() {
        return match query {
            Some(q) => format!("{target_base}?{q}"),
            None => target_base.to_string(),
        };
    }
    let path = remaining_path.strip_prefix('/').unwrap_or(remaining_path);
    let base = target_base.trim_end_matches('/');
    match query {
        Some(q) => format!("{base}/{path}?{q}"),
        None => format!("{base}/{path}"),
    }
}

/// Why the relay sends nothing to a target, whatever the list of allowed targets says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TargetRefusal {
    /// The text of the target names no host: the path of the request would choose where it goes.
    NoHost,
    /// The target names its host, in a scheme the HTTP client does not speak.
    Scheme(String),
}

impl TargetRefusal {
    /// For people, in the language of the request: the sentences with which saving refuses the same targets.
    pub(crate) fn message(&self) -> String {
        use crate::i18n::tr;
        match self {
            TargetRefusal::NoHost => tr(
                "The target must be an absolute address that names its host, such as http://host:port/path: without one, the path of each request would choose where it goes.",
                &[],
            ),
            TargetRefusal::Scheme(scheme) => tr(
                "The relay speaks HTTP and HTTPS only: a target that starts with {0}:// would never be reached. Write it with http:// or https://.",
                &[scheme],
            ),
        }
    }
}

/// Why the relay does not send a request to `url`, a target with the request's path appended (`target_url`); the one
/// rule of the relay and of the availability check. Saving refuses these targets, but a configuration file or a backup
/// is not checked when it is read. As when saving, a target that names no host gets the host's reason: the parser
/// reads `localhost:8080` as the scheme `localhost`, which the text does not start with.
pub(crate) fn target_refusal(target_base: &str, url: &str) -> Option<TargetRefusal> {
    use crate::server::validation::{target_names_its_host, unrelayed_scheme};
    match unrelayed_scheme(target_base) {
        Some(scheme) if target_names_its_host(target_base) => Some(TargetRefusal::Scheme(scheme)),
        Some(_) => Some(TargetRefusal::NoHost),
        None => (!stays_on_target(target_base, url)).then_some(TargetRefusal::NoHost),
    }
}

/// True when `url`, a target with a request's path appended (`target_url`), goes where the target says: the same
/// scheme, host and port. With a target that names its host, the path, appended after a slash, can never change them;
/// a target without a host (`http:`, `http:/`, saved before saving refused one) has no origin, and a path that starts
/// with `//` would name the host itself.
pub(crate) fn stays_on_target(target_base: &str, url: &str) -> bool {
    let (Ok(target), Ok(url)) = (url::Url::parse(target_base), url::Url::parse(url)) else {
        return false;
    };
    // An opaque origin (no host) is equal to no other.
    target.origin() == url.origin()
}

/// Host and port of a URL for the TCP check: the URL's port, else the one of its scheme (443 for https, 80 for http).
fn host_and_port(url: &str) -> Option<(url::Host<String>, u16)> {
    let parsed = url::Url::parse(url).ok()?;
    Some((parsed.host()?.to_owned(), parsed.port_or_known_default()?))
}

fn borrowed(host: &url::Host<String>) -> url::Host<&str> {
    match host {
        url::Host::Domain(name) => url::Host::Domain(name.as_str()),
        url::Host::Ipv4(address) => url::Host::Ipv4(*address),
        url::Host::Ipv6(address) => url::Host::Ipv6(*address),
    }
}

/// 504 when the backend did not answer in time, 502 for any other failure to reach it.
fn upstream_error_status(e: &reqwest::Error) -> StatusCode {
    if e.is_timeout() {
        StatusCode::GATEWAY_TIMEOUT
    } else {
        StatusCode::BAD_GATEWAY
    }
}

/// What the relay adds to the request it sends on, after the caller's own headers of the same name: where the caller
/// reached Mimicway, which the backend cannot see otherwise, and the hop mark of this request (`hop_mark`).
fn forwarding_headers<'a>(
    original_host: &'a str,
    mark: &'a str,
) -> impl Iterator<Item = (&'static str, &'a str)> {
    let host = (!original_host.is_empty()).then_some(("x-forwarded-host", original_host));
    host.into_iter()
        .chain([("x-forwarded-proto", "http"), (HOP_HEADER, mark)])
}

pub(crate) fn is_hop_by_hop(name: &str) -> bool {
    matches!(
        name,
        "host"
            | "connection"
            | "transfer-encoding"
            | "keep-alive"
            | "te"
            | "trailers"
            | "upgrade"
            | "proxy-authorization"
            | "proxy-connection"
    )
}

#[cfg(test)]
mod judge;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_client_creates_successfully() {
        let _client = ProxyClient::new();
    }

    #[tokio::test]
    async fn forward_to_invalid_host_returns_bad_gateway() {
        let client = ProxyClient::new();
        let req = Request::builder()
            .method("GET")
            .uri("/test")
            .body(Body::empty())
            .unwrap();

        let result = client.forward("http://127.0.0.1:1", "/test", req).await;
        assert_eq!(
            result.unwrap_err(),
            ProxyError::Upstream(StatusCode::BAD_GATEWAY)
        );
    }

    /// A failure of the network (a closed port, a name that does not resolve, no answer in time) is no refusal, with
    /// a list that admits the target or without one.
    #[tokio::test]
    async fn a_target_the_network_does_not_reach_is_unreachable_and_not_refused() {
        // A socket whose queue is full: the kernel drops further connections, which wait until their timeout.
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let silent = socket.listen(1).unwrap();
        let address = silent.local_addr().unwrap();
        let mut queued = Vec::new();
        while let Ok(Ok(stream)) = tokio::time::timeout(
            Duration::from_millis(200),
            tokio::net::TcpStream::connect(address),
        )
        .await
        {
            queued.push(stream);
            assert!(queued.len() < 64, "the queue never fills");
        }
        let listed = AllowedTargets::parse("127.0.0.1, *.invalid").unwrap();
        for client in [ProxyClient::new(), ProxyClient::restricted(listed)] {
            let silent_url = format!("http://{address}");
            let (closed, unknown, silent) = tokio::join!(
                client.ping("http://127.0.0.1:1"),
                client.ping("http://nowhere.invalid"),
                client.ping(&silent_url),
            );
            for (what, status) in [
                ("closed", closed),
                ("unknown", unknown),
                ("silent", silent.clone()),
            ] {
                assert!(!status.reachable && !status.refused, "{what}: {status:?}");
                assert!(status.error.is_some(), "{what}");
            }
            assert_eq!(silent.error.as_deref(), Some("no answer after 3 s"));
        }
    }

    #[tokio::test]
    async fn ping_reachable_host_returns_reachable_via_tcp_only() {
        // A bare TCP listener with no HTTP server behind it: an HTTP request would never get a proper answer, so reachable
        // = true shows that only the TCP handshake counts.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = listener.accept().await;
        });

        let client = ProxyClient::new();
        let status = client.ping(&format!("http://{addr}")).await;
        assert!(status.reachable);
        assert!(status.error.is_none());
    }

    // The instant of a check, whatever its outcome, read against the system clock before and after it.
    #[tokio::test]
    async fn every_ping_is_dated_between_the_clock_readings_around_it() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let reachable = format!("http://{}", listener.local_addr().unwrap());
        let client = ProxyClient::new();
        let clock = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64
        };
        for url in [reachable.as_str(), "http://127.0.0.1:1", "not a url"] {
            let before = clock();
            let status = client.ping(url).await;
            let after = clock();
            assert!(
                (before..=after).contains(&status.checked_at),
                "{url}: {before} <= {} <= {after}",
                status.checked_at
            );
        }
    }

    #[test]
    fn the_read_timeout_setting_is_a_whole_number_of_seconds_above_zero() {
        let cases = [
            (None, 120),
            (Some(""), 120),
            (Some("0"), 120),
            (Some(" 0 "), 120),
            (Some("1"), 1),
            (Some("2"), 2),
            (Some(" 30\n"), 30),
            (Some("120"), 120),
            (Some("-1"), 120),
            (Some("1.5"), 120),
            (Some("5s"), 120),
            (Some("18446744073709551615"), u64::MAX),
            (Some("18446744073709551616"), 120),
        ];
        for (setting, secs) in cases {
            assert_eq!(
                read_timeout(setting),
                Duration::from_secs(secs),
                "{setting:?}"
            );
        }
        // Read from the environment the tests run in, set or not.
        let setting = std::env::var("PROXY_READ_TIMEOUT_SECS").ok();
        assert_eq!(read_timeout_from_env(), read_timeout(setting.as_deref()));
        assert_eq!(
            ProxyClient::read_timeout_secs(),
            read_timeout(setting.as_deref()).as_secs()
        );
    }

    #[test]
    fn ping_never_issues_http_request() {
        // Parsing only, no network I/O: resolving the host and port never sends a request.
        let (host, port) = host_and_port("http://example.invalid:1234/some/business/path").unwrap();
        assert_eq!(host, url::Host::Domain("example.invalid".to_string()));
        assert_eq!(port, 1234);
    }

    #[test]
    fn host_and_port_explicit_port() {
        assert_eq!(
            host_and_port("http://svc.default.svc:9090").unwrap(),
            (url::Host::Domain("svc.default.svc".to_string()), 9090)
        );
    }

    #[test]
    fn host_and_port_defaults_http_80() {
        assert_eq!(
            host_and_port("http://svc.default.svc").unwrap(),
            (url::Host::Domain("svc.default.svc".to_string()), 80)
        );
    }

    #[test]
    fn host_and_port_defaults_https_443() {
        assert_eq!(
            host_and_port("https://secure.example.com").unwrap(),
            (url::Host::Domain("secure.example.com".to_string()), 443)
        );
    }

    #[test]
    fn host_and_port_of_no_url_is_none() {
        assert!(host_and_port("not a url at all").is_none());
        assert!(host_and_port("").is_none());
    }

    #[test]
    fn target_url_joins_base_and_path_with_one_slash() {
        let url = target_url("http://svc.default.svc:8080/", "/api/users", None);
        assert_eq!(url, "http://svc.default.svc:8080/api/users");
        assert_eq!(
            target_url("http://svc:8080", "api/v1", Some("a=1")),
            "http://svc:8080/api/v1?a=1"
        );
    }

    #[test]
    fn target_url_keeps_empty_leading_segments_and_an_empty_query() {
        assert_eq!(target_url("http://svc/", "//a", None), "http://svc//a");
        assert_eq!(target_url("http://svc", "/x", Some("")), "http://svc/x?");
    }

    #[test]
    fn target_url_adds_nothing_to_the_target_for_the_services_own_address() {
        assert_eq!(
            target_url("http://svc/ws/Orders", "", None),
            "http://svc/ws/Orders"
        );
        assert_eq!(
            target_url("http://svc/ws/Orders", "", Some("wsdl")),
            "http://svc/ws/Orders?wsdl"
        );
        assert_eq!(target_url("http://svc/ws/", "", None), "http://svc/ws/");
        assert_eq!(
            target_url("http://svc/ws/Orders", "/", None),
            "http://svc/ws/Orders/"
        );
    }

    #[test]
    fn a_target_without_a_host_never_lets_the_path_choose_one() {
        for target in ["http:", "http:/", "https:", "HTTP:/"] {
            let url = target_url(target, "//127.0.0.1:8080/x", None);
            // The exploit: the path names the host.
            let scheme = target.trim_end_matches(['/', ':']);
            assert_eq!(url, format!("{scheme}://127.0.0.1:8080/x"));
            assert!(!stays_on_target(target, &url), "{target} -> {url}");
        }
        assert!(stays_on_target(
            "http://svc/",
            &target_url("http://svc/", "//a", None)
        ));
        assert!(!stays_on_target("http://svc/", "http://other/x"));
        assert!(!stays_on_target("http://svc/", "https://svc/x"));
        assert!(!stays_on_target("http://svc:8080/", "http://svc:8081/x"));
        assert!(!stays_on_target("http://svc/", "not a url"));
    }

    use proptest::prelude::{Strategy, prop};

    /// The characters that end an authority or begin one, and what a target may hold after its host.
    fn arb_target() -> impl Strategy<Value = String> {
        (
            prop::sample::select(vec!["http", "https", "HTTP"]),
            prop::sample::select(vec!["://", ":/", ":", ":///", "://u@", "://u:p@", "//"]),
            prop::sample::select(vec!["svc", "127.0.0.1", "[::1]", "", "a.b-c", "@", ":"]),
            prop::sample::select(vec!["", ":8080", ":"]),
            "[/a-z?#@:%.\\\\]{0,8}",
        )
            .prop_map(|(scheme, separator, host, port, rest)| {
                format!("{scheme}{separator}{host}{port}{rest}")
            })
    }

    proptest::proptest! {
        #![proptest_config(crate::test_seed::config(4096, 0x6f6e_5f74_6172_6765))]

        /// Whatever the path of a request, a target that saving accepts keeps the relay on its scheme, host and port,
        /// read by the URL parser of the HTTP client: a path made of what ends an authority or begins one (`/`, `\`,
        /// `@`, `:`, `?`, `#`, `%2f`) never names another host.
        #[test]
        fn a_path_never_takes_the_relay_off_a_target_that_saving_accepts(
            target in arb_target(),
            path in "/{0,3}[/a-z0-9@:?#%.\\\\]{0,12}",
            query in proptest::option::of("[a-z=&/@:]{0,6}"),
        ) {
            let accepted = crate::server::validation::target_names_its_host(&target);
            let url = target_url(&target, &path, query.as_deref());
            if accepted {
                let (base, relayed) = (url::Url::parse(&target).unwrap(), url::Url::parse(&url).unwrap());
                let same = base.scheme() == relayed.scheme()
                    && base.host_str() == relayed.host_str()
                    && base.port_or_known_default() == relayed.port_or_known_default();
                proptest::prop_assert!(same, "{} -> {}", target, url);
                proptest::prop_assert!(stays_on_target(&target, &url), "{} -> {}", target, url);
            }
        }
    }

    #[test]
    fn the_drawn_targets_fall_on_both_sides_of_the_rule() {
        use proptest::strategy::ValueTree;
        let mut runner = proptest::test_runner::TestRunner::new(crate::test_seed::config(
            1,
            0x6f6e_5f74_6172_6765,
        ));
        let (mut accepted, mut refused) = (0, 0);
        for _ in 0..4096 {
            let target = arb_target().new_tree(&mut runner).unwrap().current();
            if crate::server::validation::target_names_its_host(&target) {
                accepted += 1;
            } else {
                refused += 1;
            }
        }
        assert!(
            accepted >= 512 && refused >= 512,
            "accepted {accepted}, refused {refused}"
        );
    }

    /// Schemes the relay's HTTP client speaks or refuses: the usual ones, those that look like them, and any the URL
    /// grammar allows.
    fn arb_scheme() -> impl Strategy<Value = String> {
        proptest::prop_oneof![
            prop::sample::select(vec![
                "http", "https", "HTTP", "hTTps", "ftp", "ws", "wss", "file", "data", "foo",
                "httpx", "http+s", "shttp", "git",
            ])
            .prop_map(str::to_owned),
            "[a-zA-Z][a-zA-Z0-9+.-]{0,5}",
        ]
    }

    /// Saving accepts a target exactly when the relay's own HTTP client would send to it: a target in a scheme the
    /// client refuses (`ftp`, `ws`, `file`, `foo`…) is refused when saved, and one it speaks is saved. Judged by the
    /// client itself, on a local port where nothing listens: a refused scheme fails before any connection (a builder
    /// error), a spoken one fails to connect.
    #[tokio::test]
    async fn saving_accepts_a_scheme_exactly_when_the_relay_client_speaks_it() {
        use proptest::strategy::ValueTree;
        let mut runner = proptest::test_runner::TestRunner::new(crate::test_seed::config(
            1,
            0x7363_6865_6d65_7321,
        ));
        let client = ProxyClient::new().client;
        let port = crate::test_ports::reserve_port();
        let (mut spoken, mut refused) = (0, 0);
        for _ in 0..512 {
            let scheme = arb_scheme().new_tree(&mut runner).unwrap().current();
            let target = format!("{scheme}://127.0.0.1:{port}/x");
            let service: crate::models::Service = serde_json::from_value(serde_json::json!({
                "name": "relay", "listen_path": "", "real_target_url": target,
                "is_mocked": false, "rewrite_directory_urls": false, "group_name": null,
                "wsdl_mode": "auto", "rules": []
            }))
            .unwrap();
            let saved = crate::server::validation::validate_service(&service).is_ok();
            let speaks = match client.get(&target).send().await {
                Ok(_) => true,
                Err(e) => !e.is_builder(),
            };
            assert_eq!(saved, speaks, "{target}");
            if speaks {
                spoken += 1;
            } else {
                refused += 1;
            }
        }
        // About 73 spoken and 439 refused are expected: 32 on each side leaves room for any seed explored by hand.
        assert!(
            spoken >= 32 && refused >= 32,
            "spoken {spoken}, refused {refused}"
        );
    }

    /// The marks are counted one by one, on lines of their own or folded with commas, whoever put them; the sentence
    /// names the bound it applies.
    #[test]
    fn a_request_is_in_a_loop_once_it_went_through_as_many_relays_as_one_may() {
        let client = ProxyClient::new();
        let judged = |lines: usize, folded: usize| {
            let mut headers = axum::http::HeaderMap::new();
            for i in 0..lines {
                headers.append(HOP_HEADER, format!("{i:016x}").parse().unwrap());
            }
            let values: Vec<_> = (0..folded).map(|i| format!("f{i:015x}")).collect();
            // An empty element, which a list may hold (RFC 9110 §5.6.1), is no mark.
            headers.append(
                HOP_HEADER,
                format!("{},, ", values.join(", ")).parse().unwrap(),
            );
            client.relay_loop(
                &RelayingService::default(),
                "GET",
                "/a/x",
                "http://svc/x",
                &headers,
            )
        };
        for folded in [0, 1, 7, MAX_HOPS - 1] {
            assert_eq!(judged(MAX_HOPS - 1 - folded, folded), None, "{folded}");
            assert_eq!(
                judged(MAX_HOPS - folded, folded),
                Some(RELAY_TOO_LONG),
                "{folded}"
            );
        }
        assert_eq!(judged(0, 100), Some(RELAY_TOO_LONG));
        // A request that came back says so, however many relays it went through.
        let svc = RelayingService::default();
        let mut headers = axum::http::HeaderMap::new();
        for _ in 0..MAX_HOPS {
            let mark = client.hop_mark(&svc, "GET", "http://svc/a/x");
            headers.append(HOP_HEADER, mark.parse().unwrap());
        }
        let said = client.relay_loop(&svc, "GET", "/a/x", "http://svc/x", &headers);
        assert_eq!(said, Some(RELAY_LOOP));
        assert!(RELAY_TOO_LONG.contains(&format!("through {MAX_HOPS} relays")));
    }

    /// A hop mark is sixteen hexadecimal digits of a keyed hash: two clients (two instances) never give the same one
    /// for a request, and one client gives one mark per method, path and query, whatever the origin and fragment.
    #[test]
    fn a_hop_mark_names_nothing_and_differs_from_one_client_to_the_next() {
        let (one, other) = (ProxyClient::new(), ProxyClient::new());
        let svc = RelayingService {
            group: Some("shop".into()),
            name: "orders".into(),
        };
        let mark = one.hop_mark(&svc, "GET", "http://svc:8080/orders/42?q=1#f");
        assert_eq!(mark.len(), 16);
        assert!(mark.bytes().all(|b| b.is_ascii_hexdigit()), "{mark}");
        assert_eq!(
            mark,
            one.hop_mark(&svc, "GET", "https://elsewhere/orders/42?q=1")
        );
        assert_ne!(
            mark,
            other.hop_mark(&svc, "GET", "http://svc:8080/orders/42?q=1")
        );
        assert_ne!(
            mark,
            one.hop_mark(&svc, "POST", "http://svc:8080/orders/42?q=1")
        );
        assert_ne!(
            mark,
            one.hop_mark(&svc, "GET", "http://svc:8080/orders/42?q=2")
        );
        assert_ne!(mark, one.hop_mark(&svc, "GET", "http://svc:8080/orders/42"));
        // Another service of the same instance, by its name or its group, marks the same request otherwise.
        for (group, name) in [
            (Some("shop"), "billing"),
            (None, "orders"),
            (Some("other"), "orders"),
        ] {
            let service = RelayingService {
                group: group.map(str::to_owned),
                name: name.into(),
            };
            assert_ne!(
                mark,
                one.hop_mark(&service, "GET", "http://svc:8080/orders/42?q=1")
            );
        }
    }

    /// The marks are read from every `mimicway-hop` line, and from values an intermediary folded into one with commas;
    /// a value that is not text, or no mark at all, is not a loop.
    #[test]
    fn a_request_comes_back_when_any_of_its_marks_is_this_clients() {
        let client = ProxyClient::new();
        let svc = RelayingService::default();
        let url = "http://svc/back/x?q=1";
        let mark = client.hop_mark(&svc, "GET", url);
        let headers = |values: &[&[u8]]| {
            let mut map = axum::http::HeaderMap::new();
            for value in values {
                map.append(
                    HOP_HEADER,
                    axum::http::HeaderValue::from_bytes(value).unwrap(),
                );
            }
            map
        };
        let came = |values: &[&[u8]]| {
            client.came_back(
                &svc,
                "GET",
                "/back/x?q=1",
                "http://other/y",
                &headers(values),
            )
        };
        assert!(came(&[mark.as_bytes()]));
        assert!(came(&[b"0123456789abcdef", mark.as_bytes()]));
        assert!(came(&[format!("0123456789abcdef, {mark}").as_bytes()]));
        assert!(came(&[format!("{mark} ,x").as_bytes()]));
        assert!(!came(&[]));
        assert!(!came(&[b"0123456789abcdef", b"\xff"]));
        assert!(!came(&[&[0xff, b'a']]));
        // Another method, or the same mark from another client, is another request.
        assert!(!client.came_back(
            &svc,
            "POST",
            "/back/x?q=1",
            "http://other/y",
            &headers(&[mark.as_bytes()])
        ));
        assert!(!ProxyClient::new().came_back(
            &svc,
            "GET",
            "/back/x?q=1",
            "http://other/y",
            &headers(&[mark.as_bytes()])
        ));
        // Another service of the same instance, reached with the same path through a backend that passes the mark on,
        // is not the one that relayed it.
        let other = RelayingService {
            group: None,
            name: "other".into(),
        };
        assert!(!client.came_back(
            &other,
            "GET",
            "/back/x?q=1",
            url,
            &headers(&[mark.as_bytes()])
        ));
        // What it would send now carries the mark: it went round and comes back the same.
        assert!(client.came_back(&svc, "GET", "/elsewhere", url, &headers(&[mark.as_bytes()])));
    }

    use crate::server::test_support::capture_one_raw_request;

    #[tokio::test]
    async fn forward_preserves_query_headers_method_and_body() {
        let (port_tx, port_rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(capture_one_raw_request(port_tx));
        let port = port_rx.await.unwrap();

        let client = ProxyClient::new();
        let req = Request::builder()
            .method("POST")
            .uri("/svc/foo?a=1&b=two")
            .header("x-custom-header", "custom-value")
            .body(Body::from("payload-body"))
            .unwrap();

        let target_base = format!("http://127.0.0.1:{port}");
        let _ = client.forward(&target_base, "/foo", req).await;

        let raw = server.await.unwrap();

        let request_line = raw.lines().next().unwrap_or("");
        assert!(
            request_line.starts_with("POST "),
            "method not preserved: {request_line}"
        );
        assert!(
            request_line.contains("?a=1&b=two"),
            "query params missing from request line: {request_line}"
        );
        assert!(
            raw.to_lowercase().contains("x-custom-header: custom-value"),
            "custom header missing:\n{raw}"
        );
        // The body is streamed with chunked encoding, which wraps the payload in hexadecimal sizes and a terminator: look
        // for it as a substring.
        assert!(
            raw.contains("payload-body"),
            "body missing/incomplete:\n{raw}"
        );
    }

    // What both relays add, read in the raw request the backend receives: where the caller reached Mimicway (when the
    // request says it), and the scheme, after the caller's own headers of the same names.
    #[tokio::test]
    async fn both_relays_tell_the_backend_where_the_caller_reached_mimicway() {
        for observed in [false, true] {
            for host in [None, Some("mimic.test:7342")] {
                let (port_tx, port_rx) = tokio::sync::oneshot::channel();
                let server = tokio::spawn(capture_one_raw_request(port_tx));
                let target_base = format!("http://127.0.0.1:{}", port_rx.await.unwrap());
                let mut req = Request::builder()
                    .method("GET")
                    .uri("/svc/a")
                    .header("x-forwarded-proto", "https");
                if let Some(host) = host {
                    req = req.header("host", host);
                }
                let req = req.body(Body::empty()).unwrap();
                let client = ProxyClient::new();
                if observed {
                    let _ = client
                        .forward_with_capture(&target_base, "/a", req, 1024)
                        .await;
                } else {
                    let _ = client.forward(&target_base, "/a", req).await;
                }
                let raw = server.await.unwrap().to_ascii_lowercase();
                let lines: Vec<&str> = raw.lines().collect();
                let forwarded_host: Vec<&str> = lines
                    .iter()
                    .filter_map(|line| line.strip_prefix("x-forwarded-host: "))
                    .collect();
                let forwarded_proto: Vec<&str> = lines
                    .iter()
                    .filter_map(|line| line.strip_prefix("x-forwarded-proto: "))
                    .collect();
                let case = format!("observed {observed}, host {host:?}:\n{raw}");
                assert_eq!(
                    forwarded_host,
                    host.into_iter().collect::<Vec<_>>(),
                    "{case}"
                );
                assert_eq!(forwarded_proto, ["https", "http"], "{case}");
            }
        }
    }

    /// A small local Axum server for the `forward_with_capture` tests: they need real HTTP responses with a
    /// Content-Length present or deliberately absent, to reach both the captured and the streamed branches.
    async fn spawn_test_target(
        body: &'static str,
        chunked: bool,
    ) -> (String, tokio::task::JoinHandle<()>) {
        use axum::response::IntoResponse;
        use axum::routing::any;

        async fn respond_fixed(
            axum::extract::State(body): axum::extract::State<&'static str>,
        ) -> impl IntoResponse {
            ([("content-type", "application/json")], body)
        }

        async fn respond_chunked(
            axum::extract::State(body): axum::extract::State<&'static str>,
        ) -> impl IntoResponse {
            let stream = futures_util::stream::once(async move {
                Ok::<_, std::io::Error>(axum::body::Bytes::from_static(body.as_bytes()))
            });
            axum::body::Body::from_stream(stream)
        }

        let app = if chunked {
            axum::Router::new()
                .route("/{*rest}", any(respond_chunked))
                .with_state(body)
        } else {
            axum::Router::new()
                .route("/{*rest}", any(respond_fixed))
                .with_state(body)
        };

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn forward_with_capture_captures_small_request_and_response() {
        let (target_base, _server) = spawn_test_target(r#"{"id":1}"#, false).await;
        let client = ProxyClient::new();
        let req = Request::builder()
            .method("POST")
            .uri("/svc/orders?id=1")
            .header("content-type", "application/json")
            .header("content-length", r#"{"q":true}"#.len().to_string())
            .body(Body::from(r#"{"q":true}"#))
            .unwrap();

        let (resp, capture) = client
            .forward_with_capture(&target_base, "/orders", req, 10 * 1024)
            .await
            .unwrap();

        assert_eq!(resp.status(), StatusCode::OK);
        let capture = capture.expect("small request+response must be captured");
        assert_eq!(capture.request.query_params.get("id").unwrap(), "1");
        assert_eq!(capture.request.body, br#"{"q":true}"#);
        assert_eq!(capture.response_status, 200);
        assert_eq!(&capture.response_body[..], br#"{"id":1}"#);
        assert_eq!(
            capture.response_content_type.as_deref(),
            Some("application/json")
        );

        let body = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
        assert_eq!(&body[..], br#"{"id":1}"#);
    }

    // The address the caller reached Mimicway at, kept only when the request names one.
    #[tokio::test]
    async fn the_capture_keeps_the_callers_host_only_when_it_has_one() {
        let (target_base, _server) = spawn_test_target("{}", false).await;
        let client = ProxyClient::new();
        for (host, kept) in [
            (None, None),
            (Some(""), None),
            (Some("mimic.test:7342"), Some("mimic.test:7342")),
        ] {
            let mut req = Request::builder().method("GET").uri("/svc/a");
            if let Some(host) = host {
                req = req.header("host", host);
            }
            let (_, capture) = client
                .forward_with_capture(&target_base, "/a", req.body(Body::empty()).unwrap(), 1024)
                .await
                .unwrap();
            assert_eq!(capture.unwrap().request.host.as_deref(), kept, "{host:?}");
        }
    }

    #[tokio::test]
    async fn forward_with_capture_skips_when_request_too_large_for_buffer() {
        let (target_base, _server) = spawn_test_target(r#"{"id":1}"#, false).await;
        let client = ProxyClient::new();
        let req = Request::builder()
            .method("POST")
            .uri("/svc/orders")
            .header("content-length", "10")
            .body(Body::from("0123456789"))
            .unwrap();

        let (resp, capture) = client
            .forward_with_capture(&target_base, "/orders", req, 4)
            .await
            .unwrap();

        assert_eq!(resp.status(), StatusCode::OK);
        assert!(
            capture.is_none(),
            "a request larger than the buffer must never be captured"
        );
    }

    #[tokio::test]
    async fn forward_with_capture_skips_when_response_has_no_content_length() {
        let (target_base, _server) = spawn_test_target(r#"{"id":1}"#, true).await;
        let client = ProxyClient::new();
        let req = Request::builder()
            .method("GET")
            .uri("/svc/orders")
            .body(Body::empty())
            .unwrap();

        let (resp, capture) = client
            .forward_with_capture(&target_base, "/orders", req, 10 * 1024)
            .await
            .unwrap();

        assert_eq!(resp.status(), StatusCode::OK);
        assert!(
            capture.is_none(),
            "a response without Content-Length must never be captured"
        );
        // The traffic still reaches the client.
        let body = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
        assert_eq!(&body[..], br#"{"id":1}"#);
    }

    #[tokio::test]
    async fn a_backend_that_never_answers_gets_a_gateway_timeout() {
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = silent.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = silent.accept().await {
                held.push(socket);
            }
        });
        let client = ProxyClient::with_timeouts(
            std::time::Duration::from_secs(2),
            std::time::Duration::from_millis(300),
        );
        let started = std::time::Instant::now();
        let result = client
            .forward(&format!("http://{addr}"), "/x", Request::new(Body::empty()))
            .await;
        assert_eq!(
            result.err(),
            Some(ProxyError::Upstream(StatusCode::GATEWAY_TIMEOUT))
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    /// A request with a body, a query whose order and repeated names matter, a header and a host: what an observed
    /// relay buffers before sending anything.
    fn observed_post() -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri("/svc/ws?b=2&a=1&a=3")
            .header("host", "mimic.test:7342")
            .header("content-type", "text/xml")
            .header("content-length", "7")
            .header("x-trace", "t1")
            .body(Body::from("<ping/>"))
            .unwrap()
    }

    fn assert_kept(request: Option<Box<CapturedRequestRaw>>) {
        let request = request.expect("the request handed back with the failure");
        assert_eq!(request.body, b"<ping/>");
        assert_eq!(request.query.as_deref(), Some("b=2&a=1&a=3"));
        assert_eq!(request.query_params["b"], "2");
        assert_eq!(request.host.as_deref(), Some("mimic.test:7342"));
        assert_eq!(request.headers["x-trace"], "t1");
        assert_eq!(request.content_type.as_deref(), Some("text/xml"));
    }

    /// A backend that reads one request, writes `reply` as it is, then holds the connection open (`hold`) or closes it.
    async fn scripted_backend(reply: &'static [u8], hold: bool) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut seen = Vec::new();
            let mut chunk = [0u8; 1024];
            while !seen.ends_with(b"<ping/>") {
                match socket.read(&mut chunk).await {
                    Ok(n) if n > 0 => seen.extend_from_slice(&chunk[..n]),
                    _ => return,
                }
            }
            let _ = socket.write_all(reply).await;
            let _ = socket.flush().await;
            if hold {
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
        format!("http://{addr}")
    }

    fn short_timeouts() -> ProxyClient {
        ProxyClient::with_timeouts(Duration::from_secs(2), Duration::from_millis(300))
    }

    // Each way a relay fails, as the person reading the call is told it: the error the caller got is the one of
    // `forward()`, and the request comes back whole.
    #[tokio::test]
    async fn a_relay_to_a_closed_port_hands_back_its_request_as_unreachable() {
        let failure = ProxyClient::new()
            .forward_with_capture("http://127.0.0.1:1", "/ws", observed_post(), 1024)
            .await
            .unwrap_err();
        assert_eq!(failure.error, ProxyError::Upstream(StatusCode::BAD_GATEWAY));
        assert_eq!(failure.cause, FailureCause::Unreachable);
        let detail = failure.detail.clone().unwrap_or_default();
        assert!(detail.contains("refused"), "{detail}");
        assert!(!detail.contains("127.0.0.1"), "never the URL: {detail}");
        assert_kept(failure.request);
    }

    #[tokio::test]
    async fn a_backend_that_never_answers_hands_back_the_request_as_a_timeout() {
        let silent = scripted_backend(b"", true).await;
        let failure = short_timeouts()
            .forward_with_capture(&silent, "/ws", observed_post(), 1024)
            .await
            .unwrap_err();
        assert_eq!(
            failure.error,
            ProxyError::Upstream(StatusCode::GATEWAY_TIMEOUT)
        );
        assert_eq!(failure.cause, FailureCause::Timeout);
        assert!(failure.detail.is_some());
        assert_kept(failure.request);
    }

    #[tokio::test]
    async fn a_body_that_stops_coming_is_a_timeout_and_one_cut_short_is_interrupted() {
        let head = b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\nhello";
        for (hold, cause, status) in [
            (true, FailureCause::Timeout, StatusCode::GATEWAY_TIMEOUT),
            (false, FailureCause::Interrupted, StatusCode::BAD_GATEWAY),
        ] {
            let backend = scripted_backend(head, hold).await;
            let failure = short_timeouts()
                .forward_with_capture(&backend, "/ws", observed_post(), 1024)
                .await
                .unwrap_err();
            assert_eq!(failure.error, ProxyError::Upstream(status), "hold {hold}");
            assert_eq!(failure.cause, cause, "hold {hold}");
            assert_kept(failure.request);
        }
    }

    #[tokio::test]
    async fn an_answer_that_is_not_http_is_another_failure() {
        let backend = scripted_backend(b"this is not HTTP\r\n\r\n", false).await;
        let failure = short_timeouts()
            .forward_with_capture(&backend, "/ws", observed_post(), 1024)
            .await
            .unwrap_err();
        assert_eq!(failure.error, ProxyError::Upstream(StatusCode::BAD_GATEWAY));
        assert_eq!(failure.cause, FailureCause::Other);
        assert!(failure.detail.is_some());
        assert_kept(failure.request);
    }

    // Refused before anything is sent, whether the target is written as an address (judged on the URL) or as a name
    // (judged by the resolver): the request was read all the same, within its bound.
    #[tokio::test]
    async fn a_target_outside_the_list_hands_back_the_request_as_refused() {
        let client = ProxyClient::restricted(AllowedTargets::parse("10.0.0.0/8").unwrap());
        for (target, judged_by_resolver) in
            [("http://127.0.0.1:1", false), ("http://localhost:1", true)]
        {
            let failure = client
                .forward_with_capture(target, "/ws", observed_post(), 1024)
                .await
                .unwrap_err();
            assert_eq!(failure.error, ProxyError::Refused, "{target}");
            assert_eq!(failure.cause, FailureCause::RefusedTarget, "{target}");
            assert_eq!(failure.detail.is_some(), judged_by_resolver, "{target}");
            assert_kept(failure.request);
        }
    }

    // Streamed because its size is unknown: nothing was buffered, so nothing comes back with the failure.
    #[tokio::test]
    async fn a_streamed_request_that_fails_hands_back_no_request() {
        let req = Request::builder()
            .method("POST")
            .uri("/svc/ws")
            .header("transfer-encoding", "chunked")
            .body(Body::from("<ping/>"))
            .unwrap();
        let failure = ProxyClient::new()
            .forward_with_capture("http://127.0.0.1:1", "/ws", req, 1024)
            .await
            .unwrap_err();
        assert_eq!(failure.error, ProxyError::Upstream(StatusCode::BAD_GATEWAY));
        assert_eq!(failure.cause, FailureCause::Other);
        assert!(failure.detail.is_none());
        assert!(failure.request.is_none());
    }

    #[test]
    fn the_detail_of_a_failure_is_the_last_error_of_its_chain() {
        #[derive(Debug)]
        struct Wrapper(std::io::Error);
        impl std::fmt::Display for Wrapper {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("error sending request for url (http://secret@host/)")
            }
        }
        impl std::error::Error for Wrapper {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }
        let chain = Wrapper(std::io::Error::other("connection reset"));
        assert_eq!(innermost_error(&chain), "connection reset");
        assert_eq!(innermost_error(&std::io::Error::other("alone")), "alone");
    }

    #[test]
    fn the_log_shows_a_relayed_url_without_credentials_query_or_fragment() {
        for (url, logged) in [
            ("http://backend.test/a/b", "http://backend.test/a/b"),
            (
                "http://backend.test/a?api_key=secret",
                "http://backend.test/a",
            ),
            (
                "http://backend.test/a#token=secret",
                "http://backend.test/a",
            ),
            ("http://backend.test/a?x=1#y", "http://backend.test/a"),
            (
                "http://user:secret@backend.test/a?k=secret",
                "http://backend.test/a",
            ),
            ("http://backend.test/?", "http://backend.test/"),
            ("not a url?secret", "not a url"),
        ] {
            assert_eq!(loggable_url(url), logged, "{url}");
        }
    }
}
