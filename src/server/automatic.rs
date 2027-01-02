//! What automatic observation creates and saves (decision 4, second part of U39,
//! `decisions/0004-automatic-observation-rewrites-the-relayed-addresses.md`). The relay's rewriting is
//! `suggestion::links::relay`; this module adds the two steps a user took by hand in manual mode:
//!
//! - **Services** (`cover_response`): before the relay of a service observed in automatic mode rewrites a response, a
//!   proxy service is created in its group in front of each address of that response that no service reaches, through
//!   the checks of `POST /api/services` (validation, a free name, `PROXY_ALLOWED_TARGETS`, the caps), the rights of the
//!   user who turned automatic mode on read again in the configuration of that moment. The new service is observed in
//!   automatic mode in turn, as part of the same observation; the response is then rewritten with it, so that the
//!   application calls the next step through Mimicway in the same run. At most `MAX_SERVICES_PER_OBSERVATION`.
//! - **Rules** (`wake`, then `save_rules`): after each call an automatic observation keeps, the suggested rules of the
//!   service are saved, replacing those automatic mode wrote and nobody changed since, never a rule a user wrote or
//!   changed, and never a rule whose response writes an address that no service reaches. The personal values are replaced
//!   (`recording::suggested`). One computation at a time for
//!   the whole server, on an event (a call kept), never on a timer. At most `MAX_RULES_PER_SERVICE` per service.
//!
//! Everything written carries a mark (`AutomaticMark`) with the fingerprint of what was written: a service or a rule that
//! no longer matches its fingerprint was changed by a user, and automatic mode leaves it alone from then on.
use crate::engine::matcher::{PatternSegment, pattern_segments};
use crate::models::{
    AutomaticMark, Condition, ConditionGroup, ConditionSource, MockConfig, ObservationRef,
    Operator, ResponseEditorMode, Rule, RuleAction, Service, WsdlMode,
};
use crate::server::AppState;
use crate::server::observation::{ObservationMode, ServiceKey, Watch};
use crate::server::recording::personal::Seeds;
use crate::server::recording::suggested::{Cleaner, clean_all};
use crate::server::suggestion::links::{self, relay::OwnBase};
use crate::server::suggestion::{self, EndpointSuggestion, SuggestedRule, Suggestion};
use crate::store::audit::{self, Who};
use axum::http::{HeaderMap, StatusCode};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

/// Services one automatic observation may create, counting those created for the services it created in turn: every
/// service of the configuration whose mark names that observation, changed since or not.
pub const MAX_SERVICES_PER_OBSERVATION: usize = 30;
/// Rules automatic mode may have written in one service: every rule of the service that carries a mark, changed since
/// or not.
pub const MAX_RULES_PER_SERVICE: usize = 100;
/// Addresses for which no service could be created, remembered per observation so that each is tried once: a target
/// outside `PROXY_ALLOWED_TARGETS` costs a resolution of its name. Past them, nothing more is tried.
const MAX_REFUSED_TARGETS: usize = 100;
/// Characters of a route taken into the name of a rule automatic mode saves.
pub(crate) const MAX_ROUTE_IN_NAME: usize = 64;

/// The fingerprint of a value: SHA-256 of its JSON, keys sorted (`serde_json::Value` keeps objects in order of their
/// keys). The texts it covers come from a backend, possibly hostile: a digest it cannot collide with keeps a rule a user
/// changed from passing for one automatic mode wrote.
fn fingerprint(value: &impl Serialize) -> String {
    let json = serde_json::to_value(value)
        .map(|v| v.to_string())
        .unwrap_or_default();
    let digest = ring::digest::digest(&ring::digest::SHA256, json.as_bytes());
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The fingerprint of what automatic mode writes in a service: everything but its rules (each has its own mark), its
/// mock mode (switching the chain between mock and proxy is not a change of what was written) and the mark itself.
pub fn service_fingerprint(service: &Service) -> String {
    let mut written = service.clone();
    written.rules = Vec::new();
    written.is_mocked = false;
    written.automatic = None;
    fingerprint(&written)
}

/// The fingerprint of a rule automatic mode wrote: the whole rule, but its mark.
pub fn rule_fingerprint(rule: &Rule) -> String {
    let mut written = rule.clone();
    written.automatic = None;
    fingerprint(&written)
}

/// Whether a service is still as automatic mode wrote it (its rules aside).
pub fn intact_service(service: &Service) -> bool {
    service
        .automatic
        .as_ref()
        .is_some_and(|mark| mark.fingerprint == service_fingerprint(service))
}

/// Whether a rule is still as automatic mode wrote it.
pub fn intact_rule(rule: &Rule) -> bool {
    rule.automatic
        .as_ref()
        .is_some_and(|mark| mark.fingerprint == rule_fingerprint(rule))
}

/// What a service sent through the API may keep of the marks of automatic mode: those automatic mode already wrote in
/// it, its own and each of its rules', as `stored` holds them (`None` for a service being created). A mark is what lets
/// the undo of an observation delete a service or a rule, which only a super-admin may do otherwise: a client never
/// writes one, it only keeps one through an edit, so that the fingerprint tells the change. A super-admin replacing the
/// whole configuration (import, restore) writes what the file holds.
pub fn keep_written_marks(sent: &mut Service, stored: Option<&Service>) {
    sent.automatic = stored.and_then(|s| s.automatic.clone());
    let written: Vec<&AutomaticMark> = stored
        .map(|s| {
            s.rules
                .iter()
                .filter_map(|r| r.automatic.as_ref())
                .collect()
        })
        .unwrap_or_default();
    for rule in &mut sent.rules {
        if rule
            .automatic
            .as_ref()
            .is_some_and(|m| !written.contains(&m))
        {
            rule.automatic = None;
        }
    }
}

/// The services of `config` that the automatic observation of `root` created: those of its group whose mark names it.
/// Automatic mode creates in that group only; a mark in another group was written by someone else, through the API or
/// the configuration file, and neither counts against the observation nor is undone by it.
pub fn created_by<'a>(
    config: &'a MockConfig,
    root: &'a ObservationRef,
) -> impl Iterator<Item = &'a Service> + 'a {
    config.services.iter().filter(move |s| {
        s.group_name == root.group_name
            && s.automatic.as_ref().is_some_and(|m| &m.observation == root)
    })
}

