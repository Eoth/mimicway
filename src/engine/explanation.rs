//! Why a request got its answer, for the request log: the rule that answered it with the verdict of each condition, or,
//! when no rule did, the nearest one and what kept it from answering. Computed when a user asks, from the request the
//! log kept, with the evaluation of the rule tester (`MatchEngine::evaluate_rule_test`): nothing is added to the path
//! of a request.
//!
//! The log does not keep all of a request, so that a verdict may be unknown:
//!
//! | The condition reads                                   | It asks for a value | It asks for its presence |
//! |-------------------------------------------------------|---------------------|--------------------------|
//! | a header whose value the log replaced (`REDACTED`)    | unknown             | as the rule tester says  |
//! | the body, of which the log kept a part only           | unknown             | unknown                  |
//! | anything else                                         | as the rule tester says                        |
//!
//! The nearest rule is the first of the list among those that lack the least, each line counting before the next:
//!
//! | What is compared                                                                                    |
//! |-----------------------------------------------------------------------------------------------------|
//! | the address: method and path taken, then the path alone, then the method alone, then neither        |
//! | the segments of the path that differ, when it is not taken                                          |
//! | the conditions that fail (those of `any_of` are one, that fails when none of them holds; the state, one) |
//! | the conditions whose verdict is unknown                                                             |
//!
//! What this does not see: the rules are those of now. One changed since the answer gives another verdict than the one
//! of that time, and the caller says so (`Outcome`).
use super::MatchEngine;
use super::matcher::{
    ConditionEvaluation, PatternSegment, RequestData, RuleTestInput, path_segments,
    pattern_segments,
};
use crate::models::{Condition, ConditionSource, Operator, Rule, TablesInReach};
use crate::server::redaction::{REDACTED, is_sensitive_header};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Matched,
    Failed,
    Unknown,
}

/// Why a verdict is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// The log keeps no value of this header.
    HeaderValue,
    /// The log kept a part of the body.
    Body,
    /// No table of this name, or none with this column, came with the request.
    Table,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConditionVerdict {
    pub condition: Condition,
    pub verdict: Verdict,
    pub missing: Option<Missing>,
    pub found_value: Option<String>,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Explanation {
    /// The rule explained, the credentials it holds in its headers replaced: a report may be made of it.
    pub rule: Rule,
    /// Whether the rule takes the request, as far as the log can tell.
    pub outcome: Verdict,
    pub method_matches: bool,
    pub sub_path_matches: bool,
    /// Whether the service was in the state the rule asks for.
    pub state_matches: bool,
    pub all_of: Vec<ConditionVerdict>,
    pub any_of: Vec<ConditionVerdict>,
}

/// The rule named `answered`, `None` when it is not there any more; without a name, the nearest rule, `None` when there
/// is no rule at all. `whole_body`: whether the log kept all the body of the request.
pub fn explain(
    rules: &[Rule],
    answered: Option<&str>,
    req: &RequestData,
    whole_body: bool,
) -> Option<Explanation> {
    if let Some(name) = answered {
        let rule = rules.iter().find(|rule| rule.name == name)?;
        return Some(judge(rule, req, whole_body).0);
    }
    let judged = rules.iter().map(|rule| judge(rule, req, whole_body));
    let nearest = judged.min_by_key(|(_, lacks)| *lacks);
    nearest.map(|(explanation, _)| explanation)
}

/// What a rule lacks to take a request, in the order of the table of this module.
type Lacks = (u8, usize, usize, usize);

fn judge(rule: &Rule, req: &RequestData, whole_body: bool) -> (Explanation, Lacks) {
    let input = RuleTestInput {
        method: &rule.method,
        sub_path: &rule.sub_path,
        conditions: &rule.conditions,
        only_in: rule.only_in(),
    };
    let tested = MatchEngine::evaluate_rule_test(input, req);
    let of = |group: Vec<ConditionEvaluation>| -> Vec<ConditionVerdict> {
        group
            .into_iter()
            .map(|one| verdict(one, whole_body, &req.tables))
            .collect()
    };
    let (all_of, any_of) = (of(tested.group.all_of), of(tested.group.any_of));
    let count = |verdict: Verdict| all_of.iter().filter(|c| c.verdict == verdict).count();
    let one_of = one_of(&any_of);
    let failed = count(Verdict::Failed)
        + usize::from(one_of == Verdict::Failed)
        + usize::from(!tested.state_matches);
    let unknown = count(Verdict::Unknown) + usize::from(one_of == Verdict::Unknown);
    let address = match (tested.sub_path_matches, tested.method_matches) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 3,
    };
    let outcome = match (address, failed, unknown) {
        (0, 0, 0) => Verdict::Matched,
        (0, 0, _) => Verdict::Unknown,
        _ => Verdict::Failed,
    };
    let differs = match tested.sub_path_matches {
        true => 0,
        false => segments_that_differ(rule.sub_path.as_deref(), &req.remaining_path),
    };
    let explanation = Explanation {
        rule: without_credentials(rule),
        outcome,
        method_matches: tested.method_matches,
        sub_path_matches: tested.sub_path_matches,
        state_matches: tested.state_matches,
        all_of,
        any_of,
    };
    (explanation, (address, differs, failed, unknown))
}

