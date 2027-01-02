//! How often one client may ask the management API: sign-ins that fail, and calls that change something. The services
//! are never counted here: this middleware sits on the routes of the API alone.
//!
//! - **Failed sign-ins** (`LOGIN_FAILURES_PER_MINUTE`, 10), per address: that many at once, then one more each time a
//!   share of the minute has passed. A sign-in takes its place before the provider is asked and gets it back unless the
//!   answer is 401: a thousand guesses sent together are refused past the tenth, and a sign-in that succeeds, or that
//!   the provider could not judge, costs nothing. One whose client left before the answer
//!   keeps its place.
//! - **Calls that change something** (`API_WRITES_PER_MINUTE`, 1,200: every method but `GET`, `HEAD` and `OPTIONS`),
//!   per signed-in user, or per address without authentication. They are counted once the token is checked: a flood of
//!   calls without a valid one is answered 401 and takes nothing from anyone.
//!
//! Past a limit: 429 at once, with the seconds to wait in `Retry-After`.
//!
//! The address is the one the connection comes from. Behind a reverse proxy, that is the proxy's, and everyone behind
//! it would share one limit: `TRUSTED_PROXIES` names the proxies whose `X-Forwarded-For` is believed. The header is read
//! from its end, the only part a trusted proxy wrote, up to the first address that is not a trusted proxy's. Every
//! address named is believed: a client whose own address is in the list chooses the one it is counted as, so the list
//! holds the proxies and never the clients; what any other client writes there itself never counts. An IPv6 client counts by its /64, the smallest block a site receives.
//!
//! At most `MAX_CLIENTS` clients are remembered per limit. One whose limit is whole again needs no memory; past the
//! bound, the half that used the least of its limit is forgotten.
use super::limits::Refusals;
use crate::auth::middleware::AuthUser;
use crate::engine::AddressRange;
use crate::i18n::tr;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DEFAULT_LOGIN_FAILURES: u32 = 10;
const DEFAULT_API_WRITES: u32 = 1200;
/// The routes that a guess goes through: a password, or a code of the provider, which costs a call to it.
const SIGN_IN: [&str; 2] = ["/auth/login", "/auth/finish"];
pub(super) const PROXIES_SETTING: &str = "TRUSTED_PROXIES";
const MINUTE: Duration = Duration::from_secs(60);
const MAX_CLIENTS: usize = 4096;

/// The address a connection comes from, put by `limits::serve` in the extensions of the requests to the management API.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Peer(pub(crate) IpAddr);

/// Who a call is counted for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Client {
    Address(IpAddr),
    User(String),
    /// A router served without `limits::serve`, as tests do: one client for all.
    Unknown,
}

impl std::fmt::Display for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Client::Address(address @ IpAddr::V6(_)) => write!(f, "{address}/64"),
            Client::Address(address) => write!(f, "{address}"),
            Client::User(name) => write!(f, "user {name}"),
            Client::Unknown => f.write_str("unknown"),
        }
    }
}

/// So many calls at once per client, given back evenly over a minute. For each client, one instant is kept: when its
/// limit will be whole again. A call pushes it back by one share of the minute, and is refused when that would put it
/// more than a minute away.
#[derive(Debug)]
pub(crate) struct Rate {
    per_minute: u32,
    share: Duration,
    max_clients: usize,
    whole_at: Mutex<HashMap<Client, Instant>>,
}

impl Rate {
    /// `None` for zero: no limit.
    pub(crate) fn per_minute(calls: u32) -> Option<Self> {
        Self::remembering(calls, MAX_CLIENTS)
    }

    pub(crate) fn remembering(calls: u32, max_clients: usize) -> Option<Self> {
        Some(Self {
            max_clients,
            per_minute: calls,
            share: MINUTE.checked_div(calls)?,
            whole_at: Mutex::default(),
        })
    }

    /// Takes one call of `client`, or says how long until it has one.
    pub(crate) fn take(&self, client: &Client, now: Instant) -> Result<(), Duration> {
        let mut clients = self.whole_at.lock().unwrap();
        let whole_at = clients.get(client).copied().unwrap_or(now).max(now) + self.share;
        let wait = whole_at.duration_since(now).saturating_sub(MINUTE);
        if !wait.is_zero() {
            return Err(wait);
        }
        if clients.len() >= self.max_clients && !clients.contains_key(client) {
            forget_the_least_limited(&mut clients, self.max_clients / 2, now);
        }
        clients.insert(client.clone(), whole_at);
        Ok(())
    }

    /// Gives back a call that turned out not to count.
    fn give_back(&self, client: &Client) {
        let mut clients = self.whole_at.lock().unwrap();
        if let Some(whole_at) = clients.get_mut(client)
            && let Some(earlier) = whole_at.checked_sub(self.share)
        {
            *whole_at = earlier;
        }
    }

