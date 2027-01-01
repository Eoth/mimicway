//! Reads an OpenAPI 3 or Swagger 2 document into a draft: a service, its rules, and what could not be taken from the
//! document (`POST /api/import/openapi`). Nothing is created and nothing is sent: the interface shows the draft, and
//! creates it by the routes a service made by hand takes, which check names, targets, quotas and rights.
//!
//! - One rule per operation and status. The rules of one operation would all answer the same request: the first
//!   success status answers by default and comes last, each other one waits for the header `Prefer: code=<status>`
//!   (RFC 7240), which clients of OpenAPI mock servers already send.
//! - A path without parameters comes before the path with parameters that would take its requests.
//! - The path of the servers (`/api/v3`) is left out of the rules: the address of the mock takes the place of the
//!   whole address of the server.
//! - The body comes from the example of the response, else from its schema (`sample.rs`).
//!
//! The document is untrusted: what it unfolds to is bounded (`document.rs`), and so is what its rules cost to make
//! (`Limits`).
use crate::engine::template::literal_template;
use crate::i18n::tr;
use crate::models::{
    BodyFragment, Condition, ConditionGroup, ConditionSource, HeaderEntry, MockResponse, Operator,
    Rule, RuleAction, Service, WsdlMode,
};
use crate::server::validation::{
    VALID_METHODS, is_internal_group_code, is_reserved_name, target_names_its_host,
    unrelayed_scheme,
};
use document::{Looks, Node, Target, follow};
use sample::{Budget, Sampler, Spent};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub(in crate::server) mod document;
#[cfg(test)]
mod judge;
pub(in crate::server) mod pattern;
pub(in crate::server) mod sample;
#[cfg(test)]
mod tests;

/// What was read, and what was not.
#[derive(Debug, serde::Serialize)]
pub struct Draft {
    pub service: Service,
    pub skipped: Vec<Skipped>,
    /// How many more were skipped than the list holds.
    pub skipped_more: usize,
}

/// A part of the document that has no rule, or whose rule says less than the document.
#[derive(Debug, serde::Serialize)]
pub struct Skipped {
    /// The operation, as a user reads it in the document: `GET /pets/{id} 404`.
    pub place: String,
    pub reason: String,
}

/// What one document may cost.
struct Limits {
    size: usize,
    rules: usize,
    /// Schemas read, bytes of answers written, and parts of the document looked at, for all of the rules.
    steps: usize,
    bytes: usize,
    looks: usize,
    /// Bytes of the service as the API takes it back to create it.
    service: usize,
}

const LIMITS: Limits = Limits {
    size: document::MAX_SIZE,
    rules: 1000,
    steps: 300_000,
    bytes: 2 * 1024 * 1024,
    looks: 20_000_000,
    // The body of a request, less what an interface may add to the service: a group, another name.
    service: 2 * 1024 * 1024 - 4096,
};
pub(in crate::server) const MAX_SKIPPED: usize = 200;
const MAX_PATH: usize = 1000;
const MAX_SERVICE_NAME: usize = 60;
/// Headers of an answer, types of its content, and named examples, beyond which the others are not looked at.
const MAX_LISTED: usize = 100;
const MAX_MEDIA: usize = 200;
/// Headers that say how a body travels, which the server writes for the one it sends: a value made up would break it.
const NOT_DECLARED: [&str; 7] = [
    "content-length",
    "transfer-encoding",
    "content-encoding",
    "connection",
    "trailer",
    "upgrade",
    "date",
];

pub fn read(text: &str) -> Result<Draft, String> {
    read_within(text, &LIMITS)
}

