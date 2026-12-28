// Mock rules suggested from the exchanges `server::observation` captured while a user observed a service. Always
// computed from `ObservationStore` when asked: the input is already bounded, so recomputing costs less than a cache
// to invalidate, and suggestions can never lag behind what was observed.
//
// First the literal paths of each method are grouped into route patterns (`routes`): `/orders/1` and `/orders/2`
// pool their samples under `/orders/{id}`, whose parameter becomes a condition source like any request field. A route
// whose calls all name one SOAP operation each (`body_fields`) is split further, one suggestion per operation, each of
// its rules carrying the condition `Envelope/Body/<operation>` exists.
//
// Then, per route (or operation), the trap: two calls to the same route can legitimately get different answers, and a
// rule built from the first answer seen would silently break the others. Hence three steps: (1) group the observations
// by equivalent response; (2) one group gives an unconditional rule; (3) several groups need a request field whose
// every value leads to one group (`find_discriminator`, and the table above it of what is chosen and refused) before
// anything is suggested: one rule per group, accepting the values that lead to it. Before that, when the responses
// differ only where they repeat values of their own request (`repeat`: fields, and a list one block per item), one rule
// that reads them from each request (`{{xpath.Envelope/Body/GetStatus/ref}}`, a script for a list) replaces one rule
// per value, provided the engine renders it back into every observed response. When no field tells the groups apart,
// the calls answered with a server error are set aside and the others tried alone; failing that, nothing is suggested:
// no rule beats a fragile one.
use crate::models::{
    BodyFragment, Condition, ConditionGroup, ConditionSource, HeaderEntry, MockResponse, Operator,
};
use crate::server::observation::{ObservationKey, ObservedExchange};
use crate::server::recording::personal::names_nobody;
use crate::server::recording::suggested::Cleaner;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};

mod body_fields;
pub mod links;
mod repeat;
mod routes;

pub use repeat::RepeatedList;

const DEFAULT_MIN_SAMPLES: usize = 3;
/// Literal paths listed with a suggestion, as examples of what its pattern covers.
pub(crate) const MAX_LISTED_PATHS: usize = 10;

/// Observations needed for one route (service, method, route pattern) before anything is suggested: one response, or
/// two identical ones, prove nothing about how stable the route is.
pub fn min_samples() -> usize {
    std::env::var("TRAFFIC_OBSERVATION_MIN_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_MIN_SAMPLES)
}

/// Request headers never used to tell responses apart: they change from call to call by nature (timestamps,
/// correlation and tracing ids, credentials, the length of the body, the hop marks of Mimicway's relays), not because of a decision of the backend. A
/// condition on them could fit the sample perfectly and still be useless or harmful (a rule conditioned on a token
/// never matches again, one on a length breaks as soon as a value in the body changes).
const NOISY_HEADERS: &[&str] = &[
    "content-length",
    "date",
    "x-request-id",
    "x-correlation-id",
    "traceparent",
    "tracestate",
    "authorization",
    "cookie",
    "set-cookie",
    "user-agent",
    crate::engine::HOP_HEADER,
];

/// A suggested rule: the unconditional one (no variance observed, or a response that repeats a request value), or one
/// of the conditional rules covering each distinct response.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SuggestedRule {
    pub method: String,
    pub sub_path: String,
    /// Every condition of the rule: the SOAP operation (`all_of`), the value that leads to its response (`all_of`), or
    /// the values (`any_of`, one `Eq` each) when several lead to it.
    pub conditions: ConditionGroup,
    /// The one condition of the rule when it has exactly one, in `all_of`; `None` otherwise, `conditions` then says
    /// everything.
    pub condition: Option<Condition>,
    /// The request field whose value the response repeats, through a template fragment of `response.body`, when it
    /// repeats exactly one; `None` otherwise, `repeats` then says everything.
    pub echo: Option<ConditionSource>,
    /// Every request field whose value the response repeats, in the order of their first appearance in the body.
    pub repeats: Vec<ConditionSource>,
    /// The list of the request the response repeats, one block per item, written by `script`.
    pub list: Option<RepeatedList>,
    /// The script of the rule: for a list, it writes the blocks that the body reads with `{{script.items}}`.
    pub script: Option<String>,
    /// The texts observed that the script writes as they are (around and between the blocks of a list): what
    /// `links::redirect_suggestions` reads for the addresses of a backend, which a script cannot send elsewhere.
    #[serde(skip)]
    pub script_texts: Vec<String>,
    pub sample_count: usize,
    pub response: MockResponse,
    /// The services of Mimicway this rule's response now sends the application to, instead of the backends they stand
    /// in front of (`links::redirect_suggestions`).
    pub redirected_to: Vec<links::ServiceRef>,
}