/// Why no service was created in front of an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotCreated {
    /// Outside `PROXY_ALLOWED_TARGETS`.
    Target,
    /// A cap of the configuration (`MAX_SERVICES_PER_GROUP`, `MAX_CONFIG_BYTES`) or the configuration file could not be
    /// written.
    Configuration,
    /// The service form would refuse it (its name).
    Invalid,
    /// Mimicway itself, a link-local or unspecified address, or, while Mimicway listens beyond this machine, a loopback
    /// address (`local_target`).
    Local,
    /// A name Mimicway could not resolve within `LOOKUP_TIMEOUT`: it could not relay to it, and the application, which
    /// may resolve it on its own network, keeps calling it directly.
    Unresolved,
}

/// An address left without a service, with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Refused {
    pub target: String,
    pub reason: NotCreated,
}

/// What one automatic observation could not create.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ObservationReport {
    refused: Vec<Refused>,
    services_bound_reached: bool,
}

/// What the last save of rules of one service left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ServiceReport {
    rules_bound_reached: bool,
    /// Routes (`GET /lookup`) whose suggestion repeats any name inside an address no service reaches: the rules saved
    /// answer each value seen (decision 4, option b).
    per_value_routes: Vec<String>,
    /// Suggested rules not saved: their response writes an address no service reaches.
    unreached: usize,
    /// The save was refused by a cap of the configuration.
    refused: bool,
}

/// What automatic mode keeps beside the observation, in memory only: the services waiting for their rules to be saved,
/// and what each observation could not do. Forgotten with the observation (`ObservationState::stop`, `follow`).
#[derive(Clone, Default)]
pub struct AutomaticState {
    inner: Arc<Mutex<Inner>>,
    idle: Arc<tokio::sync::Notify>,
    /// Told each time a relay releases the targets it judged (`Claim`).
    released: Arc<tokio::sync::Notify>,
    /// Names looked up by `judge_target` (tests).
    #[cfg(test)]
    lookups: Arc<std::sync::atomic::AtomicUsize>,
}

#[derive(Default)]
struct Inner {
    pending: VecDeque<ServiceKey>,
    running: bool,
    /// The addresses each observation is judging right now (`claim`): a relay leaves them to the one judging them.
    judging: HashMap<ObservationRef, BTreeSet<String>>,
    observations: HashMap<ObservationRef, ObservationReport>,
    services: HashMap<ServiceKey, ServiceReport>,
}

impl AutomaticState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Forgets what is kept for the services `kept` does not name, and for the observations whose root it does not.
    pub fn retain(&self, kept: impl Fn(Option<&str>, &str) -> bool) {
        let mut inner = self.lock();
        inner.pending.retain(|(g, n)| kept(g.as_deref(), n));
        inner.services.retain(|(g, n), _| kept(g.as_deref(), n));
        inner
            .observations
            .retain(|root, _| kept(root.group_name.as_deref(), &root.name));
    }

    /// Forgets the report of one service and of the observation it is the root of.
    pub fn forget(&self, group: Option<&str>, name: &str) {
        self.retain(|g, n| !(g == group && n == name));
    }

    /// Names looked up so far (tests).
    #[cfg(test)]
    pub fn lookups(&self) -> usize {
        self.lookups.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Waits until no save of rules is running or waiting (tests).
    pub async fn settled(&self) {
        loop {
            let notified = self.idle.notified();
            {
                let inner = self.lock();
                if !inner.running && inner.pending.is_empty() {
                    return;
                }
            }
            notified.await;
        }
    }

    /// Claims, for the observation of `root`, the targets of `wanted` that no other relay is judging and none has refused,
    /// as long as the targets it judges stay within `room`; the claim ends when the returned guard is dropped.
    fn claim(&self, root: &ObservationRef, wanted: Vec<String>, room: usize) -> Claim {
        let mut inner = self.lock();
        // Read again here: a relay that ended since this one started may have refused some of them.
        let refused: BTreeSet<String> = inner
            .observations
            .get(root)
            .map(|r| r.refused.iter().map(|r| r.target.clone()).collect())
            .unwrap_or_default();
        let judging = inner.judging.entry(root.clone()).or_default();
        let mut claimed = Vec::new();
        for target in wanted {
            if judging.len() >= room {
                break;
            }
            if !refused.contains(&target) && judging.insert(target.clone()) {
                claimed.push(target);
            }
        }
        Claim {
            state: self.clone(),
            root: root.clone(),
            targets: claimed,
        }
    }

    /// Waits until no relay of the observation of `root` judges any of `targets` any more.
    async fn judged(&self, root: &ObservationRef, targets: &[String]) {
        loop {
            let released = self.released.notified();
            let busy = self
                .lock()
                .judging
                .get(root)
                .is_some_and(|judging| targets.iter().any(|t| judging.contains(t)));
            if !busy {
                return;
            }
            released.await;
        }
    }

    fn refused(&self, root: &ObservationRef) -> Vec<String> {
        self.lock()
            .observations
            .get(root)
            .map(|r| r.refused.iter().map(|r| r.target.clone()).collect())
            .unwrap_or_default()
    }

    fn refuse(&self, root: &ObservationRef, target: String, reason: NotCreated) {
        let mut inner = self.lock();
        let report = inner.observations.entry(root.clone()).or_default();
        if report.refused.len() < MAX_REFUSED_TARGETS
            && !report.refused.iter().any(|r| r.target == target)
        {
            report.refused.push(Refused { target, reason });
        }
    }

    fn bound_reached(&self, root: &ObservationRef) {
        self.lock()
            .observations
            .entry(root.clone())
            .or_default()
            .services_bound_reached = true;
    }

    fn report_rules(&self, key: ServiceKey, report: ServiceReport) {
        self.lock().services.insert(key, report);
    }

    /// What the status of one observed service says about automatic mode.
    pub fn status(
        &self,
        config: &MockConfig,
        group: Option<&str>,
        name: &str,
        watch: &Watch,
    ) -> Option<AutomaticStatus> {
        let root = watch.root.clone()?;
        let inner = self.lock();
        let observation = inner.observations.get(&root).cloned().unwrap_or_default();
        let service = inner
            .services
            .get(&(group.map(str::to_string), name.to_string()))
            .cloned()
            .unwrap_or_default();
        let rules_written = config
            .services
            .iter()
            .find(|s| s.group_name.as_deref() == group && s.name == name)
            .map_or(0, |s| {
                s.rules.iter().filter(|r| r.automatic.is_some()).count()
            });
        let mut services: Vec<String> = created_by(config, &root).map(|s| s.name.clone()).collect();
        services.sort();
        Some(AutomaticStatus {
            services_created: services.len(),
            services,
            max_services: MAX_SERVICES_PER_OBSERVATION,
            services_bound_reached: observation.services_bound_reached,
            not_created: observation.refused,
            rules_written,
            max_rules: MAX_RULES_PER_SERVICE,
            rules_bound_reached: service.rules_bound_reached,
            per_value_routes: service.per_value_routes,
            unreached_rules: service.unreached,
            rules_refused: service.refused,
            root,
        })
    }
}

