//! The files of an import as rules of the service they describe, so that a client that loads its WSDL from the service
//! when it starts (`?wsdl`) starts from the mock alone.
//!
//! - `?wsdl` gives the file that describes the service, `?wsdl=<file>` and `?xsd=<file>` the others.
//! - Each file is given as it was written, but for the addresses: those of the service become the mock's own, as the
//!   client reached it (`{{self_url}}`), and those of the files of the import become the ones above. The address of a
//!   file that is not in the import, or that several of its files may answer, stays: a remark names it.
//! - The XML declaration is left out: the text is sent in UTF-8, whatever the encoding it was read from.
use super::xml::{Element, Link, LinkTo, WSDL, XSD};
use super::{config_size, last_part, percent_decoded};
use crate::engine::template::literal_template;
use crate::models::{
    BodyFragment, Condition, ConditionGroup, ConditionSource, HeaderEntry, MockResponse, Operator,
    ResponseEditorMode, Rule, RuleAction,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// A name longer than this is replaced by a number in the addresses.
const MAX_KEY: usize = 200;
/// The addresses rewritten in one import: each grows with the path of the request.
const MAX_LINKS: usize = 1000;
/// What the rules may take in the configuration, which holds 2 MiB by default for all the services.
const MAX_SIZE: usize = 512 * 1024;

pub(super) struct Source<'a> {
    pub(super) name: &'a str,
    pub(super) text: &'a str,
    pub(super) root: &'a Element,
    pub(super) links: &'a [Link],
}

struct Served<'a> {
    source: &'a Source<'a>,
    /// `wsdl` or `xsd`.
    parameter: &'static str,
    /// None for the file that describes the service.
    key: Option<String>,
}

impl<'a> Served<'a> {
    fn target(&self) -> &'a str {
        let root = self.source.root;
        root.get("targetNamespace").unwrap_or_default()
    }

    fn query(&self) -> String {
        match &self.key {
            Some(key) => format!("?{}={}", self.parameter, percent_encoded(key)),
            None => format!("?{}", self.parameter),
        }
    }
}

/// The rules, and the addresses that several files may answer. None when they would take too much.
pub(super) fn rules(sources: &[Source]) -> Option<(Vec<Rule>, Vec<String>)> {
    let served = served(sources);
    // The first of two files with one name, as the reading of the import does, but for the namespace that is asked.
    let mut by_name: HashMap<&str, usize> = HashMap::new();
    let mut by_both: HashMap<(&str, &str), usize> = HashMap::new();
    // The first files of each namespace: enough to tell whether one alone, besides the file that asks, holds it.
    let mut by_namespace: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (at, file) in served.iter().enumerate() {
        // A text pasted without a name is what no address leads to.
        if !file.source.name.is_empty() {
            by_name.entry(file.source.name).or_insert(at);
            let both = (file.source.name, file.target());
            by_both.entry(both).or_insert(at);
        }
        let known = by_namespace.entry((file.parameter, file.target()));
        let known = known.or_default();
        if known.len() < 3 {
            known.push(at);
        }
    }
    let queries: Vec<String> = served.iter().map(Served::query).collect();
    let unclear = RefCell::new(Vec::new());
    let linked = |from: usize, link: &Link| {
        let LinkTo::File {
            parameter,
            location,
            namespace,
        } = &link.to
        else {
            return Some("");
        };
        let namespace = namespace.as_deref().unwrap_or_default();
        let named = |name: &str| {
            let both = by_both.get(&(name, namespace));
            both.or_else(|| by_name.get(name)).copied()
        };
        let found = named(&last_part(location))
            .or_else(|| named(&asked(location, parameter)?))
            .or_else(|| {
                // What a service calls its files (`?xsd=2`) is not what they are saved as.
                let known = by_namespace.get(&(*parameter, namespace))?;
                let mut others = known.iter().copied().filter(|&at| at != from);
                let first = others.next()?;
                if others.next().is_some() {
                    unclear.borrow_mut().push(location.clone());
                    return None;
                }
                Some(first)
            });
        found.map(|at| queries[at].as_str())
    };
    if sources
        .iter()
        .map(|source| source.links.len())
        .sum::<usize>()
        > MAX_LINKS
    {
        return None;
    }
    let mut left = MAX_SIZE;
    let mut rules = Vec::new();
    for (at, file) in served.iter().enumerate() {
        let template = rewritten(file.source, |link| linked(at, link), left)?;
        let rule = rule(file, template);
        left = left.checked_sub(config_size(&rule))?;
        rules.push(rule);
    }
    // A question about one file is asked before the one any of them answers.
    rules.sort_by_key(|rule| rule.conditions.all_of.is_empty());
    Some((rules, unclear.into_inner()))
}

