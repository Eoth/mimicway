//! The rules a recording becomes (decision 5). One promise orders the rest: every request recorded gets, from the rules,
//! the last answer it got from the backend. A rule therefore asks for everything its request said, and leaves a field
//! out only when the recording shows that the field changes nothing.
//!
//! The requests of one method and one path (written literally: a recording invents no route) are read together. Their
//! fields are the parameters of the service's listen path, those of the query, and those of the body (a SOAP operation,
//! the texts of an XML body, the values of a JSON one, the fields of a form). Then:
//!
//! | The requests of one path (and SOAP operation)                    | Their rules                                      |
//! |------------------------------------------------------------------|--------------------------------------------------|
//! | one request                                                      | one rule, a condition per field                  |
//! | `min_samples()` distinct requests or more, one answer to all     | one rule, a condition per field they all share:  |
//! |                                                                  | what differs between them changes nothing        |
//! | as many, several answers, and one field whose every value leads  | one rule per answer: the fields they all share,  |
//! | to one answer, each value seen in two requests at least          | and the values of that field that lead to it     |
//! | anything else                                                    | one rule per request, a condition per field      |
//!
//! Two answers are one when their status, their body and their headers are, but for the headers that change on each call
//! (`Entry::answered`). The requests for a WSDL (`?wsdl`) are always written one by one: `add_to` puts their rules first.
//!
//! That is the evidence the suggestions ask for (`suggestion::find_discriminator`), but for the benefit of the doubt they
//! give a value seen once: their user reviews each rule, a recording is saved whole.
//!
//! When the conditions kept (`MAX_CONDITIONS` per rule, the fields that differ first) do not tell apart two requests that
//! got different answers, the headers by which a caller asks for a form of answer are read too, then the body as a whole
//! (`Field::Body`). What still collides gets the last answer, and is counted (`Planned::changed`).
//!
//! A personal value (`personal`, decision 6) is written nowhere: a condition asks for its shape, or for its presence
//! where no shape tells it, a segment of a path that holds one is a parameter, and the answers have it replaced.
//!
//! A field that holds a credential (`secrets`, by its name or its form) is asked to be there, never for its value. A body
//! that holds one is never compared as a whole. Where the fields read do not say all of a body (`unread`), it is asked
//! for as a whole beside them, or counted when it holds a credential (`Planned::partly_asked`).
use super::Entry;
use super::personal::{self, Choices, Held, Kind, Known, Replaced, Seeds};
use super::secrets::{self, Fields, is_secret_text, names_a_secret};
use crate::engine::MatchEngine;
use crate::engine::matcher::{PatternSegment, path_segments};
use crate::models::{
    BodyFragment, Condition, ConditionGroup, ConditionSource, MockResponse, Operator, Rule,
    RuleAction, Service, TablesInReach, WsdlMode,
};
use crate::server::automatic::{MAX_ROUTE_IN_NAME, cut};
use crate::server::suggestion::links::{Covers, OwnAddress, ServiceRef, redirect_response};
use crate::server::suggestion::{is_kept_header, literal_headers, min_samples, request_fields};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// Conditions of one rule at most.
pub const MAX_CONDITIONS: usize = 24;
/// Bytes of request bodies the rules a service already has may read, when a saved recording is compared with them:
/// past them, a request counts as answered by none.
const MAX_COMPARED_BYTES: usize = 256 * 1024 * 1024;

/// A field of a request, in the order its conditions are written.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Field {
    PathParam(String),
    Query(String),
    /// The SOAP operation, by its element.
    Operation(String),
    Xml(String),
    Json(String),
    Form(String),
    Header(String),
    /// The whole body, as text.
    Body,
}

impl Field {
    fn source(&self) -> ConditionSource {
        match self {
            Field::PathParam(name) => ConditionSource::PathParam(name.clone()),
            Field::Query(name) => ConditionSource::QueryParam(name.clone()),
            Field::Operation(name) => ConditionSource::XPath(format!("Envelope/Body/{name}")),
            Field::Xml(path) => ConditionSource::XPath(path.clone()),
            Field::Json(pointer) => ConditionSource::JsonPointer(pointer.clone()),
            Field::Form(name) => ConditionSource::FormField(name.clone()),
            Field::Header(name) => ConditionSource::Header(name.clone()),
            Field::Body => ConditionSource::BodyRaw,
        }
    }

    /// The field a condition reads, a SOAP operation read as any element.
    pub(super) fn of(source: &ConditionSource) -> Option<Self> {
        Some(match source {
            ConditionSource::PathParam(name) => Field::PathParam(name.clone()),
            ConditionSource::QueryParam(name) => Field::Query(name.clone()),
            ConditionSource::XPath(path) => Field::Xml(path.clone()),
            ConditionSource::JsonPointer(pointer) => Field::Json(pointer.clone()),
            ConditionSource::FormField(name) => Field::Form(name.clone()),
            ConditionSource::Header(name) => Field::Header(name.clone()),
            ConditionSource::BodyRaw => return None,
        })
    }

