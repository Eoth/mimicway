//! The order of the routes of a service once segments of their paths became parameters.
//!
//! `suggestion::routes` puts a literal segment before a parameter, which is right for the paths as they were called. A
//! segment that held a personal value then takes other values than its own: its route may answer the calls of one that
//! comes after it. What each route takes of another is not deduced from its conditions: the calls observed are asked of
//! the rules, by the engine that will answer them.
//!
//! 1. The routes are ordered by what they ask (`by_what_they_ask`): a literal segment, a value, a shape, anything.
//! 2. Of two routes that answer each other's calls differently, the one that loses more calls when it comes second is put
//!    first; as many in both directions, or none, leaves them as they were.
//! 3. The second order is given only when more calls are answered by their own route than in the first one.
//!
//! **What it costs.** A call is asked only of the routes that write its literal segments and take its operation, at most
//! `MAX_TAKERS` of them: past that number, the others keep the place that the first order gives them. A route has as many
//! rules as the calls it was drawn from, so each call on each rule would be a square: at most `MAX_ASKED` rules are asked
//! in all, shared among the routes, and each call asked counts for those of its route that are not.
use crate::engine::RequestData;
use crate::engine::matcher::{MatchEngine, PatternSegment, pattern_segments};
use crate::models::{Condition, ConditionGroup, ConditionSource, Operator, Rule};
use crate::server::observation::{ObservationKey, ObservedExchange};
use crate::server::suggestion::{EndpointSuggestion, rules_of};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

/// The most routes a call is asked of, beside its own.
const MAX_TAKERS: usize = 32;
/// The most rules asked, all calls together.
const MAX_ASKED: usize = 100_000;
/// The most places of the literal segments that are looked up for a call: `/{id}/open` and `/list/{id}` have two.
const MAX_SHAPES: usize = 64;

/// What a route asks, the one that asks the least last: for each segment, a literal (0), a value (1), a shape (2) or
/// nothing that another route could not have (3); then whether it takes every SOAP operation.
fn asks(suggestion: &EndpointSuggestion) -> (Vec<u8>, bool) {
    // The least that one of its rules asks of a parameter.
    let of_parameter = |name: &str| {
        let of = |c: &Condition| match (&c.source, &c.operator) {
            (ConditionSource::PathParam(asked), Operator::Eq(_)) if asked == name => 1,
            (ConditionSource::PathParam(asked), Operator::Regex(_)) if asked == name => 2,
            _ => 3,
        };
        let rules = rules_of(&suggestion.outcome).into_iter();
        let by_rule = rules.map(|rule| {
            let ConditionGroup { all_of, any_of } = &rule.conditions;
            let one_of = any_of.iter().map(of).max();
            all_of.iter().map(of).chain(one_of).min().unwrap_or(3)
        });
        by_rule.max().unwrap_or(3)
    };
    let segments = pattern_segments(&suggestion.sub_path);
    let segments = segments.iter().map(|segment| match segment {
        PatternSegment::Literal(_) => 0,
        PatternSegment::Param(name) => of_parameter(name),
        _ => 3,
    });
    (segments.collect(), suggestion.operation.is_none())
}

fn by_what_they_ask(suggestions: &mut [EndpointSuggestion]) {
    suggestions.sort_by_cached_key(asks);
}

/// A call observed: the route its rule comes from, and the others that would answer it, with something else or not.
struct Call {
    own: usize,
    /// How many calls of its route it stands for.
    counts: usize,
    takers: Vec<(usize, bool)>,
}

impl Call {
    /// Whether its own route answers it, or another one with the same thing, the routes being at these places.
    fn is_right(&self, place: &[usize]) -> bool {
        let first = self.takers.iter().min_by_key(|(at, _)| place[*at]);
        first.is_none_or(|(at, same)| *same || place[self.own] < place[*at])
    }
}

fn request_of(key: &ObservationKey, exchange: &ObservedExchange) -> RequestData {
    RequestData {
        tables: Default::default(),
        state: None,
        query_params: exchange.request_query_params.clone(),
        headers: exchange.request_headers.clone(),
        body: exchange.request_body.clone().into_bytes(),
        content_type: exchange.request_content_type.clone(),
        path_params: exchange.request_path_params.clone(),
        method: key.method.clone(),
        remaining_path: key.sub_path.clone(),
    }
}

