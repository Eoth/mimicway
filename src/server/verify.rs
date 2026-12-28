//! What the application under test called: `POST /api/verify` compares the calls of the request log with a pattern and
//! an expected number, for a test that asserts them.
//!
//! The answer is "verified" only when it is certain. The log does not hold everything: it drops its oldest entries
//! (`RequestLog::dropped`), cuts the long bodies, hides the credentials, and keeps nothing but the method and the path
//! of a request that is relayed, or whose body has not come. A call whose match depends on one of these is counted as `undecided`, and a verdict that they could
//! change is not a success: a test must never pass on what nobody checked.
use crate::engine::json_pointer;
use crate::engine::matcher::{MatchEngine, RequestData, pattern_segments, patterns_meet};
use crate::i18n::tr;
use crate::models::{Condition, ConditionGroup, ConditionSource, Operator};
use crate::server::redaction::REDACTED;
use crate::server::request_log::{CapturedRequest, LogEntry};
use crate::server::validation::{VALID_METHODS, has_dot_segment};
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

/// Conditions of a pattern: each may read the body of every entry of the log.
const MAX_CONDITIONS: usize = 20;
/// Checks judged at once: each may keep a core busy for `TIME_LIMIT`.
pub static JUDGES: Semaphore = Semaphore::const_new(2);
pub const TIME_LIMIT: Duration = Duration::from_secs(5);
/// Bytes of a path, of what a condition reads or of what it expects.
const MAX_TEXT: usize = 8 * 1024;
/// Bytes a regular expression reads of one value: the time limit is looked at between two conditions, not within one.
const MAX_SEARCHED: usize = 64 * 1024;
const CALLS_SHOWN: usize = 20;
const NEAREST_SHOWN: usize = 5;

/// The body of a check: an object. A list would be read as the fields in their order, and an empty one as "any call".
pub struct Asked(pub Expectation);

impl<'de> Deserialize<'de> for Asked {
    fn deserialize<D: Deserializer<'de>>(read: D) -> Result<Self, D::Error> {
        object(read).map(Asked)
    }
}

fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(read: D) -> Result<T, D::Error> {
    struct Object<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }
    read.deserialize_map(Object(std::marker::PhantomData))
}

// A field misspelled would silently widen the pattern, or turn the expected number into its default, and so would `null`,
// what a variable of a test that was never set becomes.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    /// Any method when absent.
    #[serde(default, deserialize_with = "present")]
    pub method: Option<String>,
    /// The path as the application calls it, with `{name}` and `*` as in a service; any path when absent.
    #[serde(default, deserialize_with = "present")]
    pub path: Option<String>,
    /// The calls of this service only; its group goes with it.
    #[serde(default, deserialize_with = "present")]
    pub service: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub group: Option<String>,
    #[serde(default, deserialize_with = "every_field_known")]
    pub conditions: ConditionGroup,
    #[serde(default, deserialize_with = "present")]
    pub count: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    pub at_least: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    pub at_most: Option<u64>,
    /// What `POST /api/runtime/reset` answered: refused when somebody else has started again since.
    #[serde(default, deserialize_with = "present")]
    pub reset: Option<u64>,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(read: D) -> Result<Option<T>, D::Error> {
    T::deserialize(read).map(Some)
}

/// Reads the conditions as those of a rule, except that a field unknown to them, or given twice, is refused.
fn every_field_known<'de, D: Deserializer<'de>>(read: D) -> Result<ConditionGroup, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Group {
        #[serde(default)]
        all_of: Vec<Written>,
        #[serde(default)]
        any_of: Vec<Written>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Written {
        source: Source,
        operator: Operation,
    }
    #[derive(Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Source {
        r#type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<Value>,
    }
    #[derive(Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Operation {
        r#type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Value>,
    }
    let as_in_a_rule = |written: Vec<Written>| {
        let each = written.into_iter().map(|condition| {
            let (source, operator) = (condition.source, condition.operator);
            serde_json::from_value(json!({ "source": source, "operator": operator }))
        });
        each.collect::<Result<_, _>>().map_err(D::Error::custom)
    };
    let group: Group = object(read)?;
    Ok(ConditionGroup {
        all_of: as_in_a_rule(group.all_of)?,
        any_of: as_in_a_rule(group.any_of)?,
    })
}