/// The outcome of a suggestion. `Unconditional`, `Echo` and `Conditional` keep the meaning and the form they had in
/// 0.5.0, where a rule said everything with `condition` and `echo`: a client written then reads them right. Anything
/// else is `Rules` (`in_form_of_0_5_0`), which such a client does not know and so ignores, rather than create rules
/// that miss a condition or a script.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "outcome")]
pub enum Suggestion {
    /// No variance in the sample: one rule, without condition.
    Unconditional { rule: Box<SuggestedRule> },
    /// Responses that differ only by the one request value they repeat: one rule, without condition, whose response
    /// repeats that value (`echo`).
    Echo { rule: Box<SuggestedRule> },
    /// Variance explained by a request field: one rule per distinct response, each with one `Eq` condition.
    Conditional { rules: Vec<SuggestedRule> },
    /// What 0.5.0 could not say: a SOAP operation, calls set aside, a rule of several conditions or of `any_of`, a
    /// response that repeats several fields or a list (with its script). Each rule says everything by `conditions`,
    /// `response` and `script`.
    Rules { rules: Vec<SuggestedRule> },
    /// Variance that no field explains reliably in the sample: nothing to suggest, only a diagnosis.
    VarianceUnexplained { response_class_count: usize },
}

/// The suggestion for one route of a service.
#[derive(Debug, Clone, serde::Serialize)]
pub struct EndpointSuggestion {
    pub method: String,
    /// The route pattern, in the syntax of a rule's sub-path (`/orders/{id}`).
    pub sub_path: String,
    /// Literal paths observed under the pattern, sorted, at most `MAX_LISTED_PATHS` of them.
    pub paths: Vec<String>,
    pub path_count: usize,
    /// All of them: which route a call belongs to (`recording::suggested`).
    #[serde(skip)]
    pub every_path: Vec<String>,
    pub sample_count: usize,
    /// The SOAP operation the suggestion stands for, when the route's calls name one each (`body_fields`).
    pub operation: Option<String>,
    /// Calls answered with a server error that no field explains, left out of the suggestion, by status.
    pub left_out: Vec<LeftOut>,
    /// Calls whose request body was cut at `observation::max_body_size()`: no field of their body was read.
    pub truncated_request_bodies: usize,
    /// Calls whose request body was not UTF-8 text (another encoding): no field of their body was read.
    pub non_utf8_request_bodies: usize,
    /// What is suggested instead of a rule with a list, when its script would write the address of a backend that a
    /// service of Mimicway stands in front of (`links::redirect_suggestions`): the outcome without lists, and its calls
    /// set aside.
    #[serde(skip)]
    pub without_lists: Option<Box<(Suggestion, Vec<LeftOut>)>>,
    /// The fields whose values are not in the rules, replaced by fake data or by the condition on their shape
    /// (`recording::suggested`): their names, `""` for a text without one and `"/"` for the path. Never a value.
    pub replaced: Vec<String>,
    /// Answers that only a personal value told from another one: no rule gives them.
    pub merged: usize,
    #[serde(flatten)]
    pub outcome: Suggestion,
}

impl EndpointSuggestion {
    /// Takes the calls and the rules of another suggestion of the same route.
    pub(crate) fn join(&mut self, other: Self) {
        let nothing = Suggestion::Rules { rules: Vec::new() };
        let mut rules = rules_in(std::mem::replace(&mut self.outcome, nothing));
        let unexplained = |classes| Suggestion::VarianceUnexplained {
            response_class_count: classes,
        };
        let classes = match (&self.outcome, &other.outcome) {
            (
                _,
                Suggestion::VarianceUnexplained {
                    response_class_count,
                },
            ) => *response_class_count,
            _ => 0,
        };
        rules.extend(rules_in(other.outcome));
        self.outcome = match rules.is_empty() {
            true => unexplained(classes),
            false => Suggestion::Rules { rules },
        };
        self.paths.extend(other.paths);
        self.path_count += other.path_count;
        self.every_path.extend(other.every_path);
        self.sample_count += other.sample_count;
        self.left_out.extend(other.left_out);
        self.truncated_request_bodies += other.truncated_request_bodies;
        self.non_utf8_request_bodies += other.non_utf8_request_bodies;
        self.merged += other.merged;
        for field in other.replaced {
            if !self.replaced.contains(&field) {
                self.replaced.push(field);
            }
        }
    }

    /// The suggestion without lists in place of this one, whose script would write what it may not.
    pub(crate) fn give_up_lists(&mut self) {
        match self.without_lists.take() {
            Some(without) => (self.outcome, self.left_out) = *without,
            None => {
                self.outcome = Suggestion::VarianceUnexplained {
                    response_class_count: 0,
                }
            }
        }
    }
}

/// How many calls answered with `status` were set aside.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LeftOut {
    pub status: u16,
    pub count: usize,
}

/// One observed exchange of a route, with the path parameters it carries: those the route's pattern takes from its
/// literal path, and those the service's listen path captured.
struct Sample<'a> {
    exchange: &'a ObservedExchange,
    path_params: BTreeMap<String, String>,
}