    /// Whether its very name holds a personal value (`{"zed@corp.fr": …}`), which no condition may write.
    pub(super) fn names_somebody(&self, known: &Known) -> bool {
        let is_somebody =
            |name: &str| !personal::names_nobody(name) || known.is_name_of_somebody(name);
        let whole = match self {
            Field::PathParam(name)
            | Field::Query(name)
            | Field::Form(name)
            | Field::Header(name)
            | Field::Xml(name)
            | Field::Operation(name) => Cow::Borrowed(name.as_str()),
            Field::Json(pointer) => {
                let read = |part: &str| part.replace("~1", "/").replace("~0", "~");
                if pointer.split('/').any(|part| is_somebody(&read(part))) {
                    return true;
                }
                Cow::Owned(read(pointer))
            }
            Field::Body => return false,
        };
        // As it is written, then by each of its parts: a password may hold the signs that part a name.
        is_somebody(&whole)
            || whole.split('/').any(is_somebody)
            || self.names().into_iter().any(is_somebody)
    }

    /// The names it is under, by which a credential is recognised.
    pub(super) fn names(&self) -> secrets::Names<'_> {
        match self {
            Field::PathParam(name)
            | Field::Query(name)
            | Field::Form(name)
            | Field::Header(name) => secrets::names(name),
            Field::Json(path) => secrets::names(path),
            Field::Xml(path) => secrets::xml_names(path),
            Field::Operation(_) | Field::Body => Vec::new(),
        }
    }
}

/// What a request says of a field.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Said {
    Value(String),
    /// It is there; its value is a credential, or is said by the others.
    Present,
    /// It is there with a personal value, of a shape that tells it or not.
    Personal(Option<Kind>),
    /// Its very name holds a personal value: no condition may write it.
    Unwritable,
}

impl Said {
    /// What is asked of a segment of a path that holds this, and the name of its parameter.
    pub(super) fn of_segment(held: Held) -> (&'static str, Self) {
        match held {
            Held::Shape(kind) => (kind.word(), Said::Personal(Some(kind))),
            _ => ("value", Said::Personal(None)),
        }
    }

    pub(super) fn operator(&self) -> Operator {
        match self {
            Said::Value(value) => Operator::Eq(value.clone()),
            Said::Present | Said::Unwritable => Operator::Exists,
            Said::Personal(kind) => match kind.and_then(Kind::pattern) {
                Some(pattern) => Operator::Regex(pattern.to_string()),
                None => Operator::Exists,
            },
        }
    }

    /// Whether a condition that asks for this takes a field that says `other`, as the engine will.
    fn accepts(&self, other: &Said) -> bool {
        match (self, other) {
            (Said::Present | Said::Personal(None), _) => true,
            (Said::Personal(Some(kind)), Said::Value(value)) => kind.accepts(value),
            _ => self == other,
        }
    }

    /// It takes other values than one.
    fn is_loose(&self) -> bool {
        !matches!(self, Said::Value(_))
    }
}

/// How much of a request its rule may read.
#[derive(Clone, Copy, PartialEq)]
struct Reading {
    headers: bool,
    whole_body: bool,
}

/// The readings, in the order they are tried.
const READINGS: [Reading; 4] = [
    Reading {
        headers: false,
        whole_body: false,
    },
    Reading {
        headers: true,
        whole_body: false,
    },
    Reading {
        headers: false,
        whole_body: true,
    },
    Reading {
        headers: true,
        whole_body: true,
    },
];

/// A recorded request with its fields.
struct Asked<'a> {
    entry: &'a Entry,
    /// The parameters of the path and of the query.
    head: BTreeMap<Field, Said>,
    body_fields: BTreeMap<Field, Said>,
    headers: BTreeMap<Field, Said>,
    operation: Option<String>,
    /// The body as a whole, when a condition may hold it.
    body: Option<&'a str>,
    /// Whether the fields read say all that the body says (`unread`).
    whole: bool,
    /// The number of its answer among those of its path (`Entry::answered`).
    answer: usize,
}

/// The fields of one part of a request.
pub(super) struct Part {
    pub fields: BTreeMap<Field, Said>,
    /// One of them holds a credential or a personal value.
    holds_secret: bool,
    /// None of them is left out for its name.
    whole: bool,
}

/// Adds to `known` the credentials of the fields of one part of a request, so that none is written where it comes back
/// under a name that says nothing.
pub(super) fn learn_credentials(fields: &[(Field, String)], xml: Option<&str>, known: &mut Known) {
    let part = Fields::of(fields.iter().map(|(f, v)| (f.names(), v.as_str())), xml);
    for (field, value) in fields {
        if part.is_secret(&field.names(), value) {
            known.learn_credential(value);
        }
    }
}