fn texts_of(condition: &Condition) -> impl Iterator<Item = &str> {
    let read = match &condition.source {
        ConditionSource::QueryParam(key)
        | ConditionSource::Header(key)
        | ConditionSource::JsonPointer(key)
        | ConditionSource::XPath(key)
        | ConditionSource::FormField(key)
        | ConditionSource::PathParam(key) => Some(key.as_str()),
        ConditionSource::BodyRaw => None,
    };
    let expected = match &condition.operator {
        Operator::Eq(value) | Operator::Contains(value) | Operator::Regex(value) => {
            Some(value.as_str())
        }
        Operator::Exists | Operator::InTable { .. } => None,
    };
    read.into_iter().chain(expected)
}

/// Why a condition would hold for no call at all, whatever was called, in words.
fn unreadable(source: &ConditionSource) -> Option<String> {
    let named = |name: &String| {
        let missing = name.trim().is_empty();
        missing.then(|| tr("A condition names what it reads in \"key\".", &[]))
    };
    match source {
        ConditionSource::Header(name) => named(name).or_else(|| {
            let is_one = axum::http::HeaderName::from_bytes(name.as_bytes()).is_ok();
            (!is_one).then(|| tr("\"{0}\" is not the name of a header.", &[name]))
        }),
        ConditionSource::QueryParam(name)
        | ConditionSource::FormField(name)
        | ConditionSource::PathParam(name) => named(name),
        ConditionSource::JsonPointer(pointer) => {
            let mut after_tildes = pointer.split('~').skip(1);
            let wrong = !pointer.is_empty() && !pointer.starts_with('/')
                || !after_tildes.all(|rest| rest.starts_with(['0', '1']));
            wrong.then(|| {
                tr(
                    "\"{0}\" is not a JSON pointer, which starts with \"/\", as in \"/order/id\", and writes \"~\" as \"~0\".",
                    &[pointer],
                )
            })
        }
        ConditionSource::XPath(path) => {
            let starts = |c: char| c.is_alphabetic() || c == '_';
            let goes_on = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
            let is_name = |name: &str| name.starts_with(starts) && name.chars().all(goes_on);
            let mut names = path.strip_prefix('/').unwrap_or(path).split('/');
            (!names.all(is_name)).then(|| {
                tr(
                    "\"{0}\" is not a path of element names from the root, without prefix nor index, as in \"Envelope/Body/id\".",
                    &[path],
                )
            })
        }
        ConditionSource::BodyRaw => None,
    }
}

/// Whether a call could be at this path: a brace or a star is a whole segment or a mistake, nothing after a `*` is ever
/// read, and a path with a `.` or `..` segment is refused before it reaches a service.
fn is_pattern(path: &str) -> bool {
    let mut segments = path.split('/').peekable();
    while let Some(segment) = segments.next() {
        let name = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}'));
        let ends = segments.peek().is_none();
        let read = match (segment, name) {
            ("*", _) => ends,
            (_, Some(name)) => !name.is_empty() && !name.contains(['{', '}', '*']),
            _ => segment != ":" && !segment.contains(['{', '}', '*']),
        };
        if !read {
            return false;
        }
    }
    !has_dot_segment(path)
}

/// A number of calls: from `min` to `max`, both included.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Expected {
    min: u64,
    max: Option<u64>,
}

impl Expected {
    fn said(self) -> String {
        match self {
            Self { min, max: None } => tr("at least {0}", &[&min]),
            Self {
                min,
                max: Some(max),
            } if min == max => tr("exactly {0}", &[&min]),
            Self {
                min: 0,
                max: Some(max),
            } => tr("at most {0}", &[&max]),
            Self {
                min,
                max: Some(max),
            } => tr("between {0} and {1}", &[&min, &max]),
        }
    }
}