fn read_within(text: &str, limits: &Limits) -> Result<Draft, String> {
    let root = document::parse(text, limits.size)?;
    let version = ["openapi", "swagger"]
        .iter()
        .find_map(|key| root.get(key))
        .map(|version| match version {
            Node::Number(number) => number.to_string(),
            version => version.text().unwrap_or_default().to_string(),
        });
    let swagger = match version.as_deref() {
        Some(v) if v.starts_with("3.") => false,
        Some(v) if v == "2" || v.starts_with("2.") => true,
        _ => {
            return Err(tr(
                "This is not an OpenAPI 3 or Swagger 2 document: it has no \"openapi\" or \"swagger\" version that Mimicway knows.",
                &[],
            ));
        }
    };
    let looks = Looks::new(limits.looks);
    let mut reader = Reader {
        root: &root,
        looks: &looks,
        swagger,
        limits,
        budget: Budget {
            steps: limits.steps,
            bytes: limits.bytes,
            looks: &looks,
            patterns: HashMap::new(),
            texts: HashMap::new(),
        },
        skipped: Vec::new(),
        skipped_more: 0,
        names: HashSet::new(),
    };
    let rules = reader.rules()?;
    if rules.is_empty() {
        return Err(match reader.skipped.first() {
            Some(first) => tr(
                "This document describes no operation that Mimicway can answer. {0}: {1}",
                &[&first.place, &first.reason],
            ),
            None => tr(
                "This document describes no operation that Mimicway can answer.",
                &[],
            ),
        });
    }
    let service = Service {
        tables: Default::default(),
        collections: Vec::new(),
        name: service_name(
            root.get("info")
                .and_then(|info| info.get("title")?.text())
                .unwrap_or_default(),
        ),
        listen_path: String::new(),
        real_target_url: target(&root, swagger),
        is_mocked: true,
        rewrite_directory_urls: false,
        group_name: None,
        wsdl_mode: WsdlMode::default(),
        fake_data_locale: None,
        clock: None,
        rules,
        automatic: None,
    };
    if serde_json::to_string(&service).map_or(0, |json| json.len()) > limits.service {
        return Err(tr(
            "The service made from this document is too large to be created in one go: split the document before importing it.",
            &[],
        ));
    }
    Ok(Draft {
        service,
        skipped: reader.skipped,
        skipped_more: reader.skipped_more,
    })
}

struct Reader<'a> {
    root: &'a Node,
    looks: &'a Looks,
    swagger: bool,
    limits: &'a Limits,
    budget: Budget<'a>,
    skipped: Vec<Skipped>,
    skipped_more: usize,
    /// The names of the rules, in lower case: a service refuses two names that only differ by it.
    names: HashSet<String>,
}

/// The path of an operation, as a rule matches it.
struct RulePath {
    pattern: String,
    conditions: Vec<Condition>,
    /// As the document writes it, for the name of the rule.
    written: String,
    /// Sorts a path before those that would take its requests: segment by segment, a text (`0`) before a part of a
    /// segment (`1`, `{id}.json`), before a parameter (`2`). Two parameters are the same whatever their names.
    order: String,
}

impl<'a> Reader<'a> {
    fn skip(&mut self, place: &str, reason: String) {
        if self.skipped.len() < MAX_SKIPPED {
            self.skipped.push(Skipped {
                place: place.to_string(),
                reason,
            });
        } else {
            self.skipped_more += 1;
        }
    }