    #[cfg(any(test, feature = "scale-probe"))]
    pub(crate) fn clients(&self) -> usize {
        self.whole_at.lock().unwrap().len()
    }
}

/// Keeps at most `kept` clients, half of those remembered, so that the cost of a pass over all of them is shared by as
/// many newcomers.
fn forget_the_least_limited(clients: &mut HashMap<Client, Instant>, kept: usize, now: Instant) {
    clients.retain(|_, whole_at| *whole_at > now);
    if clients.len() > kept {
        let mut instants: Vec<Instant> = clients.values().copied().collect();
        let (_, last_forgotten, _) = instants.select_nth_unstable(clients.len() - kept - 1);
        let last_forgotten = *last_forgotten;
        clients.retain(|_, whole_at| *whole_at > last_forgotten);
    }
}

/// The reverse proxies whose `X-Forwarded-For` is believed (`TRUSTED_PROXIES`); none by default.
#[derive(Debug, Default)]
struct TrustedProxies(Vec<AddressRange>);

impl TrustedProxies {
    /// Addresses and ranges separated by commas, blanks around them and empty ones ignored. A value that cannot be read
    /// stops the server: ignored, it would leave everyone behind the proxy sharing one limit, unseen.
    fn parse(value: &str) -> Result<Self, String> {
        value
            .split(',')
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(|text| {
                AddressRange::parse(text)
                    .map_err(|why| format!("{PROXIES_SETTING}: \"{text}\" {why}"))
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    fn holds(&self, address: IpAddr) -> bool {
        self.0.iter().any(|range| range.holds(address))
    }

    /// The address `peer` speaks for.
    fn client(&self, peer: IpAddr, headers: &HeaderMap) -> IpAddr {
        let mut client = peer.to_canonical();
        if !self.holds(client) {
            return client;
        }
        // Several headers of that name read as one list, in their order.
        let named = headers
            .get_all("x-forwarded-for")
            .iter()
            .rev()
            .flat_map(|value| value.as_bytes().rsplit(|byte| *byte == b','));
        for entry in named {
            // An entry that is no address leaves the call to the last proxy that wrote one.
            let Some(address) = forwarded_address(entry) else {
                break;
            };
            client = address;
            if !self.holds(client) {
                break;
            }
        }
        client
    }
}

/// An entry of `X-Forwarded-For`: an address, which some proxies write with the port of the connection.
fn forwarded_address(entry: &[u8]) -> Option<IpAddr> {
    let text = std::str::from_utf8(entry).ok()?.trim();
    let address = text
        .parse()
        .or_else(|_| text.parse().map(|socket: std::net::SocketAddr| socket.ip()))
        .or_else(|_| {
            text.trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<Ipv6Addr>()
                .map(IpAddr::V6)
        })
        .ok()?;
    Some(address.to_canonical())
}

/// What an address is counted as: itself in IPv4, its /64 in IPv6.
fn counted_as(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from_bits(v6.to_bits() >> 64 << 64)),
        v4 => v4,
    }
}

#[derive(Clone, Copy)]
enum Limit {
    FailedSignIns,
    Changes,
}

#[derive(Debug, Clone)]
pub(crate) struct RateLimits {
    login_failures: Option<Arc<Rate>>,
    writes: Option<Arc<Rate>>,
    proxies: Arc<TrustedProxies>,
    refused: Arc<Refused>,
}

/// The refusals of each limit, logged apart so that a flood of one does not hide the other.
#[derive(Debug, Default)]
struct Refused {
    sign_ins: Refusals,
    changes: Refusals,
}

impl Default for RateLimits {
    fn default() -> Self {
        Self::new(DEFAULT_LOGIN_FAILURES, DEFAULT_API_WRITES)
    }
}

impl RateLimits {
    /// Zero for no limit.
    pub(crate) fn new(login_failures: u32, writes: u32) -> Self {
        Self {
            login_failures: Rate::per_minute(login_failures).map(Arc::new),
            writes: Rate::per_minute(writes).map(Arc::new),
            proxies: Arc::default(),
            refused: Arc::default(),
        }
    }

    pub(crate) fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let limits = Self::new(
            crate::settings::number(&lookup, "LOGIN_FAILURES_PER_MINUTE", DEFAULT_LOGIN_FAILURES),
            crate::settings::number(&lookup, "API_WRITES_PER_MINUTE", DEFAULT_API_WRITES),
        );
        limits.with_proxies(&lookup(PROXIES_SETTING).unwrap_or_default())
    }