impl Expectation {
    /// Why it cannot be judged, in words.
    pub fn refusal(&self) -> Option<String> {
        // Before anything reads them, or repeats them in its answer.
        let named = [&self.method, &self.path, &self.service, &self.group];
        let named = named.into_iter().flatten();
        let conditions = || self.conditions.all_of.iter().chain(&self.conditions.any_of);
        if conditions().count() > MAX_CONDITIONS {
            return Some(tr(
                "A check has at most {0} conditions.",
                &[&MAX_CONDITIONS],
            ));
        }
        let read = conditions().flat_map(texts_of);
        if named
            .map(String::as_str)
            .chain(read)
            .any(|text| text.len() > MAX_TEXT)
        {
            return Some(tr("A text of a check has at most {0} bytes.", &[&MAX_TEXT]));
        }
        let method = self.method.as_deref().map(str::trim);
        if let Some(method) = method.filter(|m| !VALID_METHODS.contains(&m.to_uppercase().as_str()))
        {
            return Some(tr(
                "Invalid HTTP method \"{0}\". Accepted values: {1}.",
                &[&method, &VALID_METHODS.join(", ")],
            ));
        }
        if method.is_some_and(|method| method.eq_ignore_ascii_case("OPTIONS")) {
            return Some(tr(
                "A check cannot tell the OPTIONS calls: Mimicway answers them before any service, for browsers.",
                &[],
            ));
        }
        let path = self.path.as_deref();
        if path.is_some_and(|path| !path.starts_with('/') || path.contains(['?', '#'])) {
            return Some(tr(
                "The path starts with \"/\", as in \"/payments/{id}\", without the address of the server nor the parameters after \"?\": those are conditions.",
                &[],
            ));
        }
        if let Some(path) = path.filter(|path| !is_pattern(path)) {
            return Some(tr(
                "No call could be at \"{0}\": \"{id}\" stands for a whole segment, \"*\" for all the rest at the end, and a path has no \".\" nor \"..\" segment.",
                &[&path],
            ));
        }
        if self.count.is_some() && (self.at_least.is_some() || self.at_most.is_some()) {
            return Some(tr(
                "\"count\" is the exact number of calls: it does not go with \"at_least\" nor \"at_most\".",
                &[],
            ));
        }
        let expected = self.expected();
        if expected.max.is_some_and(|max| max < expected.min) {
            return Some(tr("\"at_least\" is more than \"at_most\".", &[]));
        }
        if self.group.is_some() && self.service.is_none() {
            return Some(tr(
                "\"group\" is the group of a \"service\": name both.",
                &[],
            ));
        }
        if let Some(refusal) = conditions().find_map(|condition| unreadable(&condition.source)) {
            return Some(refusal);
        }
        conditions().find_map(|condition| match &condition.operator {
            Operator::InTable { .. } => Some(tr(
                "A check reads the calls, not the tables of a service.",
                &[],
            )),
            _ => None,
        })
    }

    /// A regular expression that is not one, and why. Compiles them all: to be called on a thread for blocking work.
    pub fn wrong_expression(&self) -> Option<(String, String)> {
        let mut conditions = self.conditions.all_of.iter().chain(&self.conditions.any_of);
        conditions.find_map(|condition| match &condition.operator {
            Operator::Regex(pattern) => {
                let checked = crate::engine::regex_cache::check_text(pattern);
                checked
                    .err()
                    .map(|reason| (pattern.clone(), reason.to_string()))
            }
            _ => None,
        })
    }

    /// Why none of the services in reach (the patterns of their addresses) could have taken a call of this path: the
    /// path is misspelled, or its service is one the caller may not read, and "never called" would be said of nothing.
    pub fn out_of_reach(&self, addresses: impl IntoIterator<Item = String>) -> Option<String> {
        let mut addresses = addresses.into_iter().peekable();
        if addresses.peek().is_none() {
            return Some(tr(
                "There is no service here that this check could read.",
                &[],
            ));
        }
        let path = self.path.as_deref()?;
        let asked = pattern_segments(path);
        let meets = |address: String| patterns_meet(&asked, &pattern_segments(&address));
        (!addresses.any(meets)).then(|| {
            tr(
                "No service this check reads answers at \"{0}\". The path is the one the application calls, with the code of the group and the name of the service, as in \"/payments/orders/{id}\".",
                &[&path],
            )
        })
    }

    fn expected(&self) -> Expected {
        match (self.count, self.at_least, self.at_most) {
            (Some(count), ..) => Expected {
                min: count,
                max: Some(count),
            },
            (None, None, None) => Expected { min: 1, max: None },
            (None, min, max) => Expected {
                min: min.unwrap_or(0),
                max,
            },
        }
    }

