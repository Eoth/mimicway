//! The personal values and the credentials of the rules suggested from observed traffic (decision 6), replaced as those
//! of a recording are: the same recognition, the same fake data, the same conditions. Automatic mode saves its rules
//! without anybody reading them, so that nothing here is a choice.
//!
//! What a suggestion says that a recording does not:
//!
//! - **It chooses the field that tells the answers apart.** Between two that do, one that holds nothing personal wins
//!   (`Cleaner::is_personal`, read by `suggestion::find_discriminator`): its values can be written.
//! - **Rules told apart by a personal value alone become the same rule** once the value is not written. One is kept, by what
//!   it answers alone (`telling_most`): the lowest status, then the longest body. Automatic mode saves after each call,
//!   over the latest ones: the last answer, which a recording keeps, or the most frequent one would change the rule again
//!   and again. `EndpointSuggestion::merged` counts the others.
//! - **It repeats fields of the request by their name**, in a template or in a script: one whose name is personal is not
//!   repeated (`Cleaner::tells`).
//! - **A script writes texts of the answers as they are.** When they hold a personal value, the suggestion gives way to the
//!   one without lists, as for the address of a backend (`links::redirect_suggestions`).
use super::personal::{self, Choices, Known, Replaced, Seeds};
use super::rules::{Field, Said, held_segment, learn_credentials, said};
use crate::engine::matcher::PatternSegment;
use crate::models::{BodyFragment, Condition, ConditionGroup, ConditionSource, Operator};
use crate::server::observation::{ObservationKey, ObservedExchange};
use crate::server::suggestion::{
    EndpointSuggestion, MAX_LISTED_PATHS, RepeatedList, SuggestedRule, Suggestion,
    in_form_of_0_5_0, request_fields, rules_of,
};
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};

/// The personal values and the credentials of the traffic of one service, to be left out of what it suggests.
pub struct Cleaner<'a> {
    seeds: &'a Seeds,
    known: Known,
    /// What a condition asks for in place of a value a request held, by its field.
    asked: HashMap<(Field, String), Said>,
    /// The parameters of the listen path, whose names no segment of a sub-path takes.
    reserved: HashSet<String>,
}

impl<'a> Cleaner<'a> {
    pub fn new(endpoints: &[(ObservationKey, Vec<ObservedExchange>)], seeds: &'a Seeds) -> Self {
        let exchanges = || endpoints.iter().flat_map(|(_, exchanges)| exchanges);
        let nothing = Known::with(&Choices::default());
        let mut known = Known::with(&Choices::default());
        let requests: Vec<[Vec<(Field, String)>; 3]> = exchanges().map(fields_of).collect();
        for (exchange, parts) in exchanges().zip(&requests) {
            let answer = exchange.response_content_type.as_deref();
            known.learn_body(&exchange.response_body, answer, &nothing);
            for value in exchange.response_headers.values() {
                known.learn_header(value, &nothing);
            }
            let asked = exchange.request_content_type.as_deref();
            known.learn_body(&exchange.request_body, asked, &nothing);
            for part in parts {
                let asked: Vec<_> = part.iter().map(|(f, v)| (f.names(), v.as_str())).collect();
                known.learn_asked(&asked, &nothing);
                learn_credentials(part, xml_of(part, exchange), &mut known);
            }
        }
        let mut asked = HashMap::new();
        for (exchange, parts) in exchanges().zip(requests) {
            for fields in parts {
                let xml = xml_of(&fields, exchange);
                let part = said(fields.clone(), xml, &known, &mut Replaced::default());
                for (field, value) in fields {
                    match part.fields.get(&field) {
                        Some(Said::Value(_)) => {}
                        Some(said) => {
                            asked.insert((field, value), said.clone());
                        }
                        None => {
                            asked.insert((field, value), Said::Unwritable);
                        }
                    }
                }
            }
        }
        let reserved = exchanges().flat_map(|e| e.request_path_params.keys().cloned());
        Self {
            seeds,
            known,
            asked,
            reserved: reserved.collect(),
        }
    }