/// The fields of one part of a request, each with its value, or its shape or its presence alone when it holds a
/// credential or a personal value.
pub(super) fn said(
    fields: Vec<(Field, String)>,
    xml: Option<&str>,
    known: &Known,
    replaced: &mut Replaced,
) -> Part {
    let named = fields.iter().map(|(f, value)| (f.names(), value.as_str()));
    let part = Fields::of(named, xml);
    let secret: Vec<bool> = fields
        .iter()
        .map(|(field, value)| part.is_secret(&field.names(), value))
        .collect();
    let asked: Vec<_> = fields
        .iter()
        .map(|(f, value)| (f.names(), value.as_str()))
        .collect();
    let held = personal::held(&asked, known, replaced);
    let personal = held.iter().any(|held| *held != Held::Nothing);
    let any = part.any_paired() || personal || secret.contains(&true);
    let mut said = BTreeMap::new();
    for ((field, value), (secret, held)) in fields.into_iter().zip(secret.into_iter().zip(held)) {
        // A condition reads the first value of a name.
        let named = field.names_somebody(known);
        said.entry(field).or_insert(match held {
            _ if named => Said::Unwritable,
            Held::Name => Said::Unwritable,
            _ if secret => Said::Present,
            Held::Nothing => Said::Value(value),
            Held::Shape(kind) => Said::Personal(Some(kind)),
            Held::Value => Said::Personal(None),
        });
    }
    let fields = said.len();
    said.retain(|_, said| *said != Said::Unwritable);
    Part {
        whole: said.len() == fields,
        fields: said,
        holds_secret: any,
    }
}

/// What is read of the body of a request.
struct BodyFields<'a> {
    text: Option<&'a str>,
    form: bool,
    fields: Vec<(Field, String)>,
    /// The body, when it is the XML these fields come from.
    xml: Option<&'a str>,
    operation: Option<String>,
    /// Whether the fields say all that the body says.
    whole: bool,
}

impl<'a> BodyFields<'a> {
    fn read(entry: &'a Entry) -> Self {
        let text = std::str::from_utf8(&entry.body)
            .ok()
            .filter(|t| !t.is_empty());
        let mut operation = None;
        let form = entry.content_type.as_deref().is_some_and(|value| {
            let media = value.split(';').next().unwrap_or_default().trim();
            media.eq_ignore_ascii_case("application/x-www-form-urlencoded")
        });
        let mut xml = None;
        let whole;
        let mut fields: Vec<(Field, String)> = Vec::new();
        match text {
            Some(text) if form => {
                let pairs = url::form_urlencoded::parse(text.as_bytes());
                fields.extend(
                    pairs.map(|(name, value)| (Field::Form(name.into_owned()), value.into_owned())),
                );
                let names: HashSet<&Field> = fields.iter().map(|(field, _)| field).collect();
                whole = names.len() == fields.len();
            }
            Some(text) => {
                let (mut read, named) = request_fields(text);
                operation = named;
                whole = unread::read_whole(text, &mut read);
                for (source, value) in read {
                    match source {
                        ConditionSource::XPath(path) => {
                            xml = Some(text);
                            fields.push((Field::Xml(path), value));
                        }
                        ConditionSource::JsonPointer(pointer) => {
                            fields.push((Field::Json(pointer), value));
                        }
                        _ => {}
                    }
                }
            }
            None => whole = entry.body.is_empty(),
        }
        Self {
            text,
            form,
            fields,
            xml,
            operation,
            whole,
        }
    }
}

impl<'a> Asked<'a> {
    fn read(
        entry: &'a Entry,
        segments: &[Segment],
        known: &Known,
        replaced: &mut Replaced,
    ) -> Self {
        type Named = fn(String) -> Field;
        let named =
            |field: Named, (name, value): (&String, &String)| (field(name.clone()), value.clone());
        let path = entry.path_params.iter();
        let query = entry.query.iter();
        let head = said(
            path.map(|pair| named(Field::PathParam, pair))
                .chain(query.map(|pair| named(Field::Query, pair)))
                .collect(),
            None,
            known,
            replaced,
        );
        let headers = entry.negotiation.iter();
        let headers = said(
            headers
                .map(|(name, value)| (Field::Header(name.to_string()), value.clone()))
                .collect(),
            None,
            known,
            replaced,
        );
        let BodyFields {
            text,
            form,
            fields,
            xml,
            operation,
            mut whole,
        } = BodyFields::read(entry);
        let mut head_fields = head.fields;
        for segment in segments {
            if let Segment::Held { name, said } = segment {
                head_fields.insert(Field::PathParam(name.clone()), said.clone());
            }
        }
        whole &= head_fields.len() + fields.len() < MAX_CONDITIONS;
        let read = said(fields, xml, known, replaced);
        whole &= head.whole && read.whole;
        // A name that no condition may write is not to be written with the whole body either.
        let (mut body_fields, mut secret) = (read.fields, read.holds_secret || !read.whole);
        let operation = operation.filter(|name| {
            let told = Field::Operation(name.clone()).names_somebody(known);
            whole &= !told;
            secret |= told;
            !told
        });
        if let Some(name) = &operation {
            body_fields.remove(&Field::Xml(format!("Envelope/Body/{name}")));
            body_fields.insert(Field::Operation(name.clone()), Said::Present);
        }
        // Searched too in what was not read as a field: a value too long, a field too deep or past the bound.
        secret |= !form && text.is_some_and(|text| is_secret_text(text) || names_a_secret(text));
        let media = entry.content_type.as_deref();
        secret |= text.is_some_and(|text| personal::may_not_be_asked(text, media, known));
        Self {
            entry,
            head: head_fields,
            body_fields,
            headers: headers.fields,
            operation,
            body: text.filter(|_| !secret),
            whole,
            answer: 0,
        }
    }

