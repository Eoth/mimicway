//! The order of the routes of a service once segments of their paths became parameters.
//!
//! `suggestion::routes` puts a literal segment before a parameter, which is right for the paths as they were called. A
//! segment that held a personal value then takes other values than its own: its route may answer the calls of one that
//! comes after it. Between two routes, what decides is what each rule takes whole of the other route:
//!
//! | The first takes, of the second | The second takes, of the first | Which comes first |
//! |---|---|---|
//! | calls | none | the second |
//! | calls | as many | as they were |
//! | calls | fewer | the second |
//! | none, or only some requests of a rule | the same | as they were |
//!
//! Only the routes that have such a segment are compared with the others, through the segments they still write: the
//! cost follows the number of rules, not of pairs of routes.
use crate::engine::matcher::{PatternSegment, pattern_segments};
use crate::models::{Condition, ConditionSource, Operator};
use crate::server::suggestion::{EndpointSuggestion, SuggestedRule, rules_of};
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};

/// What a rule asks of a segment of the path.
enum Asked<'s> {
    /// One of these texts.
    Among(Vec<&'s str>),
    /// This shape.
    Like(&'s str),
    Anything,
}

impl Asked<'_> {
    /// Whether every segment that `other` takes is taken by this one.
    fn takes(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Anything, _) => true,
            (Self::Among(own), Self::Among(others)) => others.iter().all(|o| own.contains(o)),
            (Self::Like(own), Self::Like(other)) => own == other,
            (Self::Like(shape), Self::Among(others)) => crate::engine::regex_cache::text(shape)
                .is_some_and(|shape| others.iter().all(|other| shape.is_match(other))),
            _ => false,
        }
    }
}

struct Asking<'s> {
    segments: Vec<Asked<'s>>,
    /// The conditions on anything but the path.
    others: Vec<&'s Condition>,
    calls: usize,
}

impl<'s> Asking<'s> {
    fn of(pattern: &'s [PatternSegment], rule: &'s SuggestedRule) -> Self {
        let on = |name: &str, conditions: &'s [Condition]| -> Vec<&'s Operator> {
            let asked = conditions.iter().filter(
                |c| matches!(&c.source, ConditionSource::PathParam(asked) if asked == name),
            );
            asked.map(|c| &c.operator).collect()
        };
        let conditions = &rule.conditions;
        let segments = pattern.iter().map(|segment| {
            let PatternSegment::Param(name) = segment else {
                return match segment {
                    PatternSegment::Literal(text) => Asked::Among(vec![text]),
                    _ => Asked::Anything,
                };
            };
            let mut all_of = on(name, &conditions.all_of).into_iter();
            let one = all_of.find_map(|operator| match operator {
                Operator::Eq(value) => Some(Asked::Among(vec![value])),
                Operator::Regex(shape) => Some(Asked::Like(shape)),
                _ => None,
            });
            one.unwrap_or_else(|| {
                let one_of = on(name, &conditions.any_of);
                let values: Option<Vec<&str>> = one_of
                    .iter()
                    .map(|operator| match operator {
                        Operator::Eq(value) => Some(value.as_str()),
                        _ => None,
                    })
                    .collect();
                match values {
                    Some(values) if !values.is_empty() => Asked::Among(values),
                    _ => Asked::Anything,
                }
            })
        });
        let others = conditions.all_of.iter().chain(&conditions.any_of);
        Self {
            segments: segments.collect(),
            others: others
                .filter(|c| !matches!(c.source, ConditionSource::PathParam(_)))
                .collect(),
            calls: rule.sample_count,
        }
    }

    /// Whether this rule answers every request of the other one.
    fn takes(&self, other: &Self) -> bool {
        self.others.iter().all(|c| other.others.contains(c))
            && self.segments.len() == other.segments.len()
            && self
                .segments
                .iter()
                .zip(&other.segments)
                .all(|(a, b)| a.takes(b))
    }
}

/// The calls of a route that another one would answer, coming before it.
fn taken(by: &[Asking], of: &[Asking]) -> usize {
    let lost = of
        .iter()
        .filter(|rule| by.iter().any(|own| own.takes(rule)));
    lost.map(|rule| rule.calls).sum()
}