/// The file an address asks a service for: `2.xsd` for `http://host/orders?xsd=2.xsd`.
fn asked<'a>(location: &'a str, parameter: &str) -> Option<std::borrow::Cow<'a, str>> {
    let (_, query) = location.split_once('?')?;
    let mut parts = query.split('&').filter_map(|part| part.split_once('='));
    let (_, name) = parts.find(|(key, _)| key.eq_ignore_ascii_case(parameter))?;
    Some(percent_decoded(name.trim()))
}

fn served<'a>(sources: &'a [Source<'a>]) -> Vec<Served<'a>> {
    let offers = |source: &Source| {
        let mut services = source.root.all(WSDL, "service");
        services.any(|service| service.all(WSDL, "port").next().is_some())
    };
    let described = |source: &&Source| source.root.is(WSDL, "definitions");
    let main = sources
        .iter()
        .position(|source| described(&source) && offers(source))
        .or_else(|| sources.iter().position(|source| described(&source)));
    // The names of two rules differ by more than their case.
    let mut keys: HashSet<String> = HashSet::new();
    let mut served = Vec::new();
    for (at, source) in sources.iter().enumerate() {
        let parameter = match source.root {
            root if root.is(WSDL, "definitions") => "wsdl",
            root if root.is(XSD, "schema") => "xsd",
            _ => continue,
        };
        let key = (Some(at) != main).then(|| {
            let name = Some(source.name.trim().to_string());
            let numbers = (at + 1..).map(|n| n.to_string());
            name.into_iter()
                .chain(numbers)
                .find(|key| {
                    let free = !keys.contains(&key.to_lowercase());
                    free && !key.is_empty() && key.len() <= MAX_KEY
                })
                .unwrap_or_default()
        });
        keys.extend(key.as_ref().map(|key| key.to_lowercase()));
        served.push(Served {
            source,
            parameter,
            key,
        });
    }
    served
}

/// The text of a file as a template, with the addresses `linked` gives; none past `size` bytes.
fn rewritten<'q>(
    source: &Source,
    linked: impl Fn(&Link) -> Option<&'q str>,
    size: usize,
) -> Option<String> {
    let text = source.text;
    let mut from = text.len() - without_declaration(text).len();
    let mut out = String::new();
    for link in source.links {
        let Some(query) = linked(link) else { continue };
        out.push_str(&literal_template(text.get(from..link.value.start)?));
        out.push_str("{{self_url | xml_attr}}");
        out.push_str(query);
        from = link.value.end;
        if out.len() > size {
            return None;
        }
    }
    out.push_str(&literal_template(text.get(from..)?));
    Some(out)
}

fn without_declaration(text: &str) -> &str {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let declared = text.strip_prefix("<?xml").filter(|rest| {
        // Not `<?xml-stylesheet`.
        rest.starts_with(|c: char| c.is_ascii_whitespace())
    });
    declared
        .and_then(|rest| rest.split_once("?>"))
        .map_or(text, |(_, rest)| rest.trim_start())
}

fn rule(file: &Served, template: String) -> Rule {
    let asks = |parameter: &str, operator| Condition {
        source: ConditionSource::QueryParam(parameter.into()),
        operator,
    };
    let conditions = match &file.key {
        Some(key) => ConditionGroup {
            all_of: vec![asks(file.parameter, Operator::Eq(key.clone()))],
            any_of: vec![],
        },
        None => ConditionGroup {
            all_of: vec![],
            any_of: vec![
                asks("wsdl", Operator::Exists),
                asks("WSDL", Operator::Exists),
            ],
        },
    };
    Rule {
        state: None,
        name: match &file.key {
            Some(key) => format!("?{}={key}", file.parameter),
            None => "?wsdl".to_string(),
        },
        method: "GET".to_string(),
        sub_path: None,
        action: RuleAction::Mock,
        script: None,
        // As a text: the other editors would write the XML in their own way.
        response_mode: Some(ResponseEditorMode::Advanced),
        conditions,
        response: MockResponse {
            status: 200,
            headers: vec![HeaderEntry {
                name: "Content-Type".into(),
                value: "text/xml; charset=utf-8".into(),
            }],
            body: vec![BodyFragment::Template { template }],
            chaos: None,
            events: None,
            file: None,
            callbacks: Vec::new(),
        },
        automatic: None,
        scenarios: Vec::new(),
    }
}

pub(super) fn percent_encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