    fn parts(&self) -> [&BTreeMap<Field, Said>; 3] {
        [&self.head, &self.body_fields, &self.headers]
    }

    fn fields(&self, reading: Reading) -> BTreeMap<Field, Said> {
        let mut fields = self.head.clone();
        match self.body.filter(|_| reading.whole_body) {
            Some(text) => {
                fields.insert(Field::Body, Said::Value(text.to_string()));
            }
            None => {
                fields.extend(self.body_fields.clone());
                // What the fields do not say is asked for too, or a request never recorded would get this answer.
                if let Some(text) = self.body.filter(|_| !self.whole) {
                    fields.insert(Field::Body, Said::Value(text.to_string()));
                }
            }
        }
        if reading.headers {
            fields.extend(self.headers.clone());
        }
        fields
    }
}

/// A rule in the making: its conditions, one of which may accept several values, the most telling first, so that a
/// request is told apart at the first one.
struct Draft<'a> {
    conditions: Vec<(Field, Vec<Said>)>,
    /// The request whose answer it gives: the last one of its requests.
    latest: &'a Entry,
    /// The number of that answer.
    answer: usize,
}

impl<'a> Draft<'a> {
    fn accepts(&self, fields: &BTreeMap<Field, Said>) -> bool {
        self.conditions.iter().all(|(field, accepted)| {
            fields
                .get(field)
                .is_some_and(|said| accepted.iter().any(|a| a.accepts(said)))
        })
    }

    fn group(&self) -> ConditionGroup {
        let condition = |field: &Field, said: &Said| Condition {
            source: field.source(),
            operator: said.operator(),
        };
        let mut group = ConditionGroup {
            all_of: Vec::new(),
            any_of: Vec::new(),
        };
        // The whole body says all that its fields do.
        let whole = self
            .conditions
            .iter()
            .any(|(field, _)| *field == Field::Body);
        let said_twice =
            |field: &Field| matches!(field, Field::Xml(_) | Field::Json(_) | Field::Form(_));
        for (field, accepted) in &self.conditions {
            if whole && said_twice(field) {
                continue;
            }
            match accepted.as_slice() {
                [one] => group.all_of.push(condition(field, one)),
                several => group
                    .any_of
                    .extend(several.iter().map(|said| condition(field, said))),
            }
        }
        group
    }
}

type Read<'a, 'b> = (&'b Asked<'a>, BTreeMap<Field, Said>);

/// The fields that every request of `requests` says the same way, and every other field.
fn shared<'b>(requests: &'b [Read]) -> (BTreeMap<&'b Field, &'b Said>, BTreeSet<&'b Field>) {
    // From the request with the fewest fields: the work follows the fields of the requests, however many one of them has.
    let mut same: BTreeMap<&Field, &Said> = requests
        .iter()
        .min_by_key(|(_, fields)| fields.len())
        .map(|(_, fields)| fields.iter().collect())
        .unwrap_or_default();
    for (_, fields) in requests {
        same.retain(|field, said| fields.get(field) == Some(said));
    }
    let differing = requests
        .iter()
        .flat_map(|(_, fields)| fields.keys())
        .filter(|field| !same.contains_key(field))
        .collect();
    (same, differing)
}

/// The rules in the order they are tried, found by their first condition: each request is compared with the few that may
/// take it, not with all of them.
struct Tried<'d, 'a> {
    drafts: &'d [Draft<'a>],
    by_first: HashMap<(&'d Field, &'d Said), Vec<usize>>,
    /// The rules without a condition on a value to look up.
    others: Vec<usize>,
}

impl<'d, 'a> Tried<'d, 'a> {
    fn new(drafts: &'d [Draft<'a>]) -> Self {
        let mut tried = Self {
            drafts,
            by_first: HashMap::new(),
            others: Vec::new(),
        };
        for (at, draft) in drafts.iter().enumerate() {
            match draft.conditions.first() {
                Some((field, accepted)) if !accepted.iter().any(Said::is_loose) => {
                    for said in accepted {
                        tried.by_first.entry((field, said)).or_default().push(at);
                    }
                }
                _ => tried.others.push(at),
            }
        }
        tried
    }

    /// The first rule that takes a request.
    fn first(&self, fields: &BTreeMap<Field, Said>) -> Option<usize> {
        let named = fields
            .iter()
            .filter_map(|said| self.by_first.get(&said))
            .chain(std::iter::once(&self.others));
        named
            .filter_map(|candidates| {
                candidates
                    .iter()
                    .copied()
                    .find(|at| self.drafts[*at].accepts(fields))
            })
            .min()
    }
}