/// Puts the routes in the order of the table above.
pub(super) fn put_in_order(suggestions: &mut [EndpointSuggestion]) {
    let patterns: Vec<Vec<PatternSegment>> = suggestions
        .iter()
        .map(|s| pattern_segments(&s.sub_path))
        .collect();
    let asking: Vec<Vec<Asking>> = suggestions
        .iter()
        .zip(&patterns)
        .map(|(suggestion, pattern)| {
            let rules = rules_of(&suggestion.outcome);
            rules.iter().map(|rule| Asking::of(pattern, rule)).collect()
        })
        .collect();
    // The routes that may take the calls of another one, by what they write: the method, the operation, and the literal
    // segments with their places.
    type Written<'s> = (&'s str, Option<&'s str>, usize, Vec<(usize, &'s str)>);
    let written = |at: usize, kept: &dyn Fn(usize) -> bool| -> Option<Written> {
        let texts = patterns[at].iter().enumerate().filter(|(i, _)| kept(*i));
        let texts = texts.map(|(i, segment)| match segment {
            PatternSegment::Literal(text) => Some((i, text.as_str())),
            _ => None,
        });
        let one = &suggestions[at];
        let texts: Option<Vec<_>> = texts.collect();
        Some((
            &one.method,
            one.operation.as_deref(),
            patterns[at].len(),
            texts?,
        ))
    };
    let is_literal = |at: usize, i: usize| matches!(patterns[at][i], PatternSegment::Literal(_));
    let mut takers: HashMap<Written, Vec<usize>> = HashMap::new();
    let mut shapes: BTreeSet<Vec<bool>> = BTreeSet::new();
    for (at, suggestion) in suggestions.iter().enumerate() {
        if suggestion.replaced.iter().any(|name| name == PATH) {
            shapes.insert((0..patterns[at].len()).map(|i| is_literal(at, i)).collect());
            if let Some(key) = written(at, &|i| is_literal(at, i)) {
                takers.entry(key).or_default().push(at);
            }
        }
    }
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); suggestions.len()];
    let mut waits = vec![0_usize; suggestions.len()];
    let mut said: HashSet<(usize, usize)> = HashSet::new();
    for at in 0..suggestions.len() {
        for shape in shapes.iter().filter(|s| s.len() == patterns[at].len()) {
            // A parameter told by its values may be all that a literal segment takes; no route is written so.
            let Some(key) = written(at, &|i| shape[i]) else {
                continue;
            };
            for &taker in takers.get(&key).into_iter().flatten() {
                if taker == at || !said.insert((taker.min(at), taker.max(at))) {
                    continue;
                }
                let of_this = taken(&asking[taker], &asking[at]);
                let of_taker = taken(&asking[at], &asking[taker]);
                let (first, then) = match of_this.cmp(&of_taker) {
                    std::cmp::Ordering::Equal => continue,
                    std::cmp::Ordering::Greater => (at, taker),
                    std::cmp::Ordering::Less => (taker, at),
                };
                after[first].push(then);
                waits[then] += 1;
            }
        }
    }
    // As they were, each once those that come before it are there.
    let mut ready: BinaryHeap<Reverse<usize>> = BinaryHeap::new();
    ready.extend((0..waits.len()).filter(|at| waits[*at] == 0).map(Reverse));
    let mut place = vec![usize::MAX; waits.len()];
    let (mut next, mut placed) = (0, 0);
    while placed < waits.len() {
        // Three routes may each want to be before the next: the first of them breaks the ring.
        let at = ready.pop().map_or_else(
            || {
                while place[next] != usize::MAX {
                    next += 1;
                }
                next
            },
            |Reverse(at)| at,
        );
        if place[at] != usize::MAX {
            continue;
        }
        place[at] = placed;
        placed += 1;
        for &then in &after[at] {
            waits[then] -= 1;
            if waits[then] == 0 {
                ready.push(Reverse(then));
            }
        }
    }
    let mut at = place.into_iter();
    suggestions.sort_by_cached_key(|_| at.next());
}

/// What `EndpointSuggestion::replaced` says when a segment of the path became a parameter.
const PATH: &str = "/";