    /// The value a reference leads to; none, and why, when it leads nowhere or outside the document.
    fn followed(&mut self, place: &str, node: &'a Node) -> Option<&'a Node> {
        let reason = match follow(self.root, node, self.looks) {
            Target::Found(node) => return Some(node),
            Target::Outside(address) => sample::outside(address),
            Target::Lost(address) => sample::lost(address),
        };
        self.skip(place, reason);
        None
    }

    fn rules(&mut self) -> Result<Vec<Rule>, String> {
        let root = self.root;
        let mut operations = Vec::new();
        for (path, item) in root.get("paths").into_iter().flat_map(Node::members) {
            if !path.starts_with('/') {
                continue;
            }
            if path.len() > MAX_PATH {
                let start: String = path.chars().take(80).collect();
                self.skip(&format!("{start}…"), tr("This path is too long.", &[]));
                continue;
            }
            let Some(item) = self.followed(path, item) else {
                continue;
            };
            if !self.looks.pay(path.len() + item.len()) {
                return Err(document::too_large());
            }
            let found: Vec<(&str, &Node)> = item
                .members()
                .filter(|(key, _)| METHODS.contains(key))
                .collect();
            if found.is_empty() {
                continue;
            }
            let order: Rc<str> = rule_path(path).order.into();
            operations.extend(
                found
                    .into_iter()
                    .map(|(m, op)| (order.clone(), path, m, op)),
            );
        }
        // An operation without an answer has no rule: many of them end here, before each is read.
        if operations.len() / 4 > self.limits.rules {
            return Err(self.too_many());
        }
        operations.sort_by(|a, b| a.0.cmp(&b.0));
        let mut rules = Vec::new();
        for (_, path, method, operation) in operations {
            let method = method.to_uppercase();
            let place = format!("{method} {path}");
            if !VALID_METHODS.contains(&method.as_str()) {
                self.skip(&place, tr("Mimicway does not answer this method.", &[]));
                continue;
            }
            // Read again for each operation rather than kept: short, and `Condition` is moved into its rule.
            self.operation(&method, &place, &rule_path(path), operation, &mut rules)?;
        }
        if self.looks.spent() {
            return Err(document::too_large());
        }
        Ok(rules)
    }

    fn operation(
        &mut self,
        method: &str,
        place: &str,
        path: &RulePath,
        operation: &'a Node,
        rules: &mut Vec<Rule>,
    ) -> Result<(), String> {
        let described = operation.get("responses").map_or(0, Node::len);
        if !self.looks.pay(1 + 3 * described) {
            return Err(document::too_large());
        }
        let declared: Vec<(&str, &Node)> = operation
            .get("responses")
            .into_iter()
            .flat_map(Node::members)
            .filter(|(key, _)| !key.starts_with("x-"))
            .collect();
        let mut answers: Vec<(u16, &str, &Node)> = Vec::new();
        // A status written out first: a range (`4XX`), then `default`, take the statuses that are left.
        for turn in 0..3 {
            for &(key, response) in &declared {
                let place = || format!("{place} {}", sample::quoted_part(key));
                let digits = key.len() == 3 && key.bytes().all(|b| b.is_ascii_digit());
                let (asked, status) = match (key.parse::<u16>(), key.as_bytes()) {
                    (Ok(status), _) if digits => (0, Some(status)),
                    (_, [first @ b'1'..=b'5', b'X' | b'x', b'X' | b'x']) => {
                        (1, Some(u16::from(first - b'0') * 100))
                    }
                    _ if key == "default" => {
                        let success = answers.iter().any(|(s, ..)| (200..400).contains(s));
                        (2, Some(if success { 500 } else { 200 }))
                    }
                    _ => (0, None),
                };
                if asked != turn {
                    continue;
                }
                match status {
                    Some(status) if answers.iter().any(|(known, ..)| *known == status) => self
                        .skip(
                            &place(),
                            tr("The status {0} has its own answer already.", &[&status]),
                        ),
                    // 1xx announce an answer that follows: a server never ends with one.
                    Some(status) if (200..=599).contains(&status) => {
                        answers.push((status, key, response));
                    }
                    _ => self.skip(
                        &place(),
                        tr("This is not a status Mimicway can answer.", &[]),
                    ),
                }
            }
        }
        answers.sort_by_key(|(status, ..)| *status);
        // A redirection is the success of an operation that describes no other.
        let by_default = answers
            .iter()
            .position(|(status, ..)| (200..400).contains(status))
            .unwrap_or(0);
        if answers.is_empty() {
            self.skip(place, tr("This operation describes no answer.", &[]));
            return Ok(());
        }
        let last = answers.remove(by_default);
        for (status, key, response) in answers.into_iter().chain([last]) {
            if rules.len() >= self.limits.rules {
                return Err(self.too_many());
            }
            let place = format!("{place} {}", sample::quoted_part(key));
            let mut conditions = path.conditions.clone();
            if status != last.0 {
                conditions.push(Condition {
                    source: ConditionSource::Header("Prefer".into()),
                    operator: Operator::Contains(format!("code={status}")),
                });
            }
            let followed = self.followed(&place, response);
            if self.looks.spent() {
                return Err(document::too_large());
            }
            let Some(response) = followed else {
                continue;
            };
            let response = self
                .response(method, &place, status, operation, response)
                .map_err(|spent| spent.message())?;
            rules.push(Rule {
                state: None,
                name: self.rule_name(method, &path.written, status),
                method: method.to_string(),
                sub_path: Some(path.pattern.clone()),
                action: RuleAction::Mock,
                script: None,
                response_mode: None,
                conditions: ConditionGroup {
                    all_of: conditions,
                    any_of: vec![],
                },
                response,
                automatic: None,
                scenarios: Vec::new(),
            });
        }
        Ok(())
    }

    fn too_many(&self) -> String {
        tr(
            "This document describes more than {0} answers: split it before importing it.",
            &[&self.limits.rules],
        )
    }

    fn rule_name(&mut self, method: &str, path: &str, status: u16) -> String {
        let name = format!("{method} {path} {status}");
        let free = (1..)
            .map(|n| match n {
                1 => name.clone(),
                n => format!("{name} ({n})"),
            })
            .find(|name| !self.names.contains(&name.to_lowercase()))
            .unwrap_or_default();
        self.names.insert(free.to_lowercase());
        free
    }

    fn response(
        &mut self,
        method: &str,
        place: &str,
        status: u16,
        operation: &'a Node,
        response: &'a Node,
    ) -> Result<MockResponse, Spent> {
        let (root, looks) = (self.root, self.looks);
        let mut sampler = Sampler::new(root, &mut self.budget);
        let mut notes = Vec::new();
        let mut headers = Vec::new();
        let described = response.get("headers").into_iter().flat_map(Node::members);
        for (name, header) in described.take(MAX_LISTED) {
            // OpenAPI gives the type of the body elsewhere, and leaves this one out; the others belong to the server.
            let name_in =
                |names: &[&str]| names.iter().any(|known| name.eq_ignore_ascii_case(known));
            if name_in(&["content-type"]) || name_in(&NOT_DECLARED) {
                continue;
            }
            sampler.spend(0, name.len())?;
            let Target::Found(header) = follow(root, header, looks) else {
                continue;
            };
            let given = header
                .get("example")
                .or_else(|| first_example(root, header, looks));
            let value = match given {
                Some(Node::Text(text)) => Some(sampler.text_as_given(text)?),
                Some(value @ (Node::Number(_) | Node::Bool(_))) => Some(sampler.literal(value, 0)?),
                // Swagger 2 writes the type of a header beside its name.
                _ => sampler.plain(header.get("schema").unwrap_or(header), Some(name))?,
            };
            let sendable = axum::http::HeaderName::from_bytes(name.as_bytes()).is_ok();
            match value.filter(|value| {
                sendable && axum::http::HeaderValue::from_bytes(value.as_bytes()).is_ok()
            }) {
                Some(value) => headers.push(HeaderEntry {
                    name: name.to_string(),
                    value,
                }),
                None => notes.push(tr(
                    "No value could be made for the header {0}.",
                    &[&sample::quoted_part(name)],
                )),
            }
        }
        let mut body = String::new();
        let empty = method == "HEAD" || matches!(status, 204 | 205 | 304);
        if !empty && let Some(content) = content(root, self.swagger, operation, response, looks) {
            headers.insert(
                0,
                HeaderEntry {
                    name: "Content-Type".into(),
                    value: literal_template(content.media),
                },
            );
            let made = match (content.example, content.schema) {
                // JSON written as a text, a common way to give an example.
                (Some(Node::Text(text)), _) if !content.is_json || is_json_block(text) => {
                    Some(sampler.text_as_given(text)?)
                }
                (Some(example), _) if content.is_json => Some(sampler.literal(example, 0)?),
                (_, Some(schema)) if content.is_json => sampler.json(schema)?,
                (_, Some(schema)) if content.media.starts_with("text/") => {
                    sampler.plain(schema, None)?
                }
                _ => None,
            };
            match made {
                Some(made) => body = made,
                None if content.is_json && content.schema.is_some() => notes.push(tr(
                    "No body could be made from the schema: it is empty in the rule.",
                    &[],
                )),
                None => notes.push(tr(
                    "The document gives no example of this body ({0}): it is empty in the rule.",
                    &[&content.media],
                )),
            }
        }
        let notes: Vec<String> = sampler.notes.drain(..).chain(notes).collect();
        for reason in notes {
            self.skip(place, reason);
        }
        Ok(MockResponse {
            status,
            headers,
            body: match body.is_empty() {
                true => vec![],
                false => vec![BodyFragment::Template { template: body }],
            },
            chaos: None,
            events: None,
            file: None,
            callbacks: Vec::new(),
        })
    }
}

const METHODS: [&str; 8] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

struct Content<'a> {
    media: &'a str,
    is_json: bool,
    example: Option<&'a Node>,
    schema: Option<&'a Node>,
}