    /// Whether the entry is a call of this pattern, `None` when the log does not say, with how much of the pattern it
    /// meets, to name the nearest calls. No answer when that is not known by `until`.
    fn judge(&self, entry: &LogEntry, until: Instant) -> Option<(Option<bool>, usize)> {
        let method = self
            .method
            .as_deref()
            .is_none_or(|method| MatchEngine::matches_method(method.trim(), &entry.method));
        let params = MatchEngine::matches_sub_path(&self.path, &entry.path);
        // The path says best what a call is.
        let near = usize::from(method) + 2 * usize::from(params.is_some());
        let (true, Some(params)) = (method, params) else {
            return Some((Some(false), near));
        };
        let logged = Logged::of(entry, params);
        let judged = |condition: &Condition| {
            let in_time = Instant::now() < until;
            in_time.then(|| logged.holds(condition))
        };
        let all_of: Option<Vec<_>> = self.conditions.all_of.iter().map(judged).collect();
        let any_of: Option<Vec<_>> = self.conditions.any_of.iter().map(judged).collect();
        let (all_of, any_of) = (all_of?, any_of?);
        let met = all_of.iter().chain(&any_of).filter(|v| **v == Some(true));
        let near = near + met.count();
        let every = if all_of.contains(&Some(false)) {
            Some(false)
        } else if all_of.contains(&None) {
            None
        } else {
            Some(true)
        };
        let one = if any_of.is_empty() || any_of.contains(&Some(true)) {
            Some(true)
        } else if any_of.contains(&None) {
            None
        } else {
            Some(false)
        };
        let verdict = match (every, one) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (Some(true), Some(true)) => Some(true),
            _ => None,
        };
        Some((verdict, near))
    }
}

fn is_multipart(captured: &CapturedRequest) -> bool {
    let mut headers = captured.headers.iter();
    headers.any(|(name, value)| {
        let start = value.trim_start().get(..10);
        name.eq_ignore_ascii_case("content-type")
            && start.is_some_and(|start| start.eq_ignore_ascii_case("multipart/"))
    })
}

/// The number a JSON body holds there, as it was written: 42.50 is no other amount than 42.5, and a rule reads a number
/// too long for a machine as another one.
fn number_at(body: &[u8], pointer: &str) -> Option<Box<RawValue>> {
    let value: Box<RawValue> = json_pointer::read_at(body, pointer)?;
    let is_number = value
        .get()
        .starts_with(|c: char| c == '-' || c.is_ascii_digit());
    is_number.then_some(value)
}

/// A logged call, as a rule would read it.
struct Logged<'a> {
    captured: Option<&'a CapturedRequest>,
    request: RequestData,
    /// What the pattern captured in the path.
    params: HashMap<String, String>,
}

impl<'a> Logged<'a> {
    fn of(entry: &'a LogEntry, params: HashMap<String, String>) -> Self {
        let captured = entry.captured.as_deref();
        let kept = captured.cloned();
        let kept = kept.map(|kept| RequestData {
            query_params: kept.query_params,
            headers: kept.headers,
            body: kept.body.into_bytes(),
            content_type: kept.content_type,
            path_params: kept.path_params,
            ..RequestData::default()
        });
        Self {
            captured,
            request: kept.unwrap_or_default(),
            params,
        }
    }

    /// Whether the condition holds, `None` when what it reads was not kept.
    fn holds(&self, condition: &Condition) -> Option<bool> {
        let kept = match (&condition.source, self.captured) {
            // A parameter that neither the pattern nor the service names says nothing of the call.
            (ConditionSource::PathParam(name), captured) => {
                let of_service = captured.is_some_and(|kept| kept.path_params.contains_key(name));
                of_service || self.params.contains_key(name)
            }
            (_, None) => false,
            (ConditionSource::QueryParam(_), _) => true,
            (ConditionSource::Header(name), Some(captured)) => {
                let is_hidden = |(key, value): (&String, &String)| {
                    key.eq_ignore_ascii_case(name) && value == REDACTED
                };
                condition.operator == Operator::Exists || !captured.headers.iter().any(is_hidden)
            }
            // Nothing here reads a form sent in parts.
            (ConditionSource::FormField(_), Some(captured)) if is_multipart(captured) => false,
            // A body that is not UTF-8 is logged with U+FFFD in place of what it had.
            (
                ConditionSource::JsonPointer(_)
                | ConditionSource::XPath(_)
                | ConditionSource::FormField(_)
                | ConditionSource::BodyRaw,
                Some(captured),
            ) => !captured.body_truncated && !captured.body.contains('\u{FFFD}'),
        };
        if kept
            && let (ConditionSource::JsonPointer(pointer), Operator::Eq(expected)) =
                (&condition.source, &condition.operator)
            && let Some(sent) = number_at(&self.request.body, pointer)
            && let Some(expected) = Decimal::parse(expected)
        {
            return Decimal::parse(sent.get()).map(|sent| sent == expected);
        }
        let params = Some(&self.params);
        if let Operator::Regex(_) = condition.operator
            && MatchEngine::extract(&condition.source, &self.request, params)
                .is_some_and(|value| value.len() > MAX_SEARCHED)
        {
            return None;
        }
        let alone = ConditionGroup {
            all_of: vec![condition.clone()],
            any_of: Vec::new(),
        };
        kept.then(|| MatchEngine::matches_group(&alone, &self.request, params))
    }
}