/// The one field whose every value leads to one answer, each seen in two requests at least, with its values and the
/// number of the answer each leads to; the one with the fewest values, then the first.
fn deciding_field<'b>(
    requests: &'b [Read],
    differing: &BTreeSet<&'b Field>,
) -> Option<(&'b Field, BTreeMap<&'b Said, usize>)> {
    // Only a field that every request has: looked for among those of the request with the fewest.
    let (_, fewest) = requests.iter().min_by_key(|(_, fields)| fields.len())?;
    fewest
        .keys()
        .filter(|field| differing.contains(field))
        .filter_map(|field| {
            let mut leads_to: BTreeMap<&Said, (usize, usize)> = BTreeMap::new();
            for (asked, fields) in requests {
                let said = fields.get(field).filter(|said| **said != Said::Present)?;
                let (answer, count) = leads_to.entry(said).or_insert((asked.answer, 0));
                if *answer != asked.answer {
                    return None;
                }
                *count += 1;
            }
            let seen_twice = leads_to.values().all(|(_, count)| *count >= 2);
            seen_twice.then(|| {
                let answers = leads_to
                    .into_iter()
                    .map(|(said, (answer, _))| (said, answer));
                (field, answers.collect::<BTreeMap<_, _>>())
            })
        })
        .min_by_key(|(field, leads_to)| (leads_to.len(), *field))
}

/// The rules of the requests of one path and one SOAP operation, or of those for a WSDL (table at the top of this file).
fn drafts_of<'a>(requests: &[Read<'a, '_>]) -> Vec<Draft<'a>> {
    let (same, differing) = shared(requests);
    // What makes a request one for a WSDL is always asked for: `add_to` puts such a rule before every other.
    let is_wsdl =
        |field: &Field| matches!(field, Field::Query(name) if name.eq_ignore_ascii_case("wsdl"));
    // Then the whole body, where the fields do not say all of it.
    let first = |field: &Field| (!is_wsdl(field), *field != Field::Body);
    let shared_conditions = |room: usize| {
        let mut same: Vec<_> = same.iter().collect();
        same.sort_by_key(|(field, _)| first(field));
        same.into_iter()
            .take(room)
            .map(|(field, said)| ((*field).clone(), vec![(*said).clone()]))
    };
    // The last request of each answer.
    let mut latest: BTreeMap<usize, &Entry> = BTreeMap::new();
    for (asked, _) in requests {
        let kept = latest.entry(asked.answer).or_insert(asked.entry);
        if asked.entry.seq > kept.seq {
            *kept = asked.entry;
        }
    }
    let wsdl = requests.iter().any(|(asked, _)| asked.entry.asks_wsdl());
    if !wsdl && requests.len() >= min_samples().max(2) {
        if let (Some((&answer, &entry)), 1) = (latest.first_key_value(), latest.len()) {
            return vec![Draft {
                conditions: shared_conditions(MAX_CONDITIONS).collect(),
                latest: entry,
                answer,
            }];
        }
        if let Some((field, leads_to)) = deciding_field(requests, &differing) {
            let mut values: BTreeMap<usize, Vec<Said>> = BTreeMap::new();
            for (said, answer) in leads_to {
                values.entry(answer).or_default().push(said.clone());
            }
            return values
                .into_iter()
                .map(|(answer, values)| Draft {
                    conditions: std::iter::once((field.clone(), values))
                        .chain(shared_conditions(MAX_CONDITIONS - 1))
                        .collect(),
                    latest: latest[&answer],
                    answer,
                })
                .collect();
        }
    }
    // The fields with the most values first: they tell the most requests apart.
    let mut values: HashMap<&Field, HashSet<&Said>> = HashMap::new();
    for (_, fields) in requests {
        for (field, said) in fields.iter().filter(|(field, _)| !same.contains_key(field)) {
            values.entry(field).or_default().insert(said);
        }
    }
    let mut told_by: Vec<(usize, &Field)> = values
        .into_iter()
        .map(|(field, values)| (values.len(), field))
        .collect();
    told_by.sort_by_key(|(values, field)| (first(field), std::cmp::Reverse(*values), *field));
    let rank: HashMap<&Field, usize> = told_by
        .iter()
        .enumerate()
        .map(|(rank, (_, field))| (*field, rank))
        .collect();
    let mut by_conditions: BTreeMap<Vec<(&Field, &Said)>, &Asked> = BTreeMap::new();
    for (asked, fields) in requests {
        // Room is left for what makes the request one for a WSDL, when they all say it.
        let mut told: Vec<(&Field, &Said)> = fields
            .iter()
            .filter(|(field, _)| rank.contains_key(field))
            .collect();
        told.sort_by_key(|(field, _)| rank[field]);
        told.truncate(MAX_CONDITIONS - 1);
        let kept = by_conditions.entry(told).or_insert(asked);
        if asked.entry.seq > kept.entry.seq {
            *kept = asked;
        }
    }
    by_conditions
        .into_iter()
        .map(|(told, asked)| Draft {
            conditions: {
                let room = MAX_CONDITIONS - told.len();
                told.into_iter()
                    .map(|(field, said)| (field.clone(), vec![said.clone()]))
                    .chain(shared_conditions(room))
                    .collect()
            },
            latest: asked.entry,
            answer: asked.answer,
        })
        .collect()
}