/// The content of a response in the type a mock writes best: JSON, else the first one given.
fn content<'a>(
    root: &'a Node,
    swagger: bool,
    operation: &'a Node,
    response: &'a Node,
    looks: &Looks,
) -> Option<Content<'a>> {
    let of = |media: &'a str, example, schema| {
        // Any type at all: JSON, which this reader writes.
        let media = if media.contains('*') {
            "application/json"
        } else {
            media
        };
        Content {
            media,
            is_json: is_json(media),
            example,
            schema,
        }
    };
    if swagger {
        let schema = response.get("schema");
        let examples = response.get("examples");
        let produced = ["produces"]
            .iter()
            .find_map(|key| operation.get(key).or(root.get(key)))
            .map(Node::items)
            .unwrap_or_default()
            .iter()
            .filter_map(Node::text);
        let given: Vec<&str> = examples
            .into_iter()
            .flat_map(Node::members)
            .map(|(media, _)| media)
            .take(MAX_LISTED)
            .collect();
        if schema.is_none() && given.is_empty() {
            return None;
        }
        let media = preferred(given.into_iter().chain(produced)).unwrap_or("application/json");
        return Some(of(media, examples.and_then(|e| e.get(media)), schema));
    }
    let content = response.get("content")?;
    let media = preferred(content.members().map(|(media, _)| media))?;
    let described = content.get(media)?;
    let example = described
        .get("example")
        .or_else(|| first_example(root, described, looks));
    Some(of(media, example, described.get("schema")))
}