    /// What a condition on `value` asks for in its place, when it may not write it.
    fn instead(&self, source: &ConditionSource, value: &str) -> Option<Said> {
        let field = Field::of(source)?;
        let said = self.asked.get(&(field, value.to_string())).cloned();
        match source {
            // The parameter a pattern takes is no field of the exchange.
            ConditionSource::PathParam(_) => said.or_else(|| {
                let held = personal::in_segment(value, &self.known);
                held.map(|(held, _)| Said::of_segment(held).1)
            }),
            _ => said,
        }
    }

    /// Whether the very name of a field is a personal value or a credential.
    fn is_somebody(&self, source: &ConditionSource) -> bool {
        Field::of(source).is_some_and(|field| field.names_somebody(&self.known))
    }

    /// Whether a condition may not write this value of a field.
    pub fn is_personal(&self, source: &ConditionSource, value: &str) -> bool {
        self.instead(source, value).is_some()
    }

    /// Whether a rule that repeats these fields, or this list, would write a personal value: their names.
    pub fn tells(&self, repeated: &[ConditionSource], list: Option<&RepeatedList>) -> bool {
        let telling = |field: Field| field.names_somebody(&self.known);
        let of_items = list.iter().flat_map(|list| {
            let fields = list.fields.iter().map(|name| Field::Json(name.clone()));
            fields.chain(Field::of(&list.items))
        });
        repeated
            .iter()
            .filter_map(Field::of)
            .chain(of_items)
            .any(telling)
    }

    /// The condition with the shape or the presence of the value it asks for, when that one is personal; `None` when it
    /// cannot be written at all.
    fn condition(&self, condition: &Condition) -> Option<Condition> {
        if self.is_somebody(&condition.source) {
            return None;
        }
        let Operator::Eq(value) = &condition.operator else {
            return Some(condition.clone());
        };
        let operator = match self.instead(&condition.source, value) {
            None => return Some(condition.clone()),
            Some(Said::Unwritable) => return None,
            Some(said) => said.operator(),
        };
        Some(Condition {
            source: condition.source.clone(),
            operator,
        })
    }

    fn conditions(&self, group: &ConditionGroup) -> Option<ConditionGroup> {
        let all_of: Option<Vec<_>> = group.all_of.iter().map(|c| self.condition(c)).collect();
        let mut all_of = all_of?;
        let mut any_of: Vec<Condition> = Vec::new();
        for condition in &group.any_of {
            let condition = self.condition(condition)?;
            // The values of one field: its presence takes them all.
            if condition.operator == Operator::Exists {
                any_of = vec![condition];
                break;
            }
            if !any_of.contains(&condition) {
                any_of.push(condition);
            }
        }
        if any_of.len() == 1 {
            all_of.append(&mut any_of);
        }
        Some(ConditionGroup { all_of, any_of })
    }

    /// `sub_path` with a parameter for each segment that holds a personal value, and what is asked of it.
    fn sub_path(&self, sub_path: &str, replaced: &mut Replaced) -> (String, Vec<Condition>) {
        let mut taken = self.reserved.clone();
        let segments = || sub_path.split('/').filter(|s| !s.is_empty());
        taken.extend(
            segments().filter_map(|raw| match PatternSegment::read(raw) {
                PatternSegment::Param(name) => Some(name.to_string()),
                _ => None,
            }),
        );
        let mut asked = Vec::new();
        let mut written = String::new();
        for raw in segments() {
            written.push('/');
            let held = match PatternSegment::read(raw) {
                PatternSegment::Literal(text) => {
                    held_segment(&text, &self.known, &mut taken, replaced)
                }
                _ => None,
            };
            match held {
                Some((name, said)) => {
                    written.push_str(&format!("{{{name}}}"));
                    asked.push(Condition {
                        source: ConditionSource::PathParam(name),
                        operator: said.operator(),
                    });
                }
                None => written.push_str(raw),
            }
        }
        match asked.is_empty() {
            true => (sub_path.to_string(), asked),
            false => (written, asked),
        }
    }