/// One route of a service as observed: its method, its pattern, the literal paths it groups and their samples, oldest
/// first, so that the last sample of a group is the latest response seen.
pub(super) struct ObservedRoute<'a> {
    pub method: &'a str,
    pub pattern: String,
    pub literal_paths: Vec<&'a str>,
    samples: Vec<Sample<'a>>,
}

impl<'a> ObservedRoute<'a> {
    pub fn exchanges(&self) -> impl Iterator<Item = &'a ObservedExchange> + '_ {
        self.samples.iter().map(|s| s.exchange)
    }
}

/// The routes of a service, from the exchanges observed on each of its endpoints (method, literal path): grouped by
/// method and route pattern, most specific pattern first.
pub(super) fn observed_routes(
    endpoints: &[(ObservationKey, Vec<ObservedExchange>)],
) -> Vec<ObservedRoute<'_>> {
    // The operations of one path are endpoints of their own (`ObservationKey::operation`): their exchanges are pooled
    // again here, routes are inferred from paths. Paths keep the order of their first endpoint.
    let mut by_method: BTreeMap<&str, (Vec<routes::ObservedPath>, HashMap<&str, usize>)> =
        BTreeMap::new();
    for (key, exchanges) in endpoints {
        let (paths, index) = by_method.entry(key.method.as_str()).or_default();
        let at = *index.entry(key.sub_path.as_str()).or_insert_with(|| {
            paths.push(routes::ObservedPath {
                path: &key.sub_path,
                exchanges: Vec::new(),
            });
            paths.len() - 1
        });
        paths[at].exchanges.extend(exchanges);
    }
    let by_method = by_method
        .into_iter()
        .map(|(method, (paths, _))| (method, paths));

    let mut observed = Vec::new();
    for (method, paths) in by_method {
        let reserved: BTreeSet<String> = paths
            .iter()
            .flat_map(|p| p.exchanges.iter())
            .flat_map(|e| e.request_path_params.keys().cloned())
            .collect();
        for route in routes::infer(&paths, &reserved) {
            let mut samples = Vec::new();
            let mut literal_paths = Vec::new();
            for &member in &route.members {
                let path = &paths[member];
                literal_paths.push(path.path);
                let params = route.params_of(path.path);
                for &exchange in &path.exchanges {
                    let mut path_params: BTreeMap<String, String> = exchange
                        .request_path_params
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    path_params.extend(params.iter().cloned());
                    samples.push(Sample {
                        exchange,
                        path_params,
                    });
                }
            }
            samples.sort_by_key(|s| s.exchange.timestamp);
            literal_paths.sort_unstable();
            observed.push(ObservedRoute {
                method,
                pattern: route.pattern(),
                literal_paths,
                samples,
            });
        }
    }
    observed
}

/// The SOAP operation an observed request names, as suggestions read it (`body_fields`): what splits the observation of
/// one address into one endpoint per operation (`ObservationKey::operation`).
pub fn request_operation(exchange: &ObservedExchange) -> Option<String> {
    body_fields::operation(&exchange.request_body, unread(exchange))
}

/// The fields of a request body and their values, and the SOAP operation it names.
pub(crate) type RequestFields = (Vec<(ConditionSource, String)>, Option<String>);

pub(crate) use body_fields::MAX_FIELD_VALUE;

/// The first fields of a whole request body that a condition reads back (`body_fields`), and the SOAP operation it names.
pub(crate) fn request_fields(body: &str) -> RequestFields {
    let read = body_fields::read(body, false);
    (read.fields, read.operation)
}

/// Whether the request body of an exchange is left unread by suggestions: cut at the size limit of observation (its
/// end was never seen), or not UTF-8 text (the rules read its bytes, which are not the text kept).
fn unread(exchange: &ObservedExchange) -> bool {
    exchange.request_body_truncated || !exchange.request_body_utf8
}

/// The suggestions for one service, one per route (`observed_routes`), or one per operation of a route whose calls
/// all name one SOAP operation; a route or an operation observed fewer than `min_samples()` times is left out.
pub fn suggest_for_service(
    endpoints: &[(ObservationKey, Vec<ObservedExchange>)],
) -> Vec<EndpointSuggestion> {
    suggest_within(endpoints, &Renders::new(MAX_RENDERS))
}

/// `suggest_for_service` without the rules that repeat a value of the request (`Suggestion::Echo`): where the
/// responses repeat one, the rules that answer each value seen. Automatic mode saves them in place of an echo rule whose
/// response writes an address no service reaches (`server::automatic`, decision 4).
pub(crate) fn suggest_without_echo(
    endpoints: &[(ObservationKey, Vec<ObservedExchange>)],
    cleaner: &Cleaner,
) -> Vec<EndpointSuggestion> {
    let asked = Asked {
        renders: &Renders::new(MAX_RENDERS),
        echo: false,
        cleaner: Some(cleaner),
    };
    suggest_with(endpoints, &asked)
}