/// Targets one relay judges for an observation, released when it is dropped, whatever ends the relay.
struct Claim {
    state: AutomaticState,
    root: ObservationRef,
    targets: Vec<String>,
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut inner = self.state.lock();
        if let Some(judging) = inner.judging.get_mut(&self.root) {
            for target in &self.targets {
                judging.remove(target);
            }
            if judging.is_empty() {
                inner.judging.remove(&self.root);
            }
        }
        drop(inner);
        self.state.released.notify_waiters();
    }
}

/// Automatic mode as `GET /api/observation/status` says it for one service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct AutomaticStatus {
    /// The service a user turned automatic mode on for, whose observation this one belongs to.
    pub root: ObservationRef,
    /// Services that observation created (their names, in order), and its bound.
    pub services: Vec<String>,
    pub services_created: usize,
    pub max_services: usize,
    /// An address was left without a service because the bound was reached.
    pub services_bound_reached: bool,
    /// Addresses left without a service for another reason.
    pub not_created: Vec<Refused>,
    /// Rules of this service written by automatic mode, changed since or not, and their bound.
    pub rules_written: usize,
    pub max_rules: usize,
    /// A suggested rule was left out because the bound was reached.
    pub rules_bound_reached: bool,
    /// Routes that answer any name, mocked for the names seen only.
    pub per_value_routes: Vec<String>,
    /// Suggested rules not saved: their response writes an address no service reaches.
    pub unreached_rules: usize,
    /// The last save was refused by a cap of the configuration.
    pub rules_refused: bool,
}

/// Whether `watch` is an automatic observation turned on with `generation`: what a relay that started then may still do.
fn automatic_since(watch: Option<&Watch>, generation: u64) -> Option<&Watch> {
    watch.filter(|w| {
        w.observed.mode == ObservationMode::Automatic && w.observed.generation == generation
    })
}