/// The routes by their method, their length and the literal segments they write, with their places.
type Writing<'s> = HashMap<(&'s str, usize, Vec<(usize, &'s str)>), Vec<usize>>;

/// A call observed, and the routes that may take it from its own.
type Met<'e> = (&'e ObservationKey, &'e ObservedExchange, Rc<[usize]>);

/// The calls that a route answers and another one would.
fn contested(
    suggestions: &[EndpointSuggestion],
    endpoints: &[(ObservationKey, Vec<ObservedExchange>)],
) -> Vec<Call> {
    let patterns: Vec<Vec<PatternSegment>> = suggestions
        .iter()
        .map(|s| pattern_segments(&s.sub_path))
        .collect();
    let rules: Vec<Vec<Rule>> = suggestions
        .iter()
        .map(|s| {
            let rules = rules_of(&s.outcome).into_iter();
            rules.map(crate::server::automatic::to_rule).collect()
        })
        .collect();
    let mut writing: Writing = HashMap::new();
    // The places of the literal segments in a path of each length.
    let mut shapes: HashMap<usize, BTreeSet<Vec<usize>>> = HashMap::new();
    let mut routes_of: HashMap<(&str, &str, Option<&str>), usize> = HashMap::new();
    for (at, suggestion) in suggestions.iter().enumerate() {
        let written: Vec<(usize, &str)> = patterns[at]
            .iter()
            .enumerate()
            .filter_map(|(i, segment)| match segment {
                PatternSegment::Literal(text) => Some((i, text.as_str())),
                _ => None,
            })
            .collect();
        let method = suggestion.method.as_str();
        let length = patterns[at].len();
        let shape = written.iter().map(|(i, _)| *i).collect();
        shapes.entry(length).or_default().insert(shape);
        let key = (method, length, written);
        writing.entry(key).or_default().push(at);
        for path in &suggestion.every_path {
            routes_of.insert((method, path, suggestion.operation.as_deref()), at);
        }
    }
    // The calls of each route that others may take, with those others.
    let mut met: Vec<Vec<Met>> = vec![Vec::new(); suggestions.len()];
    for (key, exchanges) in endpoints {
        let (method, path) = (key.method.as_str(), key.sub_path.as_str());
        let route = |operation| routes_of.get(&(method, path, operation));
        let Some(&own) = route(key.operation.as_deref()).or_else(|| route(None)) else {
            continue;
        };
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let shapes = shapes.get(&segments.len()).into_iter().flatten();
        let takes = |at: usize| match (&suggestions[at].operation, &key.operation) {
            (Some(asked), Some(called)) => asked == called,
            _ => true,
        };
        let others: Rc<[usize]> = shapes
            .take(MAX_SHAPES)
            .filter_map(|shape| {
                let written = shape.iter().map(|&i| (i, segments[i])).collect();
                writing.get(&(method, segments.len(), written))
            })
            .flatten()
            .copied()
            .filter(|&at| at != own && takes(at))
            .take(MAX_TAKERS)
            .collect();
        if !others.is_empty() {
            met[own].extend(exchanges.iter().map(|e| (key, e, others.clone())));
        }
    }
    let asked_of = |own: usize, others: &[usize]| -> usize {
        rules[own].len() + others.iter().map(|&at| rules[at].len()).sum::<usize>()
    };
    // The rules to ask for all the calls of a route; the route that has the fewest first, which leaves its share to others.
    let mut whole: Vec<(usize, usize)> = (0..met.len())
        .filter(|&own| !met[own].is_empty())
        .map(|own| {
            let of_calls = met[own].iter().map(|(_, _, others)| asked_of(own, others));
            (of_calls.sum(), own)
        })
        .collect();
    whole.sort_unstable();
    let mut calls = Vec::new();
    let mut left = MAX_ASKED;
    for (turn, &(cost, own)) in whole.iter().enumerate() {
        let share = left / (whole.len() - turn);
        let of_route = &met[own];
        let asked = match cost <= share {
            true => of_route.len(),
            false => of_route.len() * share / cost,
        };
        // Spread over the calls of the route, as they were observed; each stands for those up to the next one.
        let place = |i: usize| i * of_route.len() / asked;
        for i in 0..asked {
            let (key, exchange, others) = &of_route[place(i)];
            let Some(rest) = left.checked_sub(asked_of(own, others)) else {
                break;
            };
            left = rest;
            let request = request_of(key, exchange);
            let answer = |at: usize| {
                let first = MatchEngine::first_match(&rules[at], &request);
                first.map(|(rule, _)| (&rule.response, &rule.script))
            };
            let Some(observed) = answer(own) else {
                continue;
            };
            let takers = others.iter().filter_map(|&at| Some((at, answer(at)?)));
            let takers: Vec<_> = takers.map(|(at, said)| (at, said == observed)).collect();
            if !takers.is_empty() {
                let counts = place(i + 1) - place(i);
                calls.push(Call {
                    own,
                    counts,
                    takers,
                });
            }
        }
    }
    calls
}

/// Puts the routes in the order described above.
pub(super) fn put_in_order(
    suggestions: &mut [EndpointSuggestion],
    endpoints: &[(ObservationKey, Vec<ObservedExchange>)],
) {
    by_what_they_ask(suggestions);
    let calls = contested(suggestions, endpoints);
    // The calls that the first route of a pair loses when it comes after the second.
    let mut lost: HashMap<(usize, usize), usize> = HashMap::new();
    for call in &calls {
        for (taker, _) in call.takers.iter().filter(|(_, same)| !same) {
            *lost.entry((call.own, *taker)).or_default() += call.counts;
        }
    }
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); suggestions.len()];
    let mut waits = vec![0_usize; suggestions.len()];
    for (&(first, then), &calls) in &lost {
        if calls > lost.get(&(then, first)).copied().unwrap_or(0) {
            after[first].push(then);
            waits[then] += 1;
        }
    }
    // As they were, each once those that come before it are there. Three routes may each want to be before the next: the
    // first of them breaks the ring.
    let mut ready: BTreeSet<usize> = (0..waits.len()).filter(|at| waits[*at] == 0).collect();
    let mut left: BTreeSet<usize> = (0..waits.len()).collect();
    let mut place = vec![0; waits.len()];
    for turn in 0..place.len() {
        let Some(at) = ready.pop_first().or_else(|| left.first().copied()) else {
            break;
        };
        left.remove(&at);
        place[at] = turn;
        for &then in &after[at] {
            waits[then] -= 1;
            if waits[then] == 0 && left.contains(&then) {
                ready.insert(then);
            }
        }
    }
    let right = |place: &[usize]| -> usize {
        let right = calls.iter().filter(|call| call.is_right(place));
        right.map(|call| call.counts).sum()
    };
    let as_they_were: Vec<usize> = (0..suggestions.len()).collect();
    if right(&place) > right(&as_they_were) {
        let mut at = place.into_iter();
        suggestions.sort_by_cached_key(|_| at.next());
    }
}