/// `suggest_for_service`, a field that holds nothing personal preferred to one that does: what is suggested is then
/// cleaned (`recording::suggested`).
pub(crate) fn suggest_to_clean(
    endpoints: &[(ObservationKey, Vec<ObservedExchange>)],
    cleaner: &Cleaner,
) -> Vec<EndpointSuggestion> {
    let asked = Asked {
        renders: &Renders::new(MAX_RENDERS),
        echo: true,
        cleaner: Some(cleaner),
    };
    suggest_with(endpoints, &asked)
}

/// Rules rendered and scripts run to check the suggestions of one service (`repeat::renders_back`, one per observed
/// call checked): the checks that make a rule repeat its request cost a rendering of every call, for each shape tried.
/// Past them, no further rule is generalized; the suggestions of before stay.
pub const MAX_RENDERS: usize = 10_000;

/// The renderings left to a computation of suggestions.
pub(super) struct Renders(std::cell::Cell<usize>);

impl Renders {
    pub(super) fn new(count: usize) -> Self {
        Self(std::cell::Cell::new(count))
    }

    /// Takes `count` renderings; `false`, taking none, when fewer are left.
    pub(super) fn take(&self, count: usize) -> bool {
        let left = self.0.get();
        if count > left {
            return false;
        }
        self.0.set(left - count);
        true
    }
}

/// How suggestions are computed.
struct Asked<'a> {
    renders: &'a Renders,
    /// With the rules that repeat a value of the request.
    echo: bool,
    /// What tells the personal values, when they are not to be written.
    cleaner: Option<&'a Cleaner<'a>>,
}

/// `suggest_for_service` within `renders`.
pub(super) fn suggest_within(
    endpoints: &[(ObservationKey, Vec<ObservedExchange>)],
    renders: &Renders,
) -> Vec<EndpointSuggestion> {
    let asked = Asked {
        renders,
        echo: true,
        cleaner: None,
    };
    suggest_with(endpoints, &asked)
}

fn suggest_with(
    endpoints: &[(ObservationKey, Vec<ObservedExchange>)],
    asked: &Asked,
) -> Vec<EndpointSuggestion> {
    let mut suggestions = Vec::new();
    for route in observed_routes(endpoints) {
        let calls: Vec<Call> = route
            .samples
            .iter()
            .map(|sample| Call {
                sample,
                body: body_fields::read(&sample.exchange.request_body, unread(sample.exchange)),
            })
            .collect();
        let mut by_operation: BTreeMap<Option<&str>, Vec<&Call>> = BTreeMap::new();
        let split = calls.iter().all(|c| c.body.operation.is_some());
        for call in &calls {
            let operation = split.then_some(call.body.operation.as_deref()).flatten();
            by_operation.entry(operation).or_default().push(call);
        }
        for (operation, group) in by_operation {
            let base: Vec<Condition> = operation
                .map(|name| Condition {
                    source: ConditionSource::XPath(format!("Envelope/Body/{name}")),
                    operator: Operator::Exists,
                })
                .into_iter()
                .collect();
            let Some((outcome, left_out)) =
                suggest_calls(route.method, &route.pattern, &group, &base, asked, true)
            else {
                continue;
            };
            let outcome = in_form_of_0_5_0(outcome, operation.is_some() || !left_out.is_empty());
            let with_list = rules_of(&outcome).iter().any(|r| r.list.is_some());
            let without_lists = with_list
                .then(|| suggest_calls(route.method, &route.pattern, &group, &base, asked, false))
                .flatten()
                .map(|(outcome, left_out)| {
                    let beyond = operation.is_some() || !left_out.is_empty();
                    Box::new((in_form_of_0_5_0(outcome, beyond), left_out))
                });
            suggestions.push(EndpointSuggestion {
                method: route.method.to_string(),
                path_count: route.literal_paths.len(),
                paths: route
                    .literal_paths
                    .iter()
                    .take(MAX_LISTED_PATHS)
                    .map(|p| p.to_string())
                    .collect(),
                every_path: route.literal_paths.iter().map(|p| p.to_string()).collect(),
                sub_path: route.pattern.clone(),
                sample_count: group.len(),
                operation: operation.map(str::to_string),
                left_out,
                truncated_request_bodies: group
                    .iter()
                    .filter(|c| c.sample.exchange.request_body_truncated)
                    .count(),
                non_utf8_request_bodies: group
                    .iter()
                    .filter(|c| !c.sample.exchange.request_body_utf8)
                    .count(),
                without_lists,
                replaced: Vec::new(),
                merged: 0,
                outcome,
            });
        }
    }
    suggestions
}

/// The rules of a suggestion, whatever its outcome.
pub(crate) fn rules_of(suggestion: &Suggestion) -> Vec<&SuggestedRule> {
    match suggestion {
        Suggestion::Unconditional { rule } | Suggestion::Echo { rule } => vec![rule.as_ref()],
        Suggestion::Conditional { rules } | Suggestion::Rules { rules } => rules.iter().collect(),
        Suggestion::VarianceUnexplained { .. } => vec![],
    }
}