/// A call, as short as a test report wants it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Call {
    pub timestamp: u64,
    pub group_name: Option<String>,
    pub service_name: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub rule_matched: Option<String>,
}

impl Call {
    fn of(entry: &LogEntry) -> Self {
        Self {
            timestamp: entry.timestamp,
            group_name: entry.group_name.clone(),
            service_name: entry.service_name.clone(),
            method: entry.method.clone(),
            path: entry.path.clone(),
            status: entry.status,
            rule_matched: entry.rule_matched.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Verdict {
    pub verified: bool,
    /// Set by `Verdict::said`, in the language of the request.
    pub message: String,
    pub found: u64,
    /// Calls the log does not hold enough of to say.
    pub undecided: u64,
    /// Calls the log dropped since it was last cleared, any of which could have been one.
    pub dropped: u64,
    /// The latest of those found.
    pub calls: Vec<Call>,
    /// When too few were found: the other calls that look most like the pattern.
    pub nearest: Vec<Call>,
    #[serde(skip)]
    expected: Expected,
}

impl Verdict {
    /// Judges the entries in reach of the caller, the latest first; `None` when that is not done by `until`.
    pub fn of(
        expectation: &Expectation,
        entries: &[Arc<LogEntry>],
        dropped: u64,
        until: Instant,
    ) -> Option<Self> {
        let expected = expectation.expected();
        let (mut found, mut undecided) = (0, 0);
        let mut calls = Vec::new();
        let mut others = Vec::new();
        // A callback is a call of Mimicway, not of the application.
        for entry in entries.iter().filter(|entry| entry.callback.is_none()) {
            if Instant::now() >= until {
                return None;
            }
            match expectation.judge(entry, until)? {
                (Some(true), _) => {
                    found += 1;
                    if calls.len() < CALLS_SHOWN {
                        calls.push(Call::of(entry));
                    }
                }
                (None, _) => undecided += 1,
                (Some(false), near) => others.push((near, entry)),
            }
        }
        let nearest = if found < expected.min {
            others.sort_by_key(|(near, _)| std::cmp::Reverse(*near));
            let nearest = others.iter().take(NEAREST_SHOWN);
            nearest.map(|(_, entry)| Call::of(entry)).collect()
        } else {
            Vec::new()
        };
        let at_most = |max| dropped == 0 && found + undecided <= max;
        Some(Self {
            verified: found >= expected.min && expected.max.is_none_or(at_most),
            message: String::new(),
            found,
            undecided,
            dropped,
            calls,
            nearest,
            expected,
        })
    }

    /// The verdict in one text, for the message of an assertion.
    pub fn said(mut self) -> Self {
        let expected = self.expected.said();
        let mut said = vec![tr(
            "Calls expected: {0}; found: {1}.",
            &[&expected, &self.found],
        )];
        if !self.verified {
            if self.undecided > 0 {
                said.push(tr(
                    "Calls that cannot be checked: {0}. The log cuts long bodies (REQUEST_LOG_MAX_BODY_SIZE), hides credentials, gives a regular expression 64 KiB to read, and keeps only the method and the path of a call that is relayed or whose body has not come.",
                    &[&self.undecided],
                ));
            }
            if self.dropped > 0 {
                said.push(tr(
                    "Calls the log no longer holds: {0}. Clear it before the test (DELETE /api/logs), or let it hold more (REQUEST_LOG_MAX_ENTRIES).",
                    &[&self.dropped],
                ));
            }
            if !self.nearest.is_empty() {
                let calls = self.nearest.iter();
                let calls: Vec<String> = calls
                    .map(|call| {
                        let answer = match call.status {
                            0 => tr("no answer", &[]),
                            status => status.to_string(),
                        };
                        format!("{} {} ({answer})", call.method, call.path)
                    })
                    .collect();
                said.push(tr("Nearest calls: {0}.", &[&calls.join(", ")]));
            }
        }
        self.message = said.join(" ");
        self
    }
}

mod decimal;
use decimal::Decimal;

#[cfg(test)]
mod tests;