fn preferred<'a>(types: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let types: Vec<&str> = types
        .take(MAX_LISTED)
        .filter(|media| {
            media.len() <= MAX_MEDIA
                && axum::http::HeaderValue::from_bytes(media.as_bytes()).is_ok()
        })
        .collect();
    types
        .iter()
        .find(|media| is_json(media))
        .or(types.first())
        .copied()
}

fn is_json(media: &str) -> bool {
    let essence = media.split(';').next().unwrap_or_default().trim();
    let essence = essence.to_ascii_lowercase();
    essence == "application/json" || essence == "text/json" || essence.ends_with("+json")
}

/// The first of the named examples that holds its value (`externalValue` is an address, never followed).
fn first_example<'a>(root: &'a Node, described: &'a Node, looks: &Looks) -> Option<&'a Node> {
    described
        .get("examples")?
        .members()
        .take(MAX_LISTED)
        .find_map(|(_, example)| match follow(root, example, looks) {
            Target::Found(example) => example.get("value"),
            _ => None,
        })
}

fn is_json_block(text: &str) -> bool {
    text.trim_start().starts_with(['{', '['])
        && serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok()
}

/// A path of the document as a rule matches it.
fn rule_path(path: &str) -> RulePath {
    let mut pattern = String::new();
    let mut conditions = Vec::new();
    let mut order = String::new();
    for segment in path.split('/').filter(|segment| !segment.is_empty()) {
        pattern.push('/');
        // Below every character of a path: a segment comes before those it starts.
        order.push('\0');
        let parts = parts(segment);
        match parts.as_slice() {
            [Part::Text(text)] => {
                // Encoded where a rule would read a parameter or a wildcard (`PatternSegment::read`).
                match text.strip_prefix(':') {
                    Some(name) => pattern.push_str(&format!("%3A{name}")),
                    None if *text == "*" => pattern.push_str("%2A"),
                    None => pattern.push_str(text),
                }
                order.push('0');
                order.push_str(text);
            }
            [Part::Parameter(_)] => {
                pattern.push_str(segment);
                order.push('2');
            }
            parts => {
                // A rule takes a whole segment: a condition says the rest of it.
                let name = parts.iter().find_map(|part| match part {
                    Part::Parameter(name) => Some(*name),
                    Part::Text(_) => None,
                });
                let name = name.unwrap_or_default();
                pattern.push_str(&format!("{{{name}}}"));
                let expression: String = parts
                    .iter()
                    .map(|part| match part {
                        Part::Parameter(_) => ".+".to_string(),
                        Part::Text(text) => regex::escape(text),
                    })
                    .collect();
                conditions.push(Condition {
                    source: ConditionSource::PathParam(name.to_string()),
                    operator: Operator::Regex(format!("^{expression}$")),
                });
                order.push('1');
            }
        }
    }
    if pattern.is_empty() {
        pattern.push('/');
    }
    RulePath {
        pattern,
        conditions,
        written: path.to_string(),
        order,
    }
}