fn rules_in(suggestion: Suggestion) -> Vec<SuggestedRule> {
    match suggestion {
        Suggestion::Unconditional { rule } | Suggestion::Echo { rule } => vec![*rule],
        Suggestion::Conditional { rules } | Suggestion::Rules { rules } => rules,
        Suggestion::VarianceUnexplained { .. } => Vec::new(),
    }
}

/// Keeps the rules of a suggestion that `kept` takes, and returns how many are left out.
pub(crate) fn retain_rules(
    suggestion: &mut Suggestion,
    kept: impl Fn(&SuggestedRule) -> bool,
) -> usize {
    let count = rules_of(suggestion).len();
    match suggestion {
        Suggestion::Unconditional { rule } | Suggestion::Echo { rule } => {
            if !kept(rule) {
                *suggestion = Suggestion::Rules { rules: Vec::new() };
            }
        }
        Suggestion::Conditional { rules } | Suggestion::Rules { rules } => {
            rules.retain(|rule| kept(rule));
        }
        Suggestion::VarianceUnexplained { .. } => {}
    }
    count - rules_of(suggestion).len()
}

/// `outcome` as `Rules` when a client written for 0.5.0 would read it wrong (`Suggestion`): it stands for an operation
/// or set calls aside (`beyond`), or one of its rules has more than one condition, `any_of`, a script, or repeats other
/// than exactly one field.
pub(crate) fn in_form_of_0_5_0(outcome: Suggestion, beyond: bool) -> Suggestion {
    let said_by_0_5_0 = |rule: &SuggestedRule| {
        rule.conditions.any_of.is_empty()
            && rule.conditions.all_of.len() <= 1
            && rule.script.is_none()
            && rule.list.is_none()
            && rule.repeats.len() <= 1
    };
    match outcome {
        Suggestion::Unconditional { rule } | Suggestion::Echo { rule }
            if beyond || !said_by_0_5_0(&rule) =>
        {
            Suggestion::Rules { rules: vec![*rule] }
        }
        Suggestion::Conditional { rules } if beyond || !rules.iter().all(said_by_0_5_0) => {
            Suggestion::Rules { rules }
        }
        other => other,
    }
}

/// One observed call of a route, with what its request body offers.
struct Call<'a> {
    sample: &'a Sample<'a>,
    body: body_fields::BodyReading,
}

impl Call<'_> {
    fn exchange(&self) -> &ObservedExchange {
        self.sample.exchange
    }

    /// Every field of the call a condition may read, with its value: path parameters, query parameters, body fields
    /// and headers, noisy headers left out.
    fn fields(&self) -> impl Iterator<Item = (Candidate<'_>, &str)> {
        let exchange = self.exchange();
        let path = self
            .sample
            .path_params
            .iter()
            .map(|(k, v)| (Candidate::PathParam(k), v.as_str()));
        let query = exchange
            .request_query_params
            .iter()
            .map(|(k, v)| (Candidate::QueryParam(k), v.as_str()));
        // `body_fields` reads JSON pointers and XPaths only.
        let body = self
            .body
            .fields
            .iter()
            .filter_map(|(source, v)| match source {
                ConditionSource::XPath(p) => Some((Candidate::XPath(p), v.as_str())),
                ConditionSource::JsonPointer(p) => Some((Candidate::JsonPointer(p), v.as_str())),
                _ => None,
            });
        let headers = exchange
            .request_headers
            .iter()
            .filter(|(k, _)| !NOISY_HEADERS.contains(&k.to_lowercase().as_str()))
            .map(|(k, v)| (Candidate::Header(k), v.as_str()));
        path.chain(query).chain(body).chain(headers)
    }
}

/// What makes two responses equal: status and body, byte for byte. Bodies are already truncated to
/// `observation::max_body_size()`, so two bodies that differ only beyond that point count as equal. Response
/// headers are left out: the same body with another correlation header is not a different answer to explain.
fn response_signature(exchange: &ObservedExchange) -> (u16, &str) {
    (exchange.response_status, exchange.response_body.as_str())
}

/// The suggestion for the calls of one route or operation (oldest first), each rule carrying the conditions `base`
/// first, and the calls set aside. `None` while there are fewer calls than `min_samples()`: no decision yet, either way.
/// When no field explains the responses, the calls answered with a `5xx` status are set aside and the others tried
/// alone, if there are still `min_samples()` of them and more of them than of errors: a server error that nothing in
/// the request explains says nothing about the answers the others got, unless errors are what the route mostly does.
fn suggest_calls(
    method: &str,
    sub_path: &str,
    calls: &[&Call],
    base: &[Condition],
    asked: &Asked,
    lists: bool,
) -> Option<(Suggestion, Vec<LeftOut>)> {
    if calls.len() < min_samples() {
        return None;
    }
    let unexplained = match explain(method, sub_path, calls, base, asked, lists) {
        Ok(suggestion) => return Some((suggestion, Vec::new())),
        Err(unexplained) => unexplained,
    };
    let (errors, kept): (Vec<&Call>, Vec<&Call>) = calls
        .iter()
        .partition(|c| c.exchange().response_status >= 500);
    if !errors.is_empty()
        && kept.len() >= min_samples()
        && errors.len() < kept.len()
        && let Ok(suggestion) = explain(method, sub_path, &kept, base, asked, lists)
    {
        let mut by_status: BTreeMap<u16, usize> = BTreeMap::new();
        for call in errors {
            *by_status
                .entry(call.exchange().response_status)
                .or_default() += 1;
        }
        let left_out = by_status
            .into_iter()
            .map(|(status, count)| LeftOut { status, count })
            .collect();
        return Some((suggestion, left_out));
    }
    Some((unexplained, Vec::new()))
}