/// Creates a proxy service in front of each address of a response that no service reaches, before the relay of
/// `service`, observed in automatic mode since `generation`, rewrites it (module comment). `captured` is the body the
/// relay captured, read only when it may be rewritten; `own` Mimicway's address as the caller reached it, left out.
pub(crate) async fn cover_response(
    state: &AppState,
    service: &Service,
    generation: u64,
    status: StatusCode,
    headers: &HeaderMap,
    captured: Option<axum::body::Bytes>,
    own: Option<&OwnBase>,
) {
    let (group, name) = (service.group_name.clone(), service.name.clone());
    let Some(own) = own.cloned() else { return };
    let watch = state.observation.toggle.watch(group.as_deref(), &name);
    let Some(watch) = automatic_since(watch.as_ref(), generation).cloned() else {
        return;
    };
    let Some(root) = watch.root.clone() else {
        return;
    };
    let config = state.store.snapshot().await;
    let refused = state.observation.automatic.refused(&root);
    if refused.len() >= MAX_REFUSED_TARGETS {
        return;
    }
    // Counted before any lookup or lock: once the bound is reached, an address is neither judged against
    // `PROXY_ALLOWED_TARGETS` (a resolution of its name) nor tried under the store's lock.
    let mut created = created_by(&config, &root).count();
    let headers = headers.clone();
    let scanned = own.clone();
    let found = tokio::task::spawn_blocking(move || {
        let covers = links::Covers::from_config(&config);
        links::relay::uncovered_targets(
            status,
            &headers,
            captured.as_deref(),
            &covers,
            &scanned,
            MAX_SERVICES_PER_OBSERVATION + MAX_REFUSED_TARGETS,
        )
    })
    .await;
    let Ok(found) = found else { return };
    let (port, local_only) = (
        crate::settings::listen_port(),
        crate::settings::listens_on_this_machine_only(),
    );
    let mut candidates = Vec::new();
    for (target, segment) in found {
        if refused.contains(&target) {
            continue;
        }
        if local_target(&target, &own, port, local_only) {
            state
                .observation
                .automatic
                .refuse(&root, target, NotCreated::Local);
            continue;
        }
        candidates.push((draft(target, &group), segment));
    }
    if candidates.is_empty() {
        return;
    }
    if created >= MAX_SERVICES_PER_OBSERVATION {
        state.observation.automatic.bound_reached(&root);
        return;
    }
    // At most as many as the bound leaves room for, judged at once: a response waits for one lookup at most, not one
    // per address, and an address past the room is tried by a later response if one of these is refused. An address
    // another relay of the same observation is judging is left to it: relays at once look each name up once.
    let wanted = candidates.len();
    let claim = state.observation.automatic.claim(
        &root,
        candidates
            .iter()
            .map(|(d, _)| d.real_target_url.clone())
            .collect(),
        MAX_SERVICES_PER_OBSERVATION - created,
    );
    let left: Vec<String> = candidates
        .iter()
        .map(|(d, _)| d.real_target_url.clone())
        .filter(|t| !claim.targets.contains(t))
        .collect();
    candidates.retain(|(d, _)| claim.targets.contains(&d.real_target_url));
    let beyond = wanted > candidates.len();
    let verdicts = futures_util::future::join_all(
        candidates
            .iter()
            .map(|(draft, _)| judge_target(state, draft, &own, port, local_only)),
    )
    .await;
    for ((draft, segment), verdict) in candidates.into_iter().zip(verdicts) {
        if let Err(reason) = verdict {
            let target = draft.real_target_url;
            state.observation.automatic.refuse(&root, target, reason);
            continue;
        }
        match create_service(state, &group, &name, generation, &root, draft, segment).await {
            Ok(()) => created += 1,
            Err(Stop::Bound) => {
                state.observation.automatic.bound_reached(&root);
                return;
            }
            Err(Stop::Refused(target, reason)) => {
                state.observation.automatic.refuse(&root, target, reason);
            }
            Err(Stop::Covered) => {}
            Err(Stop::Ended) => return,
        }
    }
    drop(claim);
    if beyond && created >= MAX_SERVICES_PER_OBSERVATION {
        state.observation.automatic.bound_reached(&root);
    }
    // The targets left to another relay: once it is done, the service it created is there for this response's
    // rewriting too. Bounded by the time one judgement takes: a lookup, a second one for `PROXY_ALLOWED_TARGETS`, the
    // creation.
    let wait = state.observation.automatic.judged(&root, &left);
    let _ =
        tokio::time::timeout(2 * LOOKUP_TIMEOUT + std::time::Duration::from_secs(2), wait).await;
}

/// Whether automatic mode refuses a service in front of `target`, whatever `PROXY_ALLOWED_TARGETS` says (an address
/// written by a backend, possibly hostile):
/// - Mimicway itself on this machine: a loopback or unspecified host (`localhost`, `*.localhost`) on the port it listens
///   on (`port`) or on the port the caller reached it at (`own`); such a service would relay to itself, call after call;
/// - a link-local or unspecified address, or a cloud metadata endpoint (`targets::is_special`);
/// - while Mimicway listens beyond this machine (`local_only` false), any loopback address: the application that got it
///   runs elsewhere, and the address names its machine, not Mimicway's.
///
/// A name other than `localhost` is judged by its spelling only, never resolved here: `PROXY_ALLOWED_TARGETS` judges
/// what it resolves to.
fn local_target(target: &str, own: &OwnBase, port: u16, local_only: bool) -> bool {
    let Ok(url) = url::Url::parse(target) else {
        return true;
    };
    let to_mimicway = to_mimicway(&url, own, port);
    match url.host() {
        Some(url::Host::Ipv4(ip)) => local_address(ip.into(), to_mimicway, local_only),
        Some(url::Host::Ipv6(ip)) => local_address(ip.into(), to_mimicway, local_only),
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            (name == "localhost" || name.ends_with(".localhost")) && (to_mimicway || !local_only)
        }
        None => true,
    }
}

/// Whether `url` names the port Mimicway listens on (`port`) or the one the caller reached it at (`own`).
fn to_mimicway(url: &url::Url, own: &OwnBase, port: u16) -> bool {
    let own_port = url::Url::parse(own.as_str())
        .ok()
        .and_then(|u| u.port_or_known_default());
    url.port_or_known_default()
        .is_some_and(|p| p == port || Some(p) == own_port)
}

/// Whether an address, written or resolved, is one `local_target` refuses: link-local, unspecified or a metadata
/// endpoint always; a loopback address on Mimicway's port (`to_mimicway`), or on any port once Mimicway listens beyond
/// this machine (`local_only` false). An IPv4 address written as IPv6 is judged as itself.
fn local_address(ip: std::net::IpAddr, to_mimicway: bool, local_only: bool) -> bool {
    let ip = match ip {
        std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, std::net::IpAddr::V4),
        v4 => v4,
    };
    if crate::engine::is_special(ip) {
        return true;
    }
    (ip.is_loopback() || ip.is_unspecified()) && (to_mimicway || !local_only)
}

/// What the addresses a name resolved to (`found`, empty when it did not) say of a service in front of it: refused when
/// one is an address `local_address` refuses; refused when there is none, since Mimicway could not relay to it, unless
/// the relay goes through an HTTP proxy (`through_proxy`), which resolves names itself.
fn lookup_verdict(
    found: &[std::net::IpAddr],
    to_mimicway: bool,
    local_only: bool,
    through_proxy: bool,
) -> Result<(), NotCreated> {
    if found.is_empty() {
        return if through_proxy {
            Ok(())
        } else {
            Err(NotCreated::Unresolved)
        };
    }
    if found
        .iter()
        .any(|ip| local_address(*ip, to_mimicway, local_only))
    {
        return Err(NotCreated::Local);
    }
    Ok(())
}