    pub(crate) fn with_proxies(mut self, trusted: &str) -> Result<Self, String> {
        self.proxies = Arc::new(TrustedProxies::parse(trusted)?);
        Ok(self)
    }

    pub(crate) fn describe(&self) -> String {
        let [(_, sign_ins), (_, changes)] = self.in_force();
        format!(
            "per client and minute: {sign_ins} failed sign-ins, {changes} API calls that change something"
        )
    }

    pub(super) fn in_force(&self) -> [(&'static str, String); 2] {
        let shown = |rate: &Option<Arc<Rate>>| match rate {
            Some(rate) => rate.per_minute.to_string(),
            None => "unlimited".into(),
        };
        [
            ("LOGIN_FAILURES_PER_MINUTE", shown(&self.login_failures)),
            ("API_WRITES_PER_MINUTE", shown(&self.writes)),
        ]
    }

    fn address(&self, req: &Request) -> Client {
        match req.extensions().get::<Peer>() {
            Some(Peer(peer)) => {
                Client::Address(counted_as(self.proxies.client(*peer, req.headers())))
            }
            None => Client::Unknown,
        }
    }

    /// Whether `client` is an address that seems to be a reverse proxy's, which nobody named.
    fn unnamed_proxy(&self, client: &Client, req: &Request) -> bool {
        matches!(client, Client::Address(_))
            && req.headers().contains_key("x-forwarded-for")
            && req
                .extensions()
                .get::<Peer>()
                .is_some_and(|Peer(peer)| !self.proxies.holds(peer.to_canonical()))
    }

    fn refuse(&self, limit: Limit, client: &Client, req: &Request, wait: Duration) -> Response {
        let (limit_name, refusals) = match limit {
            Limit::FailedSignIns => ("failed sign-ins", &self.refused.sign_ins),
            Limit::Changes => ("API calls that change something", &self.refused.changes),
        };
        if let Some(refused_so_far) = refusals.count_one() {
            tracing::warn!(
                limit = limit_name,
                client = %client,
                refused_so_far,
                "management API calls refused with 429: a client is at its limit"
            );
            if self.unnamed_proxy(client, req) {
                tracing::warn!(
                    "the refused call carries X-Forwarded-For from an address that {PROXIES_SETTING} does not hold: if \
                     it is a reverse proxy's, everyone behind it shares one limit"
                );
            }
        }
        let seconds = wait.as_millis().div_ceil(1000).max(1);
        let message = match limit {
            Limit::FailedSignIns => {
                tr("Too many failed sign-ins: try again in {0} s.", &[&seconds])
            }
            Limit::Changes => tr(
                "Too many changes in a short time: try again in {0} s.",
                &[&seconds],
            ),
        };
        let retry_after =
            HeaderValue::from_str(&seconds.to_string()).unwrap_or(HeaderValue::from_static("60"));
        (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_after)],
            axum::Json(serde_json::json!({
                "error": message
            })),
        )
            .into_response()
    }
}

/// The layer that counts changes, inside the authentication and outside the reading of the body: a refused call sends
/// nothing for nobody to read. Sign-ins are left to the other layer. The path is the one under `/api`.
pub(crate) async fn throttle_changes(
    State(limits): State<RateLimits>,
    req: Request,
    next: Next,
) -> Response {
    let reads = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if let Some(rate) = &limits.writes
        && !reads
        && !SIGN_IN.contains(&req.uri().path())
    {
        let client = match req.extensions().get::<AuthUser>() {
            Some(user) if user.signed_in() => Client::User(user.username.clone()),
            _ => limits.address(&req),
        };
        if let Err(wait) = rate.take(&client, Instant::now()) {
            return limits.refuse(Limit::Changes, &client, &req, wait);
        }
    }
    next.run(req).await
}

/// The layer that counts failed sign-ins, inside the reading of the body: a sign-in takes its place for the time of
/// the provider's answer only, so that bodies sent slowly hold no place of those who share the address.
pub(crate) async fn throttle_sign_ins(
    State(limits): State<RateLimits>,
    req: Request,
    next: Next,
) -> Response {
    let Some(rate) = limits
        .login_failures
        .as_ref()
        .filter(|_| *req.method() == Method::POST && SIGN_IN.contains(&req.uri().path()))
    else {
        return next.run(req).await;
    };
    let client = limits.address(&req);
    if let Err(wait) = rate.take(&client, Instant::now()) {
        return limits.refuse(Limit::FailedSignIns, &client, &req, wait);
    }
    let response = next.run(req).await;
    if response.status() != StatusCode::UNAUTHORIZED {
        rate.give_back(&client);
    }
    response
}

#[cfg(test)]
mod tests;