/// The suggestion for `calls` when one response, or a field, explains them all; otherwise the diagnosis. A rule that
/// repeats a value of the request is tried only when `Asked::echo` holds, one that repeats a list only when `lists` does.
fn explain(
    method: &str,
    sub_path: &str,
    calls: &[&Call],
    base: &[Condition],
    asked: &Asked,
    lists: bool,
) -> Result<Suggestion, Suggestion> {
    // Groups of equivalent responses, as indices into `calls`, in order of first appearance. Found by signature in a
    // map: comparing each call with every group found so far costs calls × groups, quadratic when every response
    // differs.
    let mut classes: Vec<Vec<usize>> = Vec::new();
    let mut class_index: HashMap<(u16, &str), usize> = HashMap::new();
    let mut class_of = Vec::with_capacity(calls.len());
    for (i, call) in calls.iter().enumerate() {
        let class = match class_index.entry(response_signature(call.exchange())) {
            Entry::Occupied(class) => *class.get(),
            Entry::Vacant(slot) => {
                slot.insert(classes.len());
                classes.push(Vec::new());
                classes.len() - 1
            }
        };
        classes[class].push(i);
        class_of.push(class);
    }
    let latest = |class: &[usize]| calls[class[class.len() - 1]].exchange();
    let rule = |conditions: ConditionGroup, sample_count, response| SuggestedRule {
        method: method.to_string(),
        sub_path: sub_path.to_string(),
        condition: match (conditions.all_of.as_slice(), conditions.any_of.is_empty()) {
            ([only], true) => Some(only.clone()),
            _ => None,
        },
        conditions,
        echo: None,
        repeats: Vec::new(),
        list: None,
        script: None,
        script_texts: Vec::new(),
        sample_count,
        response,
        redirected_to: Vec::new(),
    };
    let base_group = || ConditionGroup {
        all_of: base.to_vec(),
        any_of: Vec::new(),
    };

    if classes.len() == 1 {
        let response = build_response(latest(&classes[0]));
        return Ok(Suggestion::Unconditional {
            rule: Box::new(rule(base_group(), calls.len(), response)),
        });
    }

    let representatives: Vec<&Call> = classes.iter().map(|c| calls[c[c.len() - 1]]).collect();
    let latest_call = calls[calls.len() - 1].exchange();
    let headers = suggested_headers(latest_call);
    let infer = |lists| repeat::infer(&representatives, calls, &headers, asked.renders, lists);
    let telling = |r: &repeat::Repetition| {
        asked
            .cleaner
            .is_some_and(|cleaner| cleaner.tells(&r.fields, r.list.as_ref()))
    };
    let repetition = match asked.echo.then(|| infer(lists)).flatten() {
        // Only the fields of a list may name somebody.
        Some(repetition) if telling(&repetition) => lists
            .then(|| infer(false))
            .flatten()
            .filter(|r| !telling(r)),
        repetition => repetition,
    };
    if let Some(repetition) = repetition {
        let mut echo = rule(
            base_group(),
            calls.len(),
            MockResponse {
                status: latest_call.response_status,
                headers,
                body: repetition.body,
                chaos: None,
                events: None,
                file: None,
                callbacks: Vec::new(),
            },
        );
        echo.echo = match repetition.fields.as_slice() {
            [only] => Some(only.clone()),
            _ => None,
        };
        echo.repeats = repetition.fields;
        echo.list = repetition.list;
        echo.script = repetition.script;
        echo.script_texts = repetition.script_texts;
        return Ok(Suggestion::Echo {
            rule: Box::new(echo),
        });
    }

    let Some(choice) = find_discriminator(calls, &class_of, classes.len(), asked.cleaner) else {
        return Err(Suggestion::VarianceUnexplained {
            response_class_count: classes.len(),
        });
    };
    let rules = classes
        .iter()
        .zip(&choice.values)
        .map(|(class, values)| {
            let mut conditions = base_group();
            let equal = |value: &str| Condition {
                source: choice.candidate.source(),
                operator: Operator::Eq(value.to_string()),
            };
            match values.as_slice() {
                [one] => conditions.all_of.push(equal(one)),
                several => conditions.any_of = several.iter().map(|v| equal(v)).collect(),
            }
            rule(conditions, class.len(), build_response(latest(class)))
        })
        .collect();
    Ok(Suggestion::Conditional { rules })
}