/// How long a name a backend wrote is looked up before a service is created in front of it.
const LOOKUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// The judgement of a target before a service is created in front of it, once its spelling passed `local_target`: a
/// name is looked up, and refused when one of its addresses is one `local_address` refuses (a public name can resolve to
/// `127.0.0.1` or to a metadata endpoint), or when it gives no address within `LOOKUP_TIMEOUT`, since Mimicway could not
/// relay to it, unless the relay goes through an HTTP proxy (`lookup_verdict`); then `PROXY_ALLOWED_TARGETS` judges it, as for the service form. What a name resolves to later (a name
/// changed on purpose) is judged at each connection by `PROXY_ALLOWED_TARGETS` only, when it is set.
async fn judge_target(
    state: &AppState,
    draft: &Service,
    own: &OwnBase,
    port: u16,
    local_only: bool,
) -> Result<(), NotCreated> {
    let target = &draft.real_target_url;
    if let Ok(url) = url::Url::parse(target)
        && let Some(url::Host::Domain(name)) = url.host()
    {
        let to_mimicway = to_mimicway(&url, own, port);
        #[cfg(test)]
        state
            .observation
            .automatic
            .lookups
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let lookup = tokio::net::lookup_host((name, url.port_or_known_default().unwrap_or(80)));
        let found: Vec<std::net::IpAddr> = match tokio::time::timeout(LOOKUP_TIMEOUT, lookup).await
        {
            Ok(Ok(found)) => found.map(|a| a.ip()).collect(),
            _ => Vec::new(),
        };
        // Without `PROXY_ALLOWED_TARGETS`, the relay goes through the HTTP proxy the environment names, if one.
        let through_proxy = state.proxy.allowed_targets().is_none()
            && crate::settings::http_proxy_named(url.scheme());
        lookup_verdict(&found, to_mimicway, local_only, through_proxy)?;
    }
    crate::server::api::check_target(state, draft, None)
        .await
        .map_err(|_| NotCreated::Target)
}

/// Why `create_service` created nothing.
enum Stop {
    /// The observation ended, changed generation or mode, or its owner lost the right: nothing more is created.
    Ended,
    /// `MAX_SERVICES_PER_OBSERVATION` reached.
    Bound,
    /// A service reaches the address by now.
    Covered,
    Refused(String, NotCreated),
}

/// A proxy service of `group` in front of `target`, unnamed yet: what automatic mode creates.
fn draft(target: String, group: &Option<String>) -> Service {
    Service {
        tables: Default::default(),
        collections: Vec::new(),
        name: String::new(),
        listen_path: String::new(),
        real_target_url: target,
        is_mocked: false,
        rewrite_directory_urls: false,
        group_name: group.clone(),
        wsdl_mode: WsdlMode::Auto,
        fake_data_locale: None,
        clock: None,
        rules: Vec::new(),
        automatic: None,
    }
}

/// Runs a change that automatic observation makes, in the name of the owner that `sign` reads under the store's lock.
async fn for_owner<F: Future>(change: F) -> F::Output {
    audit::acting(Who::Server, "automatic observation".into(), change).await
}

fn sign(watch: &Watch) {
    let owner = watch.owner.as_ref();
    audit::signed_by(owner.map_or(Who::Anonymous, |owner| owner.who.clone()));
}

/// Creates the service `draft` (judged already, `judge_target`) for the automatic observation of `root`, through the
/// checks of `POST /api/services` under the store's lock, and observes it in automatic mode.
async fn create_service(
    state: &AppState,
    group: &Option<String>,
    name: &str,
    generation: u64,
    root: &ObservationRef,
    draft: Service,
    segment: String,
) -> Result<(), Stop> {
    let target = draft.real_target_url.clone();
    let toggle = state.observation.toggle.clone();
    let mut owner = None;
    let mut created = String::new();
    let change = state.store.try_update(|cfg| {
        // Read again under the write lock: the observation as the relay started it, the owner's right, the bound,
        // and whether a service reaches the address by now (another relay may have created one).
        let watch = toggle.watch(group.as_deref(), name);
        let watch = automatic_since(watch.as_ref(), generation).ok_or(Stop::Ended)?;
        sign(watch);
        if watch
            .owner
            .as_ref()
            .is_some_and(|o| !o.may_create_in(cfg, group.as_deref()))
        {
            return Err(Stop::Ended);
        }
        if created_by(cfg, root).count() >= MAX_SERVICES_PER_OBSERVATION {
            return Err(Stop::Bound);
        }
        if links::reaches(cfg, &target) {
            return Err(Stop::Covered);
        }
        let mut service = draft.clone();
        service.name = links::free_service_name(cfg, group.as_deref(), &segment);
        service.automatic = Some(AutomaticMark {
            observation: root.clone(),
            fingerprint: service_fingerprint(&service),
        });
        let invalid = || Stop::Refused(target.clone(), NotCreated::Invalid);
        crate::server::validation::validate_service(&service).map_err(|_| invalid())?;
        crate::server::api::check_service_slot(cfg, &service, None).map_err(|_| invalid())?;
        owner = watch.owner.clone();
        created = service.name.clone();
        cfg.services.push(service);
        Ok(())
    });
    let outcome = for_owner(change).await;
    match outcome {
        Ok(Ok(_)) => {}
        Ok(Err(stop)) => return Err(stop),
        Err(error) => {
            tracing::warn!(%error, target = %crate::server::redaction::redact_url_credentials(&target),
                "automatic observation could not create a service");
            return Err(Stop::Refused(target, NotCreated::Configuration));
        }
    }
    tracing::info!(service = %created, group = ?group,
        target = %crate::server::redaction::redact_url_credentials(&target),
        "automatic observation created a proxy service");
    state
        .observation
        .toggle
        .enable_created(group.as_deref(), &created, owner, root.clone());
    // A change that removed the service meanwhile went through `ObservationState::follow` before its observation was on.
    let config = state.store.snapshot().await;
    if !config
        .services
        .iter()
        .any(|s| s.group_name == *group && s.name == created)
    {
        state.observation.stop(group.as_deref(), &created);
    }
    Ok(())
}