#[derive(Debug, PartialEq)]
enum Part<'a> {
    Text(&'a str),
    Parameter(&'a str),
}

/// A segment cut at its parameters: `{name}.json` is a parameter, then a text.
fn parts(segment: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut rest = segment;
    while let Some((before, after)) = rest.split_once('{')
        && let Some((name, after)) = after.split_once('}')
    {
        if !before.is_empty() {
            parts.push(Part::Text(before));
        }
        parts.push(Part::Parameter(name));
        rest = after;
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest));
    }
    parts
}

/// The title as the name of a service: its letters, digits, dashes and underscores.
pub(in crate::server) fn service_name(title: &str) -> String {
    let mut name = String::new();
    for c in title.chars() {
        if name.len() >= MAX_SERVICE_NAME {
            break;
        }
        if c.is_ascii_alphanumeric() || c == '_' {
            name.push(c.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    let name = name.trim_end_matches('-');
    if name.is_empty() || is_reserved_name(name) {
        return "imported-api".to_string();
    }
    // `/api-orders/` would go to Mimicway itself, whose own addresses start like it.
    if is_internal_group_code(name) {
        return format!("imported-{name}");
    }
    name.to_string()
}

/// The address of the real server, for a rule switched to the relay later: empty when the document gives none that
/// Mimicway can reach.
fn target(root: &Node, swagger: bool) -> String {
    let address = if swagger {
        let text = |key| root.get(key).and_then(Node::text);
        let schemes = root.get("schemes").map(Node::items).unwrap_or_default();
        let scheme = match schemes.iter().any(|s| s.text() == Some("http")) {
            true if !schemes.iter().any(|s| s.text() == Some("https")) => "http",
            _ => "https",
        };
        text("host")
            .map(|host| format!("{scheme}://{host}{}", text("basePath").unwrap_or_default()))
    } else {
        let server = root
            .get("servers")
            .and_then(|servers| servers.items().first());
        server.and_then(|server| {
            let mut address = server.get("url")?.text()?.to_string();
            for (name, variable) in server.get("variables").into_iter().flat_map(Node::members) {
                if address.len() > MAX_PATH {
                    return None;
                }
                // YAML reads a port written without quotes as a number.
                let value = match variable.get("default")? {
                    Node::Text(text) => text.clone(),
                    Node::Number(number) => number.to_string(),
                    _ => return None,
                };
                if value.len() > MAX_PATH {
                    return None;
                }
                address = address.replace(&format!("{{{name}}}"), &value);
            }
            Some(address)
        })
    };
    address.map_or_else(String::new, |address| reachable(&address))
}

/// The address as a target Mimicway relays to; empty when it is none.
pub(in crate::server) fn reachable(address: &str) -> String {
    let address = address.trim_end_matches('/');
    let relayed = address.len() <= MAX_PATH
        && !address.contains(['{', '}'])
        && address.contains("://")
        && target_names_its_host(address)
        && unrelayed_scheme(address).is_none();
    if relayed {
        address.to_string()
    } else {
        String::new()
    }
}