/// The rules of the requests of one method and one path, in the order they are tried, with how many of those requests
/// they answer otherwise than the backend last did.
fn endpoint<'a>(requests: &[Asked<'a>]) -> (Vec<Draft<'a>>, usize) {
    let mut best: Option<(Vec<Draft<'a>>, usize)> = None;
    for reading in READINGS {
        let mut by_operation: BTreeMap<(bool, Option<&str>), Vec<Read>> = BTreeMap::new();
        for asked in requests {
            by_operation
                .entry((asked.entry.asks_wsdl(), asked.operation.as_deref()))
                .or_default()
                .push((asked, asked.fields(reading)));
        }
        // The requests that name an operation first: a rule of the others may ask for nothing they lack.
        let mut drafts: Vec<Draft> = by_operation
            .values()
            .rev()
            .flat_map(|group| drafts_of(group))
            .collect();
        // A rule that asks for more comes first: what it asks for in addition is what tells its requests from those of
        // the rule that would take them.
        // Among those that ask for as much, one that takes any value of a field comes last, after one that takes a shape.
        drafts.sort_by_key(|draft| {
            let said = draft.conditions.iter().flat_map(|(_, said)| said);
            let loose = said.map(|said| match said {
                Said::Personal(None) => MAX_CONDITIONS,
                Said::Personal(Some(_)) => 1,
                _ => 0,
            });
            (
                std::cmp::Reverse(draft.conditions.len()),
                loose.sum::<usize>(),
            )
        });
        let tried = Tried::new(&drafts);
        let wrong = by_operation
            .values()
            .flatten()
            .filter(|(asked, fields)| {
                tried
                    .first(fields)
                    .is_none_or(|at| drafts[at].answer != asked.answer)
            })
            .count();
        if best.as_ref().is_none_or(|(_, fewest)| wrong < *fewest) {
            best = Some((drafts, wrong));
        }
        if wrong == 0 {
            break;
        }
    }
    best.unwrap_or_default()
}

/// The requests of one path, each with the number of its answer.
fn read_path<'a>(
    entries: &[&'a Arc<Entry>],
    segments: &[Segment],
    known: &Known,
    replaced: &mut Replaced,
) -> Vec<Asked<'a>> {
    let mut numbers: HashMap<_, usize> = HashMap::new();
    let mut requests = Vec::with_capacity(entries.len());
    for entry in entries {
        let next = numbers.len();
        let mut asked = Asked::read(entry, segments, known, replaced);
        asked.answer = *numbers.entry(entry.answered()).or_insert(next);
        requests.push(asked);
    }
    // A field that holds a credential in one request is read by its presence in all of them: a condition on the value
    // it has in another one could take the request whose value is not told.
    let secret: HashSet<Field> = requests
        .iter()
        .flat_map(Asked::parts)
        .flatten()
        .filter(|(_, said)| **said == Said::Present)
        .map(|(field, _)| field.clone())
        .collect();
    if !secret.is_empty() {
        for asked in &mut requests {
            for part in [&mut asked.head, &mut asked.body_fields, &mut asked.headers] {
                let held = part.iter_mut().filter(|(field, _)| secret.contains(field));
                held.for_each(|(_, said)| *said = Said::Present);
            }
        }
    }
    requests
}

/// A rule a recording would add, with the requests it answers.
#[derive(Debug, Clone)]
pub struct RecordedRule {
    pub rule: Rule,
    /// Calls recorded that it answers.
    pub calls: usize,
    /// Bytes of its answer's body.
    pub size: usize,
    /// The services of Mimicway its answer sends the application to, instead of the backends they stand in front of.
    pub redirected_to: Vec<ServiceRef>,
    /// It answers a request for a WSDL.
    wsdl: bool,
    entries: Vec<Arc<Entry>>,
}

/// What a recording would become.
#[derive(Debug, Default)]
pub struct Planned {
    pub rules: Vec<RecordedRule>,
    /// Distinct requests that no rule tells from another one that got another answer: they get the last one.
    pub changed: usize,
    /// Distinct requests that say something their rule does not ask for: beside a credential, a body is not compared as
    /// a whole, and what its fields leave out is lost.
    pub partly_asked: usize,
    /// The fields whose values are replaced.
    pub replaced: Replaced,
}

/// A segment of a recorded path, as its rule reads it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Segment {
    Literal(String),
    /// It holds a personal value or a credential: a parameter of this name, with its condition.
    Held {
        name: String,
        said: Said,
    },
}

/// The parameter a segment of a path becomes when it holds a personal value or a credential, and what is asked of it.
/// Its name joins those `taken`.
pub(super) fn held_segment(
    segment: &str,
    known: &Known,
    taken: &mut HashSet<String>,
    replaced: &mut Replaced,
) -> Option<(String, Said)> {
    let (held, kind) = personal::in_segment(segment, known)?;
    let field = (personal::IN_A_PATH.to_string(), kind);
    *replaced.0.entry(field).or_default() += 1;
    let (base, said) = Said::of_segment(held);
    let mut name = base.to_string();
    let mut number = 1;
    while !taken.insert(name.clone()) {
        number += 1;
        name = format!("{base}{number}");
    }
    Some((name, said))
}

/// The segments of the path an entry asked for.
fn segments_of(entry: &Entry, known: &Known, replaced: &mut Replaced) -> Vec<Segment> {
    let mut taken: HashSet<String> = entry.path_params.keys().cloned().collect();
    path_segments(&entry.sub_path)
        .into_iter()
        .map(
            |segment| match held_segment(&segment, known, &mut taken, replaced) {
                Some((name, said)) => Segment::Held { name, said },
                None => Segment::Literal(segment),
            },
        )
        .collect()
}