/// Asks for the suggested rules of a service observed in automatic mode to be saved, after a call was kept: one save at
/// a time for the whole server, each service waiting once however many calls came meanwhile.
pub(crate) fn wake(state: &AppState, group: Option<&str>, name: &str) {
    let automatic = &state.observation.automatic;
    let start = {
        let mut inner = automatic.lock();
        let key = (group.map(str::to_string), name.to_string());
        if !inner.pending.contains(&key) {
            inner.pending.push_back(key);
        }
        !std::mem::replace(&mut inner.running, true)
    };
    if start {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                let next = {
                    let mut inner = state.observation.automatic.lock();
                    let next = inner.pending.pop_front();
                    if next.is_none() {
                        inner.running = false;
                    }
                    next
                };
                let Some((group, name)) = next else {
                    state.observation.automatic.idle.notify_waiters();
                    return;
                };
                save_rules(&state, group.as_deref(), &name).await;
            }
        });
    }
}

/// The route of a suggestion as the panel names it: `GET /lookup`, `POST / GetOrder`.
fn route_label(suggestion: &EndpointSuggestion) -> String {
    let path = &suggestion.sub_path;
    match &suggestion.operation {
        Some(operation) => format!("{} {path} {operation}", suggestion.method),
        None => format!("{} {path}", suggestion.method),
    }
}

/// Where a rule answers: its method, its sub-path, and the SOAP operation it names (an `Exists` condition on
/// `Envelope/Body/{operation}`, as the suggestions write it). Automatic mode writes no rule where a rule it did not
/// write, or one changed since, answers. A rule without a sub-path answers the root too, as suggestions wrote it once.
fn rule_place(rule: &Rule) -> (String, String, Option<String>) {
    let operation = rule
        .conditions
        .all_of
        .iter()
        .find_map(|c| match (&c.source, &c.operator) {
            (crate::models::ConditionSource::XPath(path), crate::models::Operator::Exists) => path
                .strip_prefix("Envelope/Body/")
                .filter(|op| !op.contains('/'))
                .map(str::to_string),
            _ => None,
        });
    (
        rule.method.trim().to_ascii_uppercase(),
        rule.sub_path
            .clone()
            .filter(|path| !path.is_empty())
            .unwrap_or_else(|| "/".into()),
        operation,
    )
}

/// The method and the segments of the path of a rule.
type Route = (String, Vec<PatternSegment>);

fn route_of(rule: &Rule) -> Route {
    let segments = pattern_segments(rule.sub_path.as_deref().unwrap_or_default());
    (rule.method.trim().to_ascii_uppercase(), segments)
}

/// Whether a route answers every path that another one does, as automatic mode writes them: literal segments and
/// parameters.
fn takes((method, own): &Route, (other_method, others): &Route) -> bool {
    method == other_method
        && own.len() == others.len()
        && own.iter().zip(others).all(|pair| match pair {
            (PatternSegment::Literal(own), PatternSegment::Literal(other)) => own == other,
            (own, _) => !matches!(own, PatternSegment::Literal(_)),
        })
}

/// Whether a rule answers every request of its route.
fn asks_for_no_more(rule: &Rule) -> bool {
    let ConditionGroup { all_of, any_of } = &rule.conditions;
    let is_there = |c: &Condition| {
        matches!(c.source, ConditionSource::PathParam(_)) && c.operator == Operator::Exists
    };
    any_of.is_empty() && all_of.iter().all(is_there)
}

/// What a rule says, its name and mark aside: two rules that say the same are the same rule for automatic mode.
fn rule_content(rule: &Rule) -> String {
    let mut content = rule.clone();
    content.name = String::new();
    content.automatic = None;
    fingerprint(&content)
}

/// A suggested rule as the rule form would save it (`toRuleDraft`, ObservationSuggestions.svelte).
pub(crate) fn to_rule(rule: &SuggestedRule) -> Rule {
    Rule {
        state: None,
        name: String::new(),
        method: rule.method.clone(),
        sub_path: Some(rule.sub_path.clone()),
        action: RuleAction::Mock,
        script: rule.script.clone(),
        response_mode: rule.script.as_ref().map(|_| ResponseEditorMode::Advanced),
        conditions: rule.conditions.clone(),
        response: rule.response.clone(),
        automatic: None,
        scenarios: Vec::new(),
    }
}

/// `text` cut to `max` characters.
pub(crate) fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// The rules automatic mode would save for a service, by suggestion, with what was left out: a rule whose response
/// writes an address that no service reaches is never saved; for an echo rule that does, the rules that answer each
/// value seen take its place (decision 4, option b).
struct Wanted {
    rules: Vec<WantedRule>,
    per_value_routes: Vec<String>,
    unreached: usize,
}