fn one_of(verdicts: &[ConditionVerdict]) -> Verdict {
    let has = |verdict: Verdict| verdicts.iter().any(|c| c.verdict == verdict);
    match verdicts.is_empty() || has(Verdict::Matched) {
        true => Verdict::Matched,
        false if has(Verdict::Unknown) => Verdict::Unknown,
        false => Verdict::Failed,
    }
}

fn verdict(
    tested: ConditionEvaluation,
    whole_body: bool,
    tables: &TablesInReach,
) -> ConditionVerdict {
    let missing = match &tested.condition.source {
        ConditionSource::Header(_) => (tested.condition.operator != Operator::Exists
            && tested.found_value.as_deref() == Some(REDACTED))
        .then_some(Missing::HeaderValue),
        ConditionSource::JsonPointer(_)
        | ConditionSource::XPath(_)
        | ConditionSource::FormField(_)
        | ConditionSource::BodyRaw => (!whole_body).then_some(Missing::Body),
        ConditionSource::QueryParam(_) | ConditionSource::PathParam(_) => None,
    };
    let missing = missing.or_else(|| match &tested.condition.operator {
        Operator::InTable { table, column } => {
            let columns = tables.named(table).map(|table| &table.columns);
            let is_there = columns.is_some_and(|columns| columns.contains(column));
            (!is_there).then_some(Missing::Table)
        }
        _ => None,
    });
    let known = missing.is_none();
    ConditionVerdict {
        condition: condition_without_credentials(&tested.condition),
        verdict: match tested.matched {
            _ if !known => Verdict::Unknown,
            true => Verdict::Matched,
            false => Verdict::Failed,
        },
        missing,
        found_value: tested.found_value.filter(|_| known),
        hint: tested.hint.filter(|_| known),
    }
}

/// How many segments of a path keep a sub-path from taking it, those too many or too few included.
fn segments_that_differ(sub_path: Option<&str>, path: &str) -> usize {
    let pattern = pattern_segments(sub_path.unwrap_or_default());
    let path = path_segments(path);
    let any = pattern.iter().position(|s| *s == PatternSegment::Any);
    let pattern = &pattern[..any.unwrap_or(pattern.len())];
    let differ = pattern
        .iter()
        .zip(&path)
        .filter(|(own, asked)| matches!(own, PatternSegment::Literal(text) if text != *asked));
    let missing = pattern.len().saturating_sub(path.len());
    let beyond = match any {
        Some(_) => 0,
        None => path.len().saturating_sub(pattern.len()),
    };
    differ.count() + missing + beyond
}

fn condition_without_credentials(condition: &Condition) -> Condition {
    let mut condition = condition.clone();
    if let ConditionSource::Header(name) = &condition.source
        && is_sensitive_header(name)
        && let Operator::Eq(value) | Operator::Contains(value) | Operator::Regex(value) =
            &mut condition.operator
    {
        *value = REDACTED.to_string();
    }
    condition
}

/// The rule with the values of the headers that carry a credential replaced, as the log replaces those of a request.
fn without_credentials(rule: &Rule) -> Rule {
    let mut rule = rule.clone();
    rule.automatic = None;
    for group in [&mut rule.conditions.all_of, &mut rule.conditions.any_of] {
        for condition in group {
            *condition = condition_without_credentials(condition);
        }
    }
    let others = rule.scenarios.iter_mut().map(|one| &mut one.response);
    for response in others.chain([&mut rule.response]) {
        for header in &mut response.headers {
            if is_sensitive_header(&header.name) {
                header.value = REDACTED.to_string();
            }
        }
    }
    rule
}

#[cfg(test)]
mod tests;