    /// Whether the script of a rule writes a personal value: its texts are read where the answer holds them.
    fn script_tells(&self, rule: &SuggestedRule) -> bool {
        const VALUE: char = '\u{f8ff}';
        let [head, tail, gap, inner @ ..] = rule.script_texts.as_slice() else {
            return false;
        };
        let mut text = String::new();
        let mut script = 0..0;
        for fragment in &rule.response.body {
            match fragment {
                BodyFragment::Template { template } if template.contains("script.") => {
                    let start = text.len();
                    text.push_str(head);
                    for piece in inner {
                        text.push_str(piece);
                        text.push(VALUE);
                    }
                    for piece in [gap, tail] {
                        text.push_str(piece);
                    }
                    script = start..text.len();
                }
                BodyFragment::Template { .. } => text.push(VALUE),
                BodyFragment::Literal { value } => text.push_str(value),
                _ => {}
            }
        }
        let found = personal::find(&text, content_type(rule), &self.known);
        found.iter().any(|found| {
            let within = found.range.start < script.end && script.start < found.range.end;
            within && found.value.chars().any(|c| c != VALUE)
        })
    }

    /// Gives up the scripts that would write a personal value. Before `links::redirect_suggestions`, which rewrites the
    /// suggestion that takes their place.
    pub fn drop_telling_scripts(&self, suggestions: &mut [EndpointSuggestion]) {
        for suggestion in suggestions {
            if rules_of(&suggestion.outcome)
                .iter()
                .any(|rule| self.script_tells(rule))
            {
                suggestion.give_up_lists();
            }
        }
    }

    /// The rules of a suggestion without the personal values.
    fn clean(&self, suggestion: &mut EndpointSuggestion) {
        let mut replaced = Replaced::default();
        let (sub_path, of_path) = self.sub_path(&suggestion.sub_path, &mut replaced);
        let rules = match &mut suggestion.outcome {
            Suggestion::Unconditional { rule } | Suggestion::Echo { rule } => {
                std::slice::from_mut(rule.as_mut())
            }
            Suggestion::Conditional { rules } | Suggestion::Rules { rules } => rules.as_mut_slice(),
            Suggestion::VarianceUnexplained { .. } => &mut [],
        };
        let mut hidden = Vec::new();
        for rule in rules {
            rule.sub_path = sub_path.clone();
            match self.conditions(&rule.conditions) {
                Some(mut conditions) => {
                    conditions.all_of.extend(of_path.iter().cloned());
                    rule.condition = match (conditions.all_of.as_slice(), &conditions.any_of) {
                        ([only], any_of) if any_of.is_empty() => Some(only.clone()),
                        _ => None,
                    };
                    for (before, after) in [
                        (&rule.conditions.all_of, &conditions.all_of),
                        (&rule.conditions.any_of, &conditions.all_of),
                        (&rule.conditions.any_of, &conditions.any_of),
                    ] {
                        let gone = before.iter().filter(|c| !after.contains(c));
                        hidden.extend(gone.filter_map(|c| name_of(&c.source)));
                    }
                    rule.conditions = conditions;
                }
                None => rule.sample_count = 0,
            }
            let media = content_type(rule).map(str::to_string);
            let (seeds, known) = (self.seeds, &self.known);
            let body = &rule.response.body;
            if let Some(template) =
                personal::replace_in_body(body, media.as_deref(), seeds, known, &mut replaced)
            {
                rule.response.body = vec![BodyFragment::Template { template }];
            }
            let headers = &mut rule.response.headers;
            headers.retain(|header| !known.is_name_of_somebody(&header.name));
            for header in headers {
                if let Some(value) =
                    personal::replace_in_header(&header.value, seeds, known, &mut replaced)
                {
                    header.value = value;
                }
            }
        }
        suggestion.sub_path = sub_path;
        let fields = replaced.0.into_keys().map(|(field, _)| field);
        let fields: BTreeSet<String> = fields.chain(hidden).collect();
        suggestion.replaced = fields.into_iter().collect();
        if let Suggestion::Conditional { rules } | Suggestion::Rules { rules } =
            &mut suggestion.outcome
        {
            suggestion.merged = merge(rules);
        }
        let beyond = suggestion.operation.is_some() || !suggestion.left_out.is_empty();
        let outcome = std::mem::replace(
            &mut suggestion.outcome,
            Suggestion::Rules { rules: Vec::new() },
        );
        suggestion.outcome = in_form_of_0_5_0(outcome, beyond);
    }
}