/// The rules automatic mode would save, without the personal values the traffic holds (`recording::suggested`, decision
/// 6): nobody reads them before.
fn wanted(
    endpoints: &[(
        crate::server::observation::ObservationKey,
        Vec<crate::server::observation::ObservedExchange>,
    )],
    config: &MockConfig,
    seeds: &Seeds,
) -> Wanted {
    let own = links::OwnAddress::latest(endpoints);
    let covers = links::Covers::from_config(config);
    let cleaner = Cleaner::new(endpoints, seeds);
    // Rewritten towards the services of `config`.
    let redirected = |mut suggestions: Vec<EndpointSuggestion>| {
        cleaner.drop_telling_scripts(&mut suggestions);
        links::redirect_suggestions(&mut suggestions, &covers, own.as_ref());
        suggestions
    };
    let mut without_echo: Option<Vec<EndpointSuggestion>> = None;
    let mut wanted = Wanted {
        rules: Vec::new(),
        per_value_routes: Vec::new(),
        unreached: 0,
    };
    let unreached = |rule: &SuggestedRule| links::writes_unreached_address(rule, own.as_ref());
    let mut kept = Vec::new();
    for mut suggestion in redirected(suggestion::suggest_to_clean(endpoints, &cleaner)) {
        if matches!(&suggestion.outcome, Suggestion::Echo { rule } if unreached(rule)) {
            let alternatives = without_echo.get_or_insert_with(|| {
                redirected(suggestion::suggest_without_echo(endpoints, &cleaner))
            });
            let same = alternatives.iter().find(|s| {
                s.method == suggestion.method
                    && s.sub_path == suggestion.sub_path
                    && s.operation == suggestion.operation
            });
            match same.filter(|s| !suggestion::rules_of(&s.outcome).is_empty()) {
                Some(same) => suggestion = same.clone(),
                None => {
                    wanted.unreached += 1;
                    continue;
                }
            }
            wanted.per_value_routes.push(route_label(&suggestion));
        }
        wanted.unreached +=
            suggestion::retain_rules(&mut suggestion.outcome, |rule| !unreached(rule));
        kept.push(suggestion);
    }
    clean_all(&cleaner, &mut kept, endpoints);
    for suggestion in &kept {
        let label = route_label(suggestion);
        for (i, rule) in suggestion::rules_of(&suggestion.outcome)
            .into_iter()
            .enumerate()
        {
            let rule = to_rule(rule);
            if !crate::server::validation::VALID_METHODS
                .contains(&rule.method.trim().to_ascii_uppercase().as_str())
            {
                continue;
            }
            let name = if i == 0 {
                cut(&label, MAX_ROUTE_IN_NAME)
            } else {
                format!("{} ({})", cut(&label, MAX_ROUTE_IN_NAME), i + 1)
            };
            wanted.rules.push((rule_place(&rule), name, rule));
        }
    }
    wanted
}

/// A rule name not yet in `taken` (compared without case, as validation does), added to it.
fn free_rule_name(base: &str, taken: &mut BTreeSet<String>) -> String {
    let mut name = base.to_string();
    let mut next = 2;
    while taken.contains(&name.to_lowercase()) {
        name = format!("{base} #{next}");
        next += 1;
    }
    taken.insert(name.to_lowercase());
    name
}

/// The place a wanted rule answers, its name and the rule.
pub(crate) type WantedRule = ((String, String, Option<String>), String, Rule);

/// The rules of `service` once the `wanted` rules are saved. Every rule automatic mode did not write, or that was changed
/// since, stays where it is, and so does every rule automatic mode wrote for the same place (method, sub-path, SOAP
/// operation, `rule_place`): a place where a user wrote or changed a rule is theirs, automatic mode adds nothing there
/// and removes nothing. Elsewhere, a rule automatic mode wrote and nobody changed stays if it is still wanted, and goes
/// otherwise; the wanted rules not there yet come last, but those that a rule kept would hide, just before it (the
/// `wanted` are in the order they answer), unless a rule of the user further down answers their requests, and no rule
/// before it takes them all: they stay that rule's. The rules that carry a mark number at most `MAX_RULES_PER_SERVICE`: returns whether that bound left a
/// wanted rule out.
pub(crate) fn merged(
    service: &Service,
    wanted: &[WantedRule],
    root: &ObservationRef,
) -> (Vec<Rule>, bool) {
    let users: BTreeSet<_> = service
        .rules
        .iter()
        .filter(|r| !intact_rule(r))
        .map(rule_place)
        .collect();
    let wanted: Vec<(&WantedRule, String)> = wanted
        .iter()
        .filter(|(place, _, _)| !users.contains(place))
        .map(|w| (w, rule_content(&w.2)))
        .collect();
    let mut kept_contents = BTreeSet::new();
    let mut rules: Vec<Rule> = Vec::with_capacity(service.rules.len() + wanted.len());
    // The place among the `wanted` of each rule of automatic mode, none for a rule of the user, and its route.
    let mut order: Vec<(Option<usize>, Route)> = Vec::with_capacity(rules.capacity());
    let numbers: HashMap<&str, usize> = wanted
        .iter()
        .enumerate()
        .rev()
        .map(|(number, (_, content))| (content.as_str(), number))
        .collect();
    for rule in &service.rules {
        let mut number = None;
        let keep = !intact_rule(rule) || users.contains(&rule_place(rule)) || {
            let content = rule_content(rule);
            number = numbers.get(content.as_str()).copied();
            number.is_some() && kept_contents.insert(content)
        };
        if keep {
            rules.push(rule.clone());
            order.push((number, route_of(rule)));
        }
    }
    let mut taken: BTreeSet<String> = rules.iter().map(|r| r.name.trim().to_lowercase()).collect();
    let mut marked = rules.iter().filter(|r| r.automatic.is_some()).count();
    let mut bound_reached = false;
    for (number, ((_, name, rule), content)) in wanted.iter().enumerate() {
        if kept_contents.contains(content) {
            continue;
        }
        if marked >= MAX_RULES_PER_SERVICE {
            bound_reached = true;
            break;
        }
        kept_contents.insert(content.clone());
        let mut rule = rule.clone();
        rule.name = free_rule_name(name, &mut taken);
        rule.automatic = Some(AutomaticMark {
            observation: root.clone(),
            fingerprint: rule_fingerprint(&rule),
        });
        let route = route_of(&rule);
        let hides = |(order, kept): &(Option<usize>, Route)| {
            order.is_some_and(|order| order > number) && takes(kept, &route)
        };
        let at = order.iter().position(hides);
        let at = at.filter(|at| {
            let mut after = order.iter().zip(&rules).skip(*at);
            // The first that answers them: a rule of automatic mode does so for them all when it asks for nothing more.
            let first = after.find(|((order, kept), rule)| {
                takes(kept, &route) && (order.is_none() || asks_for_no_more(rule))
            });
            first.is_none_or(|((order, _), _)| order.is_some())
        });
        let at = at.unwrap_or(rules.len());
        rules.insert(at, rule);
        order.insert(at, (Some(number), route));
        marked += 1;
    }
    (rules, bound_reached)
}

