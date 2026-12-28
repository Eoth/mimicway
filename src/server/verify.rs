//! What the application under test called: `POST /api/verify` compares the calls of the request log with a pattern and
//! an expected number, for a test that asserts them.
//!
//! The answer is "verified" only when it is certain. The log does not hold everything: it drops its oldest entries
//! (`RequestLog::dropped`), cuts the long bodies, hides the credentials, and keeps nothing of a relayed request but its
//! method and path. A call whose match depends on one of these is counted as `undecided`, and a verdict that they could
//! change is not a success: a test must never pass on what nobody checked.
use crate::engine::matcher::{MatchEngine, RequestData};
use crate::i18n::tr;
use crate::models::{Condition, ConditionGroup, ConditionSource, Operator};
use crate::server::redaction::REDACTED;
use crate::server::request_log::{CapturedRequest, LogEntry};
use crate::server::validation::VALID_METHODS;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// Conditions of a pattern: each may read the body of every entry of the log.
const MAX_CONDITIONS: usize = 20;
const CALLS_SHOWN: usize = 20;
const NEAREST_SHOWN: usize = 5;

// A field misspelled would silently widen the pattern, or turn the expected number into its default.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    /// Any method when absent.
    pub method: Option<String>,
    /// The path as the application calls it, with `{name}` and `*` as in a service; any path when absent.
    pub path: Option<String>,
    /// The calls of this service only; its group goes with it.
    pub service: Option<String>,
    pub group: Option<String>,
    #[serde(default)]
    pub conditions: ConditionGroup,
    pub count: Option<u64>,
    pub at_least: Option<u64>,
    pub at_most: Option<u64>,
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
        let method = self.method.as_deref().map(str::trim);
        if let Some(method) = method.filter(|m| !VALID_METHODS.contains(&m.to_uppercase().as_str()))
        {
            return Some(tr(
                "Invalid HTTP method \"{0}\". Accepted values: {1}.",
                &[&method, &VALID_METHODS.join(", ")],
            ));
        }
        let path = self.path.as_deref();
        if path.is_some_and(|path| !path.starts_with('/') || path.contains(['?', '#'])) {
            return Some(tr(
                "The path starts with \"/\", as in \"/payments/{id}\", without the address of the server nor the parameters after \"?\": those are conditions.",
                &[],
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
        let conditions = || self.conditions.all_of.iter().chain(&self.conditions.any_of);
        if conditions().count() > MAX_CONDITIONS {
            return Some(tr(
                "A check has at most {0} conditions.",
                &[&MAX_CONDITIONS],
            ));
        }
        conditions().find_map(|condition| match &condition.operator {
            Operator::InTable { .. } => Some(tr(
                "A check reads the calls, not the tables of a service.",
                &[],
            )),
            Operator::Regex(pattern) => {
                crate::engine::regex_cache::check_text(pattern)
                    .err()
                    .map(|reason| {
                        tr(
                            "Invalid regular expression \"{0}\": {1}",
                            &[pattern, &reason],
                        )
                    })
            }
            _ => None,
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
    /// meets, to name the nearest calls.
    fn judge(&self, entry: &LogEntry) -> (Option<bool>, usize) {
        let method = self
            .method
            .as_deref()
            .is_none_or(|method| MatchEngine::matches_method(method.trim(), &entry.method));
        let params = MatchEngine::matches_sub_path(&self.path, &entry.path);
        // The path says best what a call is.
        let near = usize::from(method) + 2 * usize::from(params.is_some());
        let (true, Some(params)) = (method, params) else {
            return (Some(false), near);
        };
        let logged = Logged::of(entry, params);
        let judged = |condition: &Condition| logged.holds(condition);
        let all_of: Vec<Option<bool>> = self.conditions.all_of.iter().map(judged).collect();
        let any_of: Vec<Option<bool>> = self.conditions.any_of.iter().map(judged).collect();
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
        (verdict, near)
    }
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
        let captured = entry.captured.as_ref();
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
            // The parameters of the path need nothing but the path.
            (ConditionSource::PathParam(name), None) => self.params.contains_key(name),
            (_, None) => false,
            (ConditionSource::QueryParam(_) | ConditionSource::PathParam(_), _) => true,
            (ConditionSource::Header(name), Some(captured)) => {
                let is_hidden = |(key, value): (&String, &String)| {
                    key.eq_ignore_ascii_case(name) && value == REDACTED
                };
                condition.operator == Operator::Exists || !captured.headers.iter().any(is_hidden)
            }
            // A body that is not UTF-8 is logged with U+FFFD in place of what it had.
            (
                ConditionSource::JsonPointer(_)
                | ConditionSource::XPath(_)
                | ConditionSource::FormField(_)
                | ConditionSource::BodyRaw,
                Some(captured),
            ) => !captured.body_truncated && !captured.body.contains('\u{FFFD}'),
        };
        let alone = ConditionGroup {
            all_of: vec![condition.clone()],
            any_of: Vec::new(),
        };
        kept.then(|| MatchEngine::matches_group(&alone, &self.request, Some(&self.params)))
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
    /// Judges the entries in reach of the caller, the latest first.
    pub fn of(expectation: &Expectation, entries: &[Arc<LogEntry>], dropped: u64) -> Self {
        let expected = expectation.expected();
        let (mut found, mut undecided) = (0, 0);
        let mut calls = Vec::new();
        let mut others = Vec::new();
        // A callback is a call of Mimicway, not of the application.
        for entry in entries.iter().filter(|entry| entry.callback.is_none()) {
            match expectation.judge(entry) {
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
        Self {
            verified: found >= expected.min && expected.max.is_none_or(at_most),
            message: String::new(),
            found,
            undecided,
            dropped,
            calls,
            nearest,
            expected,
        }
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
                    "Calls that cannot be checked: {0}. The log cuts long bodies (REQUEST_LOG_MAX_BODY_SIZE), hides credentials, and keeps only the method and the path of a relayed call.",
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
                    .map(|call| format!("{} {} ({})", call.method, call.path, call.status))
                    .collect();
                said.push(tr("Nearest calls: {0}.", &[&calls.join(", ")]));
            }
        }
        self.message = said.join(" ");
        self
    }
}

#[cfg(test)]
mod tests;