/// Cleans the suggestions of a service. When a segment of a path became a parameter, they are put again in the order
/// their rules answer, a literal segment before a parameter of one shape, and that one before a parameter of any value;
/// those of the same route are one.
pub fn clean_all(cleaner: &Cleaner, suggestions: &mut Vec<EndpointSuggestion>) {
    // No rule can ask for an operation without its name.
    suggestions.retain(|suggestion| {
        let mut operation = suggestion.operation.iter();
        !operation.any(|name| Field::Operation(name.clone()).names_somebody(&cleaner.known))
    });
    let mut moved = false;
    for suggestion in suggestions.iter_mut() {
        let before = suggestion.sub_path.clone();
        cleaner.clean(suggestion);
        moved |= suggestion.sub_path != before;
    }
    if !moved {
        return;
    }
    let parameters = |s: &EndpointSuggestion| -> Vec<u8> {
        // What the rules of the route ask of a parameter, the least one of them does: a value (1), a shape (2) or
        // nothing that another route could not have (3).
        let asked = |name: &str| {
            let of = |c: &Condition| match (&c.source, &c.operator) {
                (ConditionSource::PathParam(asked), Operator::Eq(_)) if asked == name => 1,
                (ConditionSource::PathParam(asked), Operator::Regex(_)) if asked == name => 2,
                _ => 3,
            };
            let rules = rules_of(&s.outcome).into_iter();
            let by_rule = rules.map(|rule| {
                let ConditionGroup { all_of, any_of } = &rule.conditions;
                let one_of = any_of.iter().map(of).max();
                all_of.iter().map(of).chain(one_of).min().unwrap_or(3)
            });
            by_rule.max().unwrap_or(3)
        };
        let segments = s.sub_path.split('/').filter(|s| !s.is_empty());
        segments
            .map(|raw| match PatternSegment::read(raw) {
                PatternSegment::Literal(_) => 0,
                PatternSegment::Param(name) => asked(&name),
                _ => 3,
            })
            .collect()
    };
    suggestions.sort_by_cached_key(parameters);
    let mut places: HashMap<_, usize> = HashMap::new();
    let mut joined: Vec<EndpointSuggestion> = Vec::with_capacity(suggestions.len());
    for one in suggestions.drain(..) {
        let place = (
            one.method.clone(),
            one.sub_path.clone(),
            one.operation.clone(),
        );
        match places.get(&place) {
            Some(at) => joined[*at].join(one),
            None => {
                places.insert(place, joined.len());
                joined.push(one);
            }
        }
    }
    // Once for each route, however many paths became it.
    for suggestion in &mut joined {
        if let Suggestion::Rules { rules } = &mut suggestion.outcome {
            suggestion.merged += merge(rules);
        }
        let paths = std::mem::take(&mut suggestion.paths);
        let paths: BTreeSet<String> = paths.into_iter().collect();
        suggestion.paths = paths.into_iter().take(MAX_LISTED_PATHS).collect();
    }
    *suggestions = joined;
}