/// Why a save of rules wrote nothing.
enum NotSaved {
    /// The observation ended or changed, its owner lost the right, or the service is gone or mocked.
    Ended,
    /// The service form would refuse a rule it adds.
    Invalid,
}

/// Saves the suggested rules of one service observed in automatic mode (module comment).
async fn save_rules(state: &AppState, group: Option<&str>, name: &str) {
    let Some(watch) = state.observation.toggle.watch(group, name) else {
        return;
    };
    if watch.observed.mode != ObservationMode::Automatic {
        return;
    }
    let Some(root) = watch.root.clone() else {
        return;
    };
    let generation = watch.observed.generation;
    let config = state.store.snapshot().await;
    if !config
        .services
        .iter()
        .any(|s| s.group_name.as_deref() == group && s.name == name && !s.is_mocked)
    {
        return;
    }
    let endpoints = state.observation.endpoints(group, name);
    let seeds = state.observation.seeds.clone();
    let computed = tokio::task::spawn_blocking(move || wanted(&endpoints, &config, &seeds)).await;
    let Ok(wanted) = computed else {
        tracing::error!("computing the rules of automatic observation failed");
        return;
    };
    let toggle = state.observation.toggle.clone();
    let mut bound_reached = false;
    let change = state.store.try_update(|cfg| {
        // Read again under the write lock, as for a creation: the observation as it was, and its owner's right.
        let watch = toggle.watch(group, name);
        let watch = automatic_since(watch.as_ref(), generation).ok_or(NotSaved::Ended)?;
        sign(watch);
        if watch
            .owner
            .as_ref()
            .is_some_and(|o| !o.may_create_in(cfg, group))
        {
            return Err(NotSaved::Ended);
        }
        let Some(service) = cfg
            .services
            .iter_mut()
            .find(|s| s.group_name.as_deref() == group && s.name == name && !s.is_mocked)
        else {
            return Err(NotSaved::Ended);
        };
        let (rules, reached) = merged(service, &wanted.rules, &root);
        bound_reached = reached;
        // The rules it adds are validated as the service form would; a rule of the user's that today's validation
        // refuses (a file written by hand) is theirs to fix, and stops nothing.
        let mut added = service.clone();
        added.rules = rules
            .iter()
            .filter(|r| !service.rules.contains(r))
            .cloned()
            .collect();
        crate::server::validation::validate_service(&added).map_err(|_| NotSaved::Invalid)?;
        service.rules = rules;
        Ok(())
    });
    let outcome = for_owner(change).await;
    let refused = match outcome {
        Ok(Ok(_)) | Ok(Err(NotSaved::Ended)) => false,
        Ok(Err(NotSaved::Invalid)) => {
            tracing::warn!(service = %name, "automatic observation wrote rules the service form refuses; none saved");
            true
        }
        Err(error) => {
            tracing::warn!(%error, service = %name, "automatic observation could not save its rules");
            true
        }
    };
    state.observation.automatic.report_rules(
        (group.map(str::to_string), name.to_string()),
        ServiceReport {
            rules_bound_reached: bound_reached,
            per_value_routes: wanted.per_value_routes,
            unreached: wanted.unreached,
            refused,
        },
    );
}

/// What undoing an automatic observation removed, and what it kept because a user changed it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Undone {
    /// Services the observation created, removed: still as written, holding no rule but rules it wrote, unchanged.
    pub services_removed: Vec<String>,
    /// Rules the observation wrote and nobody changed, removed from the services that stay.
    pub rules_removed: usize,
    /// Services the observation created that stay: a user changed them, or wrote or changed one of their rules.
    pub services_kept: Vec<String>,
    /// Rules the observation wrote that a user changed since: kept.
    pub rules_kept: usize,
}

/// Removes from `config` what the automatic observation of `root` wrote and nobody changed since (decision 4, "Undoing
/// it"): each service it created, when it is still as written and holds no rule but rules it wrote, unchanged; from
/// every other service of its group, the rules it wrote, unchanged. Whatever a user changed stays, mark and all, and so
/// does everything outside the observation's group (`created_by`).
pub fn undo(config: &mut MockConfig, root: &ObservationRef) -> Undone {
    let mut undone = Undone::default();
    let ours = |rule: &Rule| {
        rule.automatic
            .as_ref()
            .is_some_and(|m| &m.observation == root)
    };
    let created = |service: &Service| {
        service
            .automatic
            .as_ref()
            .is_some_and(|m| &m.observation == root)
    };
    config.services.retain_mut(|service| {
        if service.group_name != root.group_name {
            return true;
        }
        if created(service)
            && intact_service(service)
            && service.rules.iter().all(|r| ours(r) && intact_rule(r))
        {
            undone.rules_removed += service.rules.len();
            undone.services_removed.push(service.name.clone());
            return false;
        }
        if created(service) {
            undone.services_kept.push(service.name.clone());
        }
        let before = service.rules.len();
        service.rules.retain(|r| !(ours(r) && intact_rule(r)));
        undone.rules_removed += before - service.rules.len();
        undone.rules_kept += service.rules.iter().filter(|r| ours(r)).count();
        true
    });
    undone
}

#[cfg(test)]
mod tests;