/// The path of an entry as the sub-path of a rule: what the matcher would read as a parameter or as a wildcard is
/// encoded.
fn sub_path_of(path: &str, segments: &[Segment]) -> String {
    let written: Vec<String> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .zip(segments)
        .map(|(raw, segment)| match segment {
            Segment::Held { name, .. } => format!("{{{name}}}"),
            Segment::Literal(_) => match PatternSegment::read(raw) {
                PatternSegment::Literal(_) => raw.to_string(),
                _ => raw
                    .replace('{', "%7B")
                    .replace('}', "%7D")
                    .replace(':', "%3A")
                    .replace('*', "%2A"),
            },
        })
        .collect();
    format!("/{}", written.join("/"))
}

/// The personal values and the credentials that the answers and the requests of a recording hold, for those that come
/// back elsewhere in it under a name that says nothing.
fn known_in(entries: &[Arc<Entry>], choices: &Choices) -> Known {
    let (nothing, mut known) = (Known::with(choices), Known::with(choices));
    for entry in entries {
        known.learn_body(&entry.answer, entry.answer_type(), &nothing);
        for (_, value) in entry
            .headers
            .iter()
            .filter(|(name, _)| is_kept_header(name))
        {
            known.learn_header(value, &nothing);
        }
        if let Ok(body) = std::str::from_utf8(&entry.body) {
            known.learn_body(body, entry.content_type.as_deref(), &nothing);
        }
        let body = BodyFields::read(entry);
        learn_credentials(&body.fields, body.xml, &mut known);
        let head = entry.path_params.iter().chain(&entry.query);
        let head: Vec<(Field, String)> = head
            .map(|(name, value)| (Field::Query(name.clone()), value.clone()))
            .collect();
        learn_credentials(&head, None, &mut known);
        let head: Vec<_> = head.iter().map(|(f, v)| (f.names(), v.as_str())).collect();
        known.learn_asked(&head, &nothing);
    }
    known
}

/// The rules `entries` become, `calls_of` the calls each one stands for, their answers sent to the services of Mimicway
/// that reach the addresses they name, as those of a suggestion are, and the personal values they hold replaced.
pub fn plan(
    entries: &[Arc<Entry>],
    calls_of: &[usize],
    covers: &Covers,
    seeds: &Seeds,
    choices: &Choices,
) -> Planned {
    let known = known_in(entries, choices);
    let mut planned = Planned::default();
    let calls_of: HashMap<u64, usize> = entries
        .iter()
        .zip(calls_of)
        .map(|(entry, calls)| (entry.seq, *calls))
        .collect();
    let mut by_path: BTreeMap<(Vec<Segment>, &str), Vec<&Arc<Entry>>> = BTreeMap::new();
    for entry in entries {
        by_path
            .entry((
                segments_of(entry, &known, &mut planned.replaced),
                &entry.method,
            ))
            .or_default()
            .push(entry);
    }
    // A path with a parameter comes after those written literally, which it could take; of any value, last.
    let mut by_path: Vec<_> = by_path.into_iter().collect();
    by_path.sort_by_key(|((segments, _), _)| {
        let count = |of: &dyn Fn(&Said) -> bool| {
            let held = segments
                .iter()
                .filter(|s| matches!(s, Segment::Held { said, .. } if of(said)));
            held.count()
        };
        (
            count(&|said| *said == Said::Personal(None)),
            count(&|_| true),
        )
    });
    for ((segments, method), entries) in by_path {
        let asked = read_path(&entries, &segments, &known, &mut planned.replaced);
        let (drafts, changed) = endpoint(&asked);
        planned.changed += changed;
        let partly = asked.iter().filter(|a| !a.whole && a.body.is_none());
        planned.partly_asked += partly.count();
        let sub_path = sub_path_of(&entries[0].sub_path, &segments);
        let replaced = &mut planned.replaced;
        let mut rules: Vec<RecordedRule> = drafts
            .iter()
            .map(|draft| {
                let mut response = MockResponse {
                    status: draft.latest.status,
                    headers: literal_headers(draft.latest.headers.iter().map(|(k, v)| (k, v))),
                    body: vec![BodyFragment::Literal {
                        value: draft.latest.answer.clone(),
                    }],
                    chaos: None,
                    events: None,
                    file: None,
                    callbacks: Vec::new(),
                };
                let headers = &mut response.headers;
                headers.retain(|header| !known.is_name_of_somebody(&header.name));
                let own = draft.latest.own.as_ref();
                let own = own.and_then(|(host, https)| OwnAddress::of(host, *https));
                let redirected_to = redirect_response(&mut response, covers, own.as_ref());
                let media = draft.latest.answer_type();
                if let Some(template) =
                    personal::replace_in_body(&response.body, media, seeds, &known, replaced)
                {
                    response.body = vec![BodyFragment::Template { template }];
                }
                for header in &mut response.headers {
                    if let Some(value) =
                        personal::replace_in_header(&header.value, seeds, &known, replaced)
                    {
                        header.value = value;
                    }
                }
                RecordedRule {
                    rule: Rule {
                        state: None,
                        // As the validation of a service reads it: trimmed.
                        name: cut(&format!("{method} {sub_path}"), MAX_ROUTE_IN_NAME)
                            .trim()
                            .to_string(),
                        method: method.to_string(),
                        sub_path: Some(sub_path.clone()),
                        action: RuleAction::Mock,
                        script: None,
                        response_mode: None,
                        conditions: draft.group(),
                        response,
                        automatic: None,
                        scenarios: Vec::new(),
                    },
                    calls: 0,
                    size: draft.latest.answer.len(),
                    redirected_to: redirected_to.into_iter().collect(),
                    wsdl: draft.latest.asks_wsdl(),
                    entries: Vec::new(),
                }
            })
            .collect();
        // Each request with the rule that answers it: read whatever the rules may read of it.
        let tried = Tried::new(&drafts);
        for (asked, entry) in asked.iter().zip(&entries) {
            let mut fields = asked.fields(READINGS[1]);
            if let Some(text) = asked.body {
                fields.insert(Field::Body, Said::Value(text.to_string()));
            }
            if let Some(at) = tried.first(&fields) {
                rules[at].calls += calls_of.get(&entry.seq).copied().unwrap_or_default();
                rules[at].entries.push(Arc::clone(entry));
            }
        }
        // A rule every request of which an earlier one answers would never answer.
        rules.retain(|rule| !rule.entries.is_empty());
        planned.rules.extend(rules);
    }
    planned
}