/// Response headers never copied into a suggested rule (they stay in `ObservedExchange` for inspection):
/// `content-length` is computed from the rule's actual body when it is rendered (a fixed value would be wrong as
/// soon as the body is edited), and `date` would freeze a timestamp that means nothing in a static configuration.
const NEVER_SUGGESTED_RESPONSE_HEADERS: &[&str] = &["content-length", "date"];

/// Values are written as literal text (`literal_template`): header values are rendered when a rule answers, and what a
/// backend sent never becomes a template.
///
/// In the order of their names: they are kept in a map, and automatic mode would write the same rule again at each call.
fn suggested_headers(exchange: &ObservedExchange) -> Vec<HeaderEntry> {
    let headers: BTreeMap<_, _> = exchange.response_headers.iter().collect();
    literal_headers(headers.into_iter())
}

/// Whether a rule made from a backend's answer keeps this header: not one whose very name is a personal value.
pub(crate) fn is_kept_header(name: &str) -> bool {
    names_nobody(name)
        && !NEVER_SUGGESTED_RESPONSE_HEADERS.contains(&name.to_lowercase().as_str())
        && !crate::server::redaction::is_sensitive_header(name)
}

/// The headers of a backend's answer as a rule holds them, credentials left out (`suggested_headers`).
pub(crate) fn literal_headers<'a>(
    headers: impl Iterator<Item = (&'a String, &'a String)>,
) -> Vec<HeaderEntry> {
    headers
        .filter(|(name, _)| is_kept_header(name))
        .map(|(name, value)| HeaderEntry {
            name: name.clone(),
            value: crate::engine::template::literal_template(value),
        })
        .collect()
}

/// The captured body becomes a `Literal` fragment, which rendering copies as it is: whatever a backend sent, it never
/// becomes a template.
fn build_response(exchange: &ObservedExchange) -> MockResponse {
    MockResponse {
        status: exchange.response_status,
        headers: suggested_headers(exchange),
        body: vec![BodyFragment::Literal {
            value: exchange.response_body.clone(),
        }],
        chaos: None,
        events: None,
        file: None,
        callbacks: Vec::new(),
    }
}