/// Merges the rules that ask for the same thing, and puts a rule after every one that asks for all it does and more, or
/// for a value where it asks for a shape: it would take their requests. Returns how many answers are lost.
fn merge(rules: &mut Vec<SuggestedRule>) -> usize {
    let mut kept: Vec<SuggestedRule> = Vec::with_capacity(rules.len());
    let mut told: Vec<Option<Told>> = Vec::new();
    let mut lost = 0;
    // A rule that cannot be written has no calls left.
    for rule in rules.drain(..) {
        if rule.sample_count == 0 {
            lost += 1;
            continue;
        }
        let calls = rule.sample_count;
        // Only a rule that asks for no value of its own may be the same as another one.
        let same = (looseness(&rule).1 > 0)
            .then(|| kept.iter().position(|k| k.conditions == rule.conditions));
        match same.flatten() {
            Some(at) => {
                let total = kept[at].sample_count + calls;
                let before = told[at].get_or_insert_with(|| telling_most(&kept[at]));
                let after = telling_most(&rule);
                // The same answer to the same thing is no answer lost.
                lost += usize::from(after != *before);
                if after < *before {
                    *before = after;
                    kept[at] = rule;
                }
                kept[at].sample_count = total;
            }
            None => {
                told.push(None);
                kept.push(rule);
            }
        }
    }
    kept.sort_by_key(looseness);
    *rules = kept;
    lost
}

/// What a rule answers, the one to keep first: the lowest status, then the longest answer.
type Told = (u16, Reverse<usize>, String);

fn telling_most(rule: &SuggestedRule) -> Told {
    let body = rule.response.body.iter().map(|fragment| match fragment {
        BodyFragment::Literal { value } => value.len(),
        BodyFragment::Template { template } => template.len(),
        _ => 0,
    });
    let length = Reverse(body.sum());
    let response = serde_json::to_string(&rule.response).unwrap_or_default();
    (rule.response.status, length, response)
}

/// How little a rule asks for: of how many fields, the most first, then what of them all: a value (0), the shape of one,
/// or its presence. The element of a SOAP operation, which every rule of a suggestion asks for, counts for nothing. A
/// rule that takes all the requests of another one has a greater one, or the same when they ask for the same.
fn looseness(rule: &SuggestedRule) -> (Reverse<usize>, usize) {
    let of = |c: &Condition| match (&c.operator, &c.source) {
        (Operator::Exists, ConditionSource::XPath(path))
            if path
                .strip_prefix("Envelope/Body/")
                .is_some_and(|operation| !operation.contains('/')) =>
        {
            0
        }
        (Operator::Exists, _) => 2,
        (Operator::Regex(_), _) => 1,
        _ => 0,
    };
    let ConditionGroup { all_of, any_of } = &rule.conditions;
    // Several values of one field are one condition.
    let one_of = any_of.iter().map(of).max();
    let fields = all_of.len() + usize::from(one_of.is_some());
    let asked = all_of.iter().map(of).sum::<usize>() + one_of.unwrap_or(0);
    (Reverse(fields), asked)
}

fn content_type(rule: &SuggestedRule) -> Option<&str> {
    let mut headers = rule.response.headers.iter();
    headers
        .find(|h| h.name.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.as_str())
}

/// The name of a field as the panel shows it: the last part of its path.
fn name_of(source: &ConditionSource) -> Option<String> {
    let field = Field::of(source)?;
    field.names().last().map(|name| name.to_string())
}

/// The XML body the fields of one part come from.
fn xml_of<'e>(fields: &[(Field, String)], exchange: &'e ObservedExchange) -> Option<&'e str> {
    let xml = matches!(fields.first(), Some((Field::Xml(_), _)));
    xml.then_some(exchange.request_body.as_str())
}

/// The fields of a request a condition may read, by part.
fn fields_of(exchange: &ObservedExchange) -> [Vec<(Field, String)>; 3] {
    type Named = fn(String) -> Field;
    let all = |field: Named, pairs: &HashMap<String, String>| -> Vec<(Field, String)> {
        pairs
            .iter()
            .map(|(name, value)| (field(name.clone()), value.clone()))
            .collect()
    };
    let mut head = all(Field::PathParam, &exchange.request_path_params);
    head.extend(all(Field::Query, &exchange.request_query_params));
    let body = match exchange.request_body_truncated || !exchange.request_body_utf8 {
        true => Vec::new(),
        false => request_fields(&exchange.request_body).0,
    };
    let body = body
        .into_iter()
        .filter_map(|(source, value)| Some((Field::of(&source)?, value)));
    [
        head,
        body.collect(),
        all(Field::Header, &exchange.request_headers),
    ]
}

#[cfg(test)]
mod tests;