/// What saving a recording did to its service.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Saved {
    pub rules_added: usize,
    pub rules_removed: usize,
    /// Rules of the recording left out: a rule the service already had answers all their requests.
    pub rules_covered: usize,
    /// The service now answers with its rules.
    pub mocked: bool,
    /// Calls relayed while the rules were being written, which none of them stands for.
    pub calls_missed: usize,
}

/// The rules of `service` that stay before those of a recording: up to the first one that relays. After it, the
/// requests it takes would still go to the backend that the recording stands for.
fn kept_first(service: &Service) -> usize {
    let relays = |rule: &Rule| rule.action == RuleAction::Proxy;
    let first = service.rules.iter().position(relays);
    first.unwrap_or(service.rules.len())
}

/// The rules of `planned` that would answer in `service` beside the rules it has: those with a request that none of the
/// rules before them (`kept_first`) answers. A service that relays the requests for its WSDL has no rule for them,
/// whatever its rules say.
pub fn uncovered<'p>(
    service: &Service,
    tables: &TablesInReach,
    planned: &'p Planned,
) -> Vec<&'p RecordedRule> {
    let mut left = MAX_COMPARED_BYTES;
    // A rule that answers in one state of the service leaves the others to the recording.
    let before = service.rules[..kept_first(service)].iter();
    let before: Vec<&Rule> = before.filter(|rule| rule.only_in().is_none()).collect();
    let mut answered = |entry: &Entry| {
        let cost = (entry.body.len() + entry.sub_path.len()) * before.len();
        if cost > left {
            return false;
        }
        left -= cost;
        let mut request = entry.request();
        request.tables = tables.clone();
        let answers = |rule: &&Rule| MatchEngine::matches_in_some_state(rule, &request).is_some();
        before.iter().any(answers)
    };
    let relayed_wsdl = service.wsdl_mode != WsdlMode::Mock;
    planned
        .rules
        .iter()
        .filter(|recorded| {
            (recorded.wsdl && relayed_wsdl) || !recorded.entries.iter().all(|entry| answered(entry))
        })
        .collect()
}

/// Adds to `service` the rules of a recording, each under a name of its own: after its own rules that do not relay, or
/// instead of all of them (`replace`). A recorded WSDL is answered by its rule from then on: the service stops asking
/// the backend for it, and that rule comes first, since those of the service never saw such a request.
pub fn add_to(service: &mut Service, recorded: &[RecordedRule], replace: bool) -> Saved {
    let mut saved = Saved {
        rules_added: recorded.len(),
        ..Saved::default()
    };
    if replace {
        saved.rules_removed = service.rules.len();
        service.rules.clear();
    }
    let mut taken: HashSet<String> = service
        .rules
        .iter()
        .map(|rule| rule.name.trim().to_lowercase())
        .collect();
    let mut next: HashMap<String, usize> = HashMap::new();
    let (mut first, mut added) = (Vec::new(), Vec::new());
    for recorded in recorded {
        let mut rule = recorded.rule.clone();
        let base = rule.name.clone();
        while !taken.insert(rule.name.to_lowercase()) {
            let number = next.entry(base.to_lowercase()).or_insert(1);
            *number += 1;
            rule.name = format!("{base} #{number}");
        }
        match recorded.wsdl && service.wsdl_mode != WsdlMode::Mock {
            true => first.push(rule),
            false => added.push(rule),
        }
    }
    if !first.is_empty() {
        service.wsdl_mode = WsdlMode::Mock;
    }
    let at = kept_first(service);
    service.rules.splice(at..at, added);
    service.rules.splice(..0, first);
    saved
}

mod unread;

#[cfg(test)]
mod tests;