/// A candidate condition source, without its value (known once the field is chosen), borrowed from the calls. The
/// order of the variants is the order of preference between fields with as many values.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Candidate<'a> {
    PathParam(&'a str),
    QueryParam(&'a str),
    /// A scalar of a JSON body, by its pointer, already escaped (RFC 6901).
    JsonPointer(&'a str),
    /// The text of an element of an XML body, by its path of local names.
    XPath(&'a str),
    Header(&'a str),
}

impl Candidate<'_> {
    /// Whether a value of this field seen once may explain a response by itself, when each response has its own value:
    /// a path parameter, a query parameter, a scalar at the top of a JSON object (`objects`: every body is one, so that
    /// `/0` is no index of an array), as suggestions did before they read headers deeply, XML and nested JSON. Any other
    /// field needs every value seen twice (`find_discriminator`).
    fn trusted_alone(&self, objects: bool) -> bool {
        match *self {
            Candidate::PathParam(_) | Candidate::QueryParam(_) => true,
            Candidate::JsonPointer(pointer) => objects && !pointer[1..].contains('/'),
            Candidate::XPath(_) | Candidate::Header(_) => false,
        }
    }

    fn source(&self) -> ConditionSource {
        match *self {
            Candidate::PathParam(k) => ConditionSource::PathParam(k.to_string()),
            Candidate::QueryParam(k) => ConditionSource::QueryParam(k.to_string()),
            Candidate::JsonPointer(k) => ConditionSource::JsonPointer(k.to_string()),
            Candidate::XPath(k) => ConditionSource::XPath(k.to_string()),
            Candidate::Header(k) => ConditionSource::Header(k.to_string()),
        }
    }

    /// The template expression that reads this source's value in a response. A name comes from the observed traffic,
    /// and an expression ends at the first `}}`, splits at a `|` and reads quotes and parentheses as its own syntax: so
    /// only a name made of letters, digits, `_`, `-` and `.` is written (a path, a JSON pointer or an XPath may also
    /// hold `/`, a pointer `~`), and any other name gets no expression.
    fn template_expression(&self) -> Option<String> {
        let (variable, key, body) = match *self {
            Candidate::PathParam(k) => ("path", k, false),
            Candidate::QueryParam(k) => ("query", k, false),
            Candidate::Header(k) => ("header", k, false),
            Candidate::JsonPointer(k) => ("body", k, true),
            Candidate::XPath(k) => ("xpath", k, true),
        };
        let plain = !key.is_empty()
            && key.chars().all(|c| {
                c.is_ascii_alphanumeric()
                    || matches!(c, '_' | '-' | '.')
                    || (body && (c == '/' || c == '~' || (!c.is_ascii() && c.is_alphanumeric())))
            });
        plain.then(|| format!("{{{{{variable}.{key}}}}}"))
    }
}

/// The field chosen to tell the responses apart, and for each response group (in the order of `classes`) the values
/// that lead to it, sorted.
struct Choice<'a> {
    candidate: Candidate<'a>,
    values: Vec<Vec<&'a str>>,
}

/// What the calls say of one field: in how many it appears, and for each value, the response group it led to and how
/// many times it was seen; `conflict` once a value led to two groups.
#[derive(Default)]
struct FieldStats<'a> {
    present: usize,
    conflict: bool,
    values: HashMap<&'a str, (usize, usize)>,
}

// Which field tells the response groups apart. A field of the request (path parameter, query parameter, body field,
// header) is judged on the calls of one route or operation, after the calls answered with a server error are set aside
// when that is needed (`suggest_calls`); `n` calls, `k > 1` response groups. Repetition is the evidence that a value
// leads to a response: a value seen once fits any sample, as an identifier unique to each call does. Responses that
// repeat a value of their request have evidence of their own, the replay of `repeat`, and never come here.
//
// | The field                                                          | Verdict                                         |
// |--------------------------------------------------------------------|-------------------------------------------------|
// | missing from at least one call (a body cut or not UTF-8 too)       | refused: an `Eq` condition never matches a call |
// |                                                                    | without it                                      |
// | a noisy header (`NOISY_HEADERS`)                                   | never a candidate                               |
// | one of its values seen with two responses                          | refused: it does not explain them               |
// | each value leads to one response, every value seen twice at least  | explains: one `Eq` rule per response, `any_of`  |
// |                                                                    | an `Eq` per value for a response reached by     |
// |                                                                    | several                                         |
// | each value leads to one response, each response reached by one     | explains for a path parameter, a query          |
// | value (k values), some value seen once                             | parameter or a scalar at the top of a JSON      |
// |                                                                    | object, as before repetition was asked; refused |
// |                                                                    | for a header, an XML field or a nested JSON     |
// |                                                                    | field (a message identifier would fit)          |
// | each value leads to one response, a response reached by several    | refused for lack of evidence                    |
// | values, some value seen once                                       |                                                 |
//
// Among the fields that explain, one that holds nothing personal wins over one that does, when the rules are not to write
// it (`Asked::cleaner`): its values tell the responses apart in the rules too. Then the one with the fewest distinct values: it cannot have fewer than `k`, and an
// identifier that changes at every call never wins over the name that decides. On a tie, the order of `Candidate`
// (path parameter, query parameter, JSON field, XML field, header), then the name of the field, in byte order. No field
// explains: `None`.
//
// One pass over the fields of every call, whatever their number: each (field, value) of a call updates its field's
// statistics once.
fn find_discriminator<'a>(
    calls: &[&'a Call],
    class_of: &[usize],
    class_count: usize,
    cleaner: Option<&Cleaner>,
) -> Option<Choice<'a>> {
    let mut stats: HashMap<Candidate<'a>, FieldStats<'a>> = HashMap::new();
    for (call, &class) in calls.iter().zip(class_of) {
        for (candidate, value) in call.fields() {
            let field = stats.entry(candidate).or_default();
            if field.conflict {
                continue;
            }
            field.present += 1;
            match field.values.entry(value) {
                Entry::Occupied(mut seen) => {
                    let (seen_class, count) = seen.get_mut();
                    if *seen_class == class {
                        *count += 1;
                    } else {
                        field.conflict = true;
                        field.values = HashMap::new();
                    }
                }
                Entry::Vacant(slot) => {
                    slot.insert((class, 1));
                }
            }
        }
    }

    let objects = calls.iter().all(|c| c.body.json_object);
    let (candidate, field) = stats
        .into_iter()
        .filter(|(candidate, field)| {
            let consistent = !field.conflict && field.present == calls.len();
            let repeated = field.values.values().all(|&(_, count)| count >= 2);
            let one_per_response = field.values.len() == class_count;
            consistent && (repeated || (one_per_response && candidate.trusted_alone(objects)))
        })
        .map(|(candidate, field)| {
            let personal = cleaner.is_some_and(|cleaner| {
                let source = candidate.source();
                field.values.keys().any(|v| cleaner.is_personal(&source, v))
            });
            (personal, candidate, field)
        })
        .min_by(|(pa, a, fa), (pb, b, fb)| (pa, fa.values.len(), a).cmp(&(pb, fb.values.len(), b)))
        .map(|(_, candidate, field)| (candidate, field))?;
    let mut values: Vec<Vec<&str>> = vec![Vec::new(); class_count];
    for (value, (class, _)) in field.values {
        values[class].push(value);
    }
    for list in &mut values {
        list.sort_unstable();
    }
    Some(Choice { candidate, values })
}

#[cfg(any(test, fuzzing))]
pub(crate) mod replay;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod proptests;

#[cfg(test)]
mod held_out;
