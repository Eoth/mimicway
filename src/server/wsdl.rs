//! Reads a WSDL 1.1 and the files it imports into the draft an API description gives (`openapi.rs`,
//! `POST /api/import/wsdl`): a service, its rules, and what could not be taken. Nothing is created and nothing is sent:
//! a file the WSDL imports is read when the user gives it in the same import, and is named to them otherwise.
//!
//! - One rule per operation of each SOAP binding. It waits for the element that opens the body of the request, and in
//!   SOAP 1.1 for the `SOAPAction` of the operation, with or without the quotes the specification asks around it.
//! - SOAP 1.2 has no such header: its rules wait for its media type, and come before those of SOAP 1.1, which the same
//!   body would trigger when an operation has no action. The action it may carry is asked only where two operations
//!   start with the same element.
//! - The rules match whatever the path: the address of the mock takes the place of the address of the service.
//! - The envelope comes from the schemas (`wsdl/sample.rs`). An operation that answers nothing gets a 202.
//!
//! - An error an operation declares (`wsdl:fault`) is answered to a request with the header `Prefer: fault=<name>`.
//! - The files themselves are rules as well (`wsdl/serve.rs`): `?wsdl` is answered without the real service.
//! - What a service may hold goes to the operations first, then to the files, then to the faults.
//!
//! The files are untrusted: what they hold is bounded (`wsdl/xml.rs`), and so is what their rules cost to make.
use crate::i18n::tr;
use crate::models::{
    BodyFragment, Condition, ConditionGroup, ConditionSource, HeaderEntry, MockResponse, Operator,
    Rule, RuleAction, Service, WsdlMode,
};
use crate::server::openapi::document::{Looks, too_large};
use crate::server::openapi::sample::quoted_part;
use crate::server::openapi::{Draft, MAX_SKIPPED, Skipped, reachable, service_name};
use sample::{Budget, Declared, Item, Name, Part, Schema, Writer, lost, named, no_header, type_of};
use serve::percent_encoded;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use xml::{Element, Names, Ns, SOAP11, SOAP12, WSDL, XSD};

mod sample;
mod serve;
mod simple;
#[cfg(test)]
mod tests;
mod xml;

/// One of the files of an import.
#[derive(Debug, serde::Deserialize)]
pub struct File {
    /// What the files that import it call it: only what follows the last `/` counts.
    #[serde(default)]
    pub name: String,
    pub text: String,
}

struct Limits {
    size: usize,
    files: usize,
    rules: usize,
    /// Elements written or left out, bytes of envelopes, and parts of the files looked at, for all of the rules.
    steps: usize,
    bytes: usize,
    looks: usize,
    /// Bytes of the service as the API takes it back to create it.
    service: usize,
}

const LIMITS: Limits = Limits {
    size: xml::MAX_SIZE,
    files: 200,
    rules: 1000,
    steps: 300_000,
    bytes: 2 * 1024 * 1024,
    looks: 20_000_000,
    service: 2 * 1024 * 1024 - 4096,
};
const MAX_ACTION: usize = 1000;
/// What the rules of the faults may take in the configuration (`serve::MAX_SIZE` for those of the files).
const MAX_FAULTS_SIZE: usize = 256 * 1024;
/// Schemas that include one another without a namespace, before the last one is given up.
const MAX_INCLUDED: usize = 10;
/// The namespaces that include one schema without having one of its own: it is declared again in each.
const MAX_ADOPTED: usize = 100;
/// What the schemas declare, more than the files of an import can hold unless many adopt the same: about 60 bytes each.
const MAX_DECLARED: usize = 200_000;

pub fn read(files: &[File]) -> Result<Draft, String> {
    read_within(files, &LIMITS)
}

fn read_within(files: &[File], limits: &Limits) -> Result<Draft, String> {
    if files.len() > limits.files {
        return Err(tr("An import holds {0} files at most.", &[&limits.files]));
    }
    let looks = Looks::new(limits.looks);
    let mut names = Names::new();
    let mut left = limits.size;
    let mut trees = Vec::new();
    let mut links = Vec::new();
    for file in files {
        let mut found = Vec::new();
        let tree = xml::parse(&file.text, &mut names, &mut left, &looks, &mut found).map_err(
            |reason| match files.len() {
                1 => reason,
                _ => format!("{}: {reason}", quoted_part(&file.name)),
            },
        )?;
        trees.push((last_part(&file.name), tree));
        links.push(found);
    }
    if !trees.iter().any(|(_, tree)| tree.is(WSDL, "definitions")) {
        let newer = trees.iter().any(|(_, t)| t.is(xml::WSDL2, "description"));
        return Err(match newer {
            true => tr("This is a WSDL 2.0 document: Mimicway reads WSDL 1.1.", &[]),
            false => tr("This is not a WSDL 1.1 document.", &[]),
        });
    }
    let sources: Vec<serve::Source> = files
        .iter()
        .zip(&trees)
        .zip(&links)
        .map(|((file, (name, root)), links)| serve::Source {
            name,
            text: &file.text,
            root,
            links,
        })
        .collect();
    let files = Files::new(&trees, &mut names, &looks)?;
    let declared = files.declared(&names, &looks)?;
    let service = Reader {
        names: &names,
        looks: &looks,
        limits,
        declared: &declared,
        budget: Budget {
            steps: limits.steps,
            bytes: limits.bytes,
            looks: &looks,
            patterns: HashMap::new(),
            values: HashMap::new(),
        },
        skipped: Vec::new(),
        skipped_more: 0,
        rule_names: HashSet::new(),
        faults_left: limits.rules,
        faults_lost: 0,
        faults: Vec::new(),
    }
    .read(&files);
    if looks.spent() {
        return Err(too_large());
    }
    let (mut draft, faults, unread) = service?;
    let Some(left) = limits.service.checked_sub(json_size(&draft.service)) else {
        return Err(tr(
            "The service made from this document is too large to be created in one go: split the document before importing it.",
            &[],
        ));
    };
    complete(&mut draft, faults, unread, &sources, left, limits.rules);
    Ok(draft)
}

/// Bytes of a part of the service in the request that creates it, the comma after it included.
fn json_size(part: &impl serde::Serialize) -> usize {
    serde_json::to_string(part).map_or(usize::MAX, |json| json.len() + 1)
}

/// Bytes of a rule in the configuration: a text is written there line by line, each after the indent of its rule.
fn config_size(rule: &Rule) -> usize {
    let written = yaml_serde::to_string(rule);
    written.map_or(usize::MAX, |yaml| yaml.len() + 8 * yaml.lines().count())
}

/// Adds what a service can do without: the files of the import, then the faults, each before the rule of its operation,
/// which takes the same requests. `unread`: how many more faults the import declares.
fn complete(
    draft: &mut Draft,
    faults: Vec<Fault>,
    unread: usize,
    sources: &[serve::Source],
    mut left: usize,
    most: usize,
) {
    let mut names: HashSet<String> = HashSet::new();
    for rule in draft
        .service
        .rules
        .iter()
        .chain(faults.iter().map(|f| &f.rule))
    {
        names.insert(rule.name.to_lowercase());
    }
    let mut say = |place: String, reason| draft.skipped.push(Skipped { place, reason });
    let mut rest = None;
    let served = serve::rules(sources).filter(|(served, _)| {
        rest = left.checked_sub(served.iter().map(json_size).sum());
        rest.is_some() && draft.service.rules.len() + served.len() <= most
    });
    let mut files = Vec::new();
    match served.filter(|(served, _)| !served.is_empty()) {
        Some((served, unclear)) => {
            draft.service.wsdl_mode = WsdlMode::Mock;
            left = rest.unwrap_or_default();
            for location in unclear.iter().take(10) {
                let reason = tr(
                    "Several files of this import may be this one: a client that loads the WSDL from the mock finds this address as it is written.",
                    &[],
                );
                say(quoted_part(location), reason);
            }
            for mut rule in served {
                rule.name = free_name(&rule.name, &mut names);
                files.push(rule);
            }
        }
        None => say(
            "?wsdl".to_string(),
            tr(
                "The service would be too large with the document itself: only the real service can give it.",
                &[],
            ),
        ),
    }
    // A group holds as many rules as an import may give: the faults leave room for others.
    let mut room = (most / 2).saturating_sub(draft.service.rules.len() + files.len());
    let mut size = MAX_FAULTS_SIZE;
    let mut kept: Vec<Vec<Rule>> = Vec::new();
    let mut lost = Vec::new();
    kept.resize_with(draft.service.rules.len(), Vec::new);
    for Fault { before, rule } in faults {
        let after = left.checked_sub(json_size(&rule));
        let after = after.zip(size.checked_sub(config_size(&rule)));
        match after.filter(|_| room > 0) {
            Some(after) => {
                (left, size) = after;
                room -= 1;
                kept[before].push(rule);
            }
            None => lost.push(rule.name),
        }
    }
    if lost.len() + unread > 0 {
        let reason = tr(
            "The service would be too large with a rule for every fault: {0} of them have none.",
            &[&(lost.len() + unread)],
        );
        say(lost.into_iter().next().unwrap_or_default(), reason);
    }
    let rules = std::mem::take(&mut draft.service.rules);
    let with_faults = rules.into_iter().zip(kept);
    draft.service.rules = with_faults
        .flat_map(|(rule, faults)| faults.into_iter().chain([rule]))
        .chain(files)
        .collect();
}

/// This name, or the first one with a number that no rule has, whatever its case: `names` holds them in lower case.
fn free_name(name: &str, names: &mut HashSet<String>) -> String {
    let free = (1..)
        .map(|n| match n {
            1 => name.to_string(),
            n => format!("{name} ({n})"),
        })
        .find(|name| !names.contains(&name.to_lowercase()))
        .unwrap_or_default();
    names.insert(free.to_lowercase());
    free
}

/// The name of a file at the end of an address: what follows the last `/`, its `%20` read as the space it stands for.
fn last_part(address: &str) -> Cow<'_, str> {
    let last = address.trim().rsplit(['/', '\\']).next();
    percent_decoded(last.unwrap_or(address))
}

fn percent_decoded(text: &str) -> Cow<'_, str> {
    if !text.contains('%') {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes.get(at + 1..at + 3);
        let hex = hex.filter(|hex| hex.iter().all(u8::is_ascii_hexdigit));
        let code = hex.and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match code.filter(|_| bytes[at] == b'%') {
            Some(code) => out.push(code),
            None => out.push(bytes[at]),
        }
        at += if bytes[at] == b'%' && code.is_some() {
            3
        } else {
            1
        };
    }
    String::from_utf8(out).map_or(Cow::Borrowed(text), Cow::Owned)
}

/// The schemas and the definitions of an import, wherever its files hold them.
struct Files<'a> {
    names: Vec<&'a str>,
    definitions: Vec<(Ns, &'a Element)>,
    schemas: Vec<(Schema, &'a Element)>,
}

impl<'a> Files<'a> {
    fn new(
        trees: &'a [(Cow<'a, str>, Element)],
        names: &mut Names,
        looks: &Looks,
    ) -> Result<Self, String> {
        let mut definitions = Vec::new();
        // Each schema, and the name of its file when it is the whole of it.
        let mut roots: Vec<(Option<&str>, &Element)> = Vec::new();
        for (name, tree) in trees {
            if tree.is(XSD, "schema") {
                roots.push((Some(name.as_ref()), tree));
            }
            if tree.is(WSDL, "definitions") {
                let target = names.intern(tree.get("targetNamespace").unwrap_or_default());
                definitions.push((target, tree));
                let types = tree.all(WSDL, "types");
                roots.extend(types.flat_map(|t| t.all(XSD, "schema")).map(|s| (None, s)));
            }
        }
        let mut targets: Vec<Vec<Ns>> = roots
            .iter()
            .map(|(_, schema)| {
                let own = schema.get("targetNamespace");
                own.map(|own| names.intern(own)).into_iter().collect()
            })
            .collect();
        let own: Vec<bool> = targets.iter().map(|own| !own.is_empty()).collect();
        // A schema without a namespace takes the one of each schema that includes it.
        for _ in 0..MAX_INCLUDED {
            let mut changed = false;
            for (at, (_, schema)) in roots.iter().enumerate() {
                for location in schema.children.iter().filter_map(included) {
                    for (other, (file, _)) in roots.iter().enumerate() {
                        if !looks.pay(1) {
                            return Err(too_large());
                        }
                        if own[other] || *file != Some(location.as_ref()) {
                            continue;
                        }
                        looks.pay(targets[at].len());
                        for target in targets[at].clone() {
                            if targets[other].len() >= MAX_ADOPTED {
                                return Err(too_large());
                            }
                            if !targets[other].contains(&target) {
                                targets[other].push(target);
                                changed = true;
                            }
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut schemas = Vec::new();
        for (((_, schema), targets), own) in roots.iter().zip(targets).zip(own) {
            let qualified = |key| schema.get(key) == Some("qualified");
            let read = |target, adopted| Schema {
                target,
                adopted,
                qualified_elements: qualified("elementFormDefault"),
                qualified_attributes: qualified("attributeFormDefault"),
            };
            if targets.is_empty() {
                schemas.push((read(xml::NONE, false), *schema));
            }
            schemas.extend(targets.iter().map(|&target| (read(target, !own), *schema)));
        }
        Ok(Self {
            names: trees.iter().map(|(name, _)| name.as_ref()).collect(),
            definitions,
            schemas,
        })
    }

    fn declared(&self, names: &Names, looks: &Looks) -> Result<Declared<'a>, String> {
        let mut declared = Declared::default();
        let mut count = 0;
        for (schema, _) in &self.schemas {
            declared.schemas.push(Schema { ..*schema });
        }
        for (at, (schema, root)) in self.schemas.iter().enumerate() {
            for node in &root.children {
                if !looks.pay(1 + node.children.len()) {
                    return Err(too_large());
                }
                let part = Part { node, schema: at };
                let redefined = node.name == "redefine";
                let nodes = if redefined { &node.children[..] } else { &[] };
                for node in nodes.iter().chain((!redefined).then_some(node)) {
                    let Some(name) = node.get("name").filter(|name| xml::is_name(name)) else {
                        continue;
                    };
                    let key = (schema.target, name);
                    let part = Part { node, ..part };
                    let table = match node.name.as_str() {
                        "element" => &mut declared.elements,
                        "complexType" | "simpleType" => &mut declared.types,
                        "group" => &mut declared.groups,
                        "attribute" => &mut declared.attributes,
                        "attributeGroup" => &mut declared.attribute_groups,
                        _ => continue,
                    };
                    // The same schema given twice says the same thing; what `redefine` says again is not read
                    // (`Reader::imports` tells it).
                    if redefined || table.contains_key(&key) {
                        continue;
                    }
                    count += 1;
                    if count > MAX_DECLARED {
                        return Err(too_large());
                    }
                    table.insert(key, part);
                    let base = match node.name.as_str() {
                        "element" => {
                            let heads = named(names, &declared, looks, part, "substitutionGroup");
                            heads.map(|head| (true, head))
                        }
                        "complexType" => node
                            .child(&["complexContent", "simpleContent"], looks)
                            .and_then(|content| content.child(&["extension", "restriction"], looks))
                            .and_then(|node| {
                                named(names, &declared, looks, Part { node, ..part }, "base")
                            })
                            .map(|base| (false, base)),
                        _ => None,
                    };
                    if let Some((replaces, base)) = base {
                        let table = if replaces {
                            &mut declared.substitutes
                        } else {
                            &mut declared.derived
                        };
                        table.entry(base).or_default().push(key);
                    }
                }
            }
        }
        Ok(declared)
    }
}

/// The name of the file a schema includes, in its own namespace.
fn included(child: &Element) -> Option<Cow<'_, str>> {
    let includes = child.ns == XSD && matches!(child.name.as_str(), "include" | "redefine");
    includes
        .then(|| child.get("schemaLocation"))
        .flatten()
        .map(last_part)
}

/// What an operation of a binding asks and answers.
struct Operation<'a> {
    place: String,
    /// The namespace of its binding's SOAP version.
    soap: Ns,
    action: &'a str,
    /// The element that opens the body of the request, when there is one, and its namespace.
    opens: Option<Name<'a>>,
    /// Whether what opens it could not be read: its action alone tells its requests.
    blind: bool,
    /// None for an operation that answers nothing.
    answer: Option<Answer<'a>>,
    /// The faults it declares: their names, and the element that details each.
    faults: Vec<(&'a str, Part<'a>)>,
    target: Ns,
}

/// The rule of a fault, and the index of the rule of its operation.
struct Fault {
    before: usize,
    rule: Rule,
}

struct Answer<'a> {
    headers: Vec<Part<'a>>,
    body: Vec<Item<'a>>,
}

struct Reader<'a> {
    names: &'a Names,
    looks: &'a Looks,
    limits: &'a Limits,
    declared: &'a Declared<'a>,
    budget: Budget<'a>,
    skipped: Vec<Skipped>,
    skipped_more: usize,
    /// In lower case: a service refuses two names that only differ by it.
    rule_names: HashSet<String>,
    /// How many faults may still be read: the bindings of a port type each read its own again.
    faults_left: usize,
    faults_lost: usize,
    faults: Vec<Fault>,
}

/// The parts of WSDL that bindings name.
#[derive(Default)]
struct Named<'a> {
    messages: HashMap<Name<'a>, &'a Element>,
    port_types: HashMap<Name<'a>, &'a Element>,
    bindings: HashMap<Name<'a>, &'a Element>,
    /// The operations of the port types read so far, by name.
    operations: HashMap<Name<'a>, Rc<HashMap<&'a str, Vec<&'a Element>>>>,
}

impl<'a> Reader<'a> {
    fn skip(&mut self, place: &str, reason: String) {
        if self.skipped.len() < MAX_SKIPPED {
            self.skipped.push(Skipped {
                place: quoted_part(place),
                reason,
            });
        } else {
            self.skipped_more += 1;
        }
    }

    fn resolved(&self, at: &'a Element, attribute: &str) -> Option<Name<'a>> {
        self.names.resolve(at, at.get(attribute)?, self.looks)
    }

    fn read(mut self, files: &Files<'a>) -> Result<(Draft, Vec<Fault>, usize), String> {
        self.imports(files);
        let mut named = Named::default();
        for &(target, root) in &files.definitions {
            for node in root.children.iter().filter(|node| node.ns == WSDL) {
                let table = match node.name.as_str() {
                    "message" => &mut named.messages,
                    "portType" => &mut named.port_types,
                    "binding" => &mut named.bindings,
                    _ => continue,
                };
                if let Some(name) = node.get("name") {
                    table.entry((target, name)).or_insert(node);
                }
            }
        }
        // The bindings the services offer, each once, with the address of the first one that uses SOAP.
        let mut bindings: Vec<Name> = Vec::new();
        let mut seen = HashSet::new();
        let mut called = None;
        let mut address = None;
        let services = files
            .definitions
            .iter()
            .flat_map(|(_, root)| root.all(WSDL, "service"));
        for service in services {
            for port in service.all(WSDL, "port") {
                let Some(binding) = self.resolved(port, "binding") else {
                    let place = port.get("name").unwrap_or_default();
                    self.skip(place, lost(port.get("binding").unwrap_or_default()));
                    continue;
                };
                if seen.insert(binding) {
                    bindings.push(binding);
                }
                let soap = |c: &&Element| matches!(c.ns, SOAP11 | SOAP12) && c.name == "address";
                if address.is_none()
                    && let Some(node) = port.children.iter().find(soap)
                {
                    address = Some(node.get("location").unwrap_or_default());
                    called = service.get("name");
                }
            }
        }
        // A service whose bindings are all elsewhere says nothing of those that are here.
        let offered = bindings.iter().any(|b| named.bindings.contains_key(b));
        let all = files.definitions.iter().flat_map(|(target, root)| {
            root.all(WSDL, "binding")
                .filter_map(|binding| Some((*target, binding.get("name")?)))
        });
        for name in all {
            if !offered {
                bindings.push(name);
            } else if !seen.contains(&name) {
                self.skip(
                    name.1,
                    tr("No service offers this binding: it has no rule.", &[]),
                );
            }
        }
        let mut operations = Vec::new();
        for name in bindings {
            match named.bindings.get(&name) {
                Some(binding) => self.binding(name, binding, &mut named, &mut operations)?,
                None => self.skip(
                    name.1,
                    tr("This binding is in no file of this import.", &[]),
                ),
            }
        }
        // See the top of the file: SOAP 1.2 first, then what asks for more before what asks for less.
        operations.sort_by_key(|o| (o.soap != SOAP12, o.opens.is_none(), o.action.is_empty()));
        let rules = self.rules(operations)?;
        if rules.is_empty() {
            return Err(match self.skipped.first() {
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
        let title = called.or_else(|| files.definitions.iter().find_map(|(_, d)| d.get("name")));
        let draft = Draft {
            service: Service {
                tables: Default::default(),
                collections: Vec::new(),
                name: service_name(title.unwrap_or_default()),
                listen_path: String::new(),
                real_target_url: reachable(address.unwrap_or_default()),
                is_mocked: true,
                // What the form calls a SOAP service.
                rewrite_directory_urls: true,
                group_name: None,
                wsdl_mode: WsdlMode::default(),
                fake_data_locale: None,
                clock: None,
                rules,
                automatic: None,
            },
            skipped: self.skipped,
            skipped_more: self.skipped_more,
        };
        Ok((draft, self.faults, self.faults_lost))
    }

    /// Names the files that are asked for and were not given.
    fn imports(&mut self, files: &Files<'a>) {
        let mut told = HashSet::new();
        let roots = files.definitions.iter().map(|(_, root)| *root);
        let mut read: HashSet<*const Element> = HashSet::new();
        for root in roots.chain(files.schemas.iter().map(|(_, root)| *root)) {
            // A schema that several others adopt is there once for each.
            if !read.insert(root) {
                continue;
            }
            for node in &root.children {
                let asks = matches!(
                    (node.ns, node.name.as_str()),
                    (WSDL, "import") | (XSD, "import" | "include" | "redefine")
                );
                if !asks {
                    continue;
                }
                let location = node.get("location").or_else(|| node.get("schemaLocation"));
                if node.name == "redefine" {
                    self.skip(
                        location.unwrap_or_default(),
                        tr(
                            "What a schema redefines is not read: its first definition is.",
                            &[],
                        ),
                    );
                }
                let asked = node.get("namespace").unwrap_or_default();
                let ns = self.names.uris.get_index_of(asked);
                if !self
                    .looks
                    .pay(files.schemas.len() + files.definitions.len() + files.names.len())
                {
                    return;
                }
                // By another file than the one that asks: a WSDL often imports a part of its own namespace.
                let defined = |ns: Ns| {
                    let mut definitions = files.definitions.iter();
                    definitions.any(|(target, at)| *target == ns && !std::ptr::eq(*at, root))
                };
                let described = |ns: Ns| {
                    let mut schemas = files.schemas.iter();
                    schemas.any(|(schema, at)| schema.target == ns && !std::ptr::eq(*at, root))
                };
                let address = location.unwrap_or_default().to_ascii_lowercase();
                let known = |ns: Ns| match node.name.as_str() {
                    // A schema of the same namespace does not stand for the WSDL that is asked for.
                    "import" if node.ns == WSDL => {
                        defined(ns) || (!address.contains("wsdl") && described(ns))
                    }
                    "import" => (ns != xml::NONE && ns <= xml::XSI) || described(ns),
                    // What a service calls its files (`?xsd=2`) is not what they are saved as.
                    _ => {
                        address.contains('?')
                            && root.get("targetNamespace").is_some_and(|own| {
                                self.names.uris.get_index_of(own).is_some_and(described)
                            })
                    }
                };
                let given = location.is_some_and(|l| files.names.contains(&last_part(l).as_ref()))
                    || ns.is_some_and(known);
                let place = location.unwrap_or(asked);
                if !given && told.insert(place) {
                    self.skip(
                        place,
                        tr(
                            "This file is not in the import: choose it together with the one that asks for it.",
                            &[],
                        ),
                    );
                }
            }
        }
    }

    fn binding(
        &mut self,
        name: Name<'a>,
        binding: &'a Element,
        named: &mut Named<'a>,
        operations: &mut Vec<Operation<'a>>,
    ) -> Result<(), String> {
        let soap = |c: &&Element| matches!(c.ns, SOAP11 | SOAP12) && c.name == "binding";
        let Some(described) = binding.children.iter().find(soap) else {
            self.skip(name.1, tr("This binding does not use SOAP.", &[]));
            return Ok(());
        };
        let soap = described.ns;
        let port_type = self.resolved(binding, "type");
        let Some((called, port_type)) =
            port_type.and_then(|name| Some((name, *named.port_types.get(&name)?)))
        else {
            self.skip(
                name.1,
                tr(
                    "The operations of this binding are in no file of this import.",
                    &[],
                ),
            );
            return Ok(());
        };
        // Once for all the bindings of a port type.
        let of_port_type = named.operations.entry(called).or_insert_with(|| {
            let mut by_name: HashMap<&str, Vec<&Element>> = HashMap::new();
            for operation in port_type.all(WSDL, "operation") {
                let name = operation.get("name").unwrap_or_default();
                by_name.entry(name).or_default().push(operation);
            }
            Rc::new(by_name)
        });
        let described_as = Rc::clone(of_port_type);
        for operation in binding.all(WSDL, "operation") {
            let Some(called) = operation.get("name") else {
                continue;
            };
            let place = match soap {
                SOAP12 => format!("{} (SOAP 1.2)", quoted_part(called)),
                _ => quoted_part(called),
            };
            if operations.len() >= self.limits.rules {
                return Err(self.too_many());
            }
            // Two operations of one name differ by the name of their input.
            let side = |of: &'a Element, side| of.all(WSDL, side).next();
            let input = side(operation, "input");
            let same = |other: &&&'a Element| {
                let asked = input.and_then(|input| input.get("name"));
                asked.is_some() && side(other, "input").and_then(|i| i.get("name")) == asked
            };
            let of_name = described_as.get(called).map_or(&[][..], Vec::as_slice);
            let inside: usize = of_name.iter().map(|other| 1 + other.children.len()).sum();
            if !self.looks.pay(1 + inside) {
                return Err(too_large());
            }
            let Some(asked) = of_name.iter().find(same).or(of_name.first()) else {
                self.skip(
                    &place,
                    tr(
                        "This operation is not in the port type of its binding.",
                        &[],
                    ),
                );
                continue;
            };
            let details = operation.all(soap, "operation").next();
            let detail = |key| details.and_then(|details| details.get(key));
            let style = detail("style").or(described.get("style"));
            let rpc = style == Some("rpc");
            if rpc && !xml::is_name(called) {
                self.skip(
                    &place,
                    tr("The name of this operation is no name of an element.", &[]),
                );
                continue;
            }
            let action = detail("soapAction").unwrap_or_default();
            if action.len() > MAX_ACTION {
                self.skip(&place, tr("The action of this operation is too long.", &[]));
                continue;
            }
            let mut unknown = None;
            let opens = if rpc {
                let body = input.and_then(|input| soap_part(input, soap, "body", 0));
                let ns = body.and_then(|body| body.get("namespace"));
                let ns = ns.and_then(|ns| self.names.uris.get_index_of(ns));
                Some((ns.unwrap_or(xml::NONE), called))
            } else {
                let message = side(asked, "input");
                let parts = message.map(|message| self.parts(message, input, soap, named));
                let parts = parts.unwrap_or_default();
                let mut elements = parts
                    .iter()
                    .filter_map(|part| self.resolved(part, "element"));
                let opens = elements.find(|(_, name)| xml::is_name(name));
                unknown = message.filter(|_| opens.is_none()).and_then(|message| {
                    match (self.message(message, named), parts.first()) {
                        (None, _) => Some(lost(message.get("message").unwrap_or_default())),
                        (_, Some(part)) => Some(match part.get("element") {
                            Some(element) => lost(element),
                            None => odd_part(part),
                        }),
                        // An empty body, which is what the operation asks.
                        (_, None) => None,
                    }
                });
                opens
            };
            let blind = unknown.is_some();
            if let Some(reason) = unknown {
                self.skip(&place, reason);
                // Nothing would tell its requests from those of any other operation.
                if action.is_empty() {
                    self.skip(
                        &place,
                        tr(
                            "Nothing says how to know its requests: it has no rule.",
                            &[],
                        ),
                    );
                    continue;
                }
            }
            let faults = self.faults_of(&place, asked, named);
            let output = side(operation, "output");
            let answer = side(asked, "output")
                .map(|message| self.answer(&place, message, output, soap, rpc, called, named));
            operations.push(Operation {
                place,
                soap,
                action,
                opens,
                blind,
                answer,
                faults,
                target: name.0,
            });
        }
        Ok(())
    }

    /// The faults an operation declares, once each, with the element of the one part their message has.
    fn faults_of(
        &mut self,
        place: &str,
        operation: &'a Element,
        named: &Named<'a>,
    ) -> Vec<(&'a str, Part<'a>)> {
        let mut found: Vec<(&str, Part)> = Vec::new();
        let mut known = HashSet::new();
        let mut without = Vec::new();
        for fault in operation.all(WSDL, "fault") {
            let name = fault.get("name").unwrap_or_default();
            if !self.looks.pay(1) || !known.insert(name) {
                continue;
            }
            let message = self.message(fault, named);
            let part = message.and_then(|message| message.all(WSDL, "part").next());
            let element = part.and_then(|part| self.resolved(part, "element"));
            let element = element.and_then(|name| self.declared.elements.get(&name));
            match element.filter(|_| xml::is_name(name)) {
                Some(&element) if self.faults_left > 0 => {
                    self.faults_left -= 1;
                    found.push((name, element));
                }
                Some(_) => self.faults_lost += 1,
                None => without.push(name),
            }
        }
        if !without.is_empty() {
            without.truncate(10);
            let names: Vec<String> = without.into_iter().map(quoted_part).collect();
            let reason = tr("Its faults have no rule: {0}.", &[&names.join(", ")]);
            self.skip(place, reason);
        }
        found
    }

    /// The message an operation or a header names.
    fn message(&self, at: &'a Element, named: &Named<'a>) -> Option<&'a Element> {
        let name = self.resolved(at, "message")?;
        named.messages.get(&name).copied()
    }

    /// The parts of a message that go into the body, as the binding (`bound`) says: all of them when it names none, but
    /// those it sends as headers.
    fn parts(
        &self,
        message: &'a Element,
        bound: Option<&'a Element>,
        soap: Ns,
        named: &Named<'a>,
    ) -> Vec<&'a Element> {
        let name = self.resolved(message, "message");
        let Some(message) = self.message(message, named) else {
            return Vec::new();
        };
        let body = bound.and_then(|bound| soap_part(bound, soap, "body", 0));
        let listed = body.and_then(|body| body.get("parts"));
        let sent_apart = |part: &Element| {
            bound
                .into_iter()
                .flat_map(|b| b.all(soap, "header"))
                .any(|header| {
                    self.resolved(header, "message") == name
                        && header.get("part") == part.get("name")
                })
        };
        let headers = bound.map_or(0, |bound| bound.children.len());
        self.looks
            .pay(message.children.len() * (1 + headers + listed.map_or(0, str::len)));
        if self.looks.spent() {
            return Vec::new();
        }
        message
            .all(WSDL, "part")
            .filter(|part| match (listed, part.get("name")) {
                (Some(listed), Some(name)) => listed.split_whitespace().any(|l| l == name),
                _ => !sent_apart(part),
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn answer(
        &mut self,
        place: &str,
        message: &'a Element,
        bound: Option<&'a Element>,
        soap: Ns,
        rpc: bool,
        called: &str,
        named: &Named<'a>,
    ) -> Answer<'a> {
        let nowhere = usize::MAX;
        let body = bound.and_then(|bound| soap_part(bound, soap, "body", 0));
        if body.and_then(|body| body.get("use")) == Some("encoded") {
            self.skip(
                place,
                tr(
                    "This operation uses the SOAP encoding: its envelope is written without the type of each value.",
                    &[],
                ),
            );
        }
        let parts = self.parts(message, bound, soap, named);
        let mut answer = Answer {
            headers: Vec::new(),
            body: Vec::new(),
        };
        let mut missing = Vec::new();
        let mut odd = Vec::new();
        if self.message(message, named).is_none() {
            missing.push(message.get("message").unwrap_or_default());
            answer.body.push(Item::Missing);
        }
        for header in bound
            .into_iter()
            .flat_map(|bound| bound.all(soap, "header"))
        {
            let part = self.message(header, named).and_then(|message| {
                self.looks.pay(message.children.len());
                let mut parts = message.all(WSDL, "part");
                parts.find(|part| part.get("name") == header.get("part"))
            });
            let element = part.and_then(|part| self.resolved(part, "element"));
            match element.and_then(|name| self.declared.elements.get(&name)) {
                Some(&element) => answer.headers.push(element),
                None => {
                    let called = header.get("part").or(header.get("message"));
                    self.skip(place, no_header(called.unwrap_or_default()));
                }
            }
        }
        if rpc {
            let mut inside = Vec::new();
            for part in parts {
                if part.get("type").is_none() {
                    odd.push(part);
                    continue;
                }
                let of = Part {
                    node: part,
                    schema: nowhere,
                };
                let name = part.get("name").filter(|name| xml::is_name(name));
                let of = type_of(self.names, self.declared, self.looks, of, "type");
                match (name, of) {
                    (Some(name), Some(of)) => inside.push((name, of)),
                    _ => {
                        missing.push(part.get("type").unwrap_or_default());
                        answer.body.push(Item::Missing);
                    }
                }
            }
            let ns = body
                .and_then(|body| body.get("namespace"))
                .unwrap_or_default();
            answer.body.push(Item::Call {
                name: format!("{called}Response"),
                ns: self.names.uris.get_index_of(ns).unwrap_or(xml::NONE),
                parts: inside,
            });
        } else {
            for part in parts {
                if part.get("element").is_none() {
                    odd.push(part);
                    continue;
                }
                let element = self.resolved(part, "element");
                match element.and_then(|name| self.declared.elements.get(&name)) {
                    Some(&element) => answer.body.push(Item::Element(element)),
                    None => {
                        missing.push(part.get("element").unwrap_or_default());
                        answer.body.push(Item::Missing);
                    }
                }
            }
        }
        for name in missing {
            self.skip(place, lost(name));
        }
        for part in odd {
            answer.body.push(Item::Missing);
            self.skip(place, odd_part(part));
        }
        answer
    }

    fn rules(&mut self, operations: Vec<Operation<'a>>) -> Result<Vec<Rule>, String> {
        let mut starts: HashMap<(Ns, Option<&str>), usize> = HashMap::new();
        for operation in &operations {
            let opens = operation.opens.map(|(_, name)| name);
            *starts.entry((operation.soap, opens)).or_default() += 1;
        }
        let mut asked: HashMap<(Ns, Option<&str>, &str), Option<Name>> = HashMap::new();
        let mut rules = Vec::new();
        let mut made = Vec::new();
        for operation in operations {
            let opens = operation.opens.map(|(_, name)| name);
            if let Some(other) = asked.get(&(operation.soap, opens, operation.action)) {
                let reason = if *other == operation.opens {
                    tr("Another operation answers the same request already.", &[])
                } else {
                    tr(
                        "Its requests start like those of another operation, but for the namespace, which a condition does not see: it has no rule.",
                        &[],
                    )
                };
                self.skip(&operation.place, reason);
                continue;
            }
            asked.insert((operation.soap, opens, operation.action), operation.opens);
            let shared = operation.blind || starts[&(operation.soap, opens)] > 1;
            let conditions = conditions(&operation, shared);
            let name = self.rule_name(&operation.place);
            let envelope = envelope_of(operation.soap);
            let answers = operation.answer.is_some();
            let body = match &operation.answer {
                Some(answer) => {
                    let writer = Writer::new(
                        self.names,
                        self.declared,
                        &mut self.budget,
                        operation.target,
                    );
                    let (body, notes) = writer
                        .envelope(envelope, &answer.headers, &answer.body)
                        .map_err(|spent| spent.message())?;
                    let missing = body.is_none().then(|| {
                        tr(
                            "No envelope could be made from the schema: the body is empty in the rule.",
                            &[],
                        )
                    });
                    for reason in notes.into_iter().chain(missing) {
                        self.skip(&operation.place, reason);
                    }
                    body
                }
                None => None,
            };
            // An operation without an answer is only told that its message arrived.
            let status = if answers { 200 } else { 202 };
            let soap = answers.then_some(operation.soap);
            rules.push(rule(name, conditions.clone(), status, soap, body));
            made.push((operation, conditions));
        }
        // After every operation, with what they left: a fault is not worth an answer.
        for (before, (operation, conditions)) in made.into_iter().enumerate() {
            for (name, detail) in &operation.faults {
                self.fault(before, &operation, &conditions, name, *detail);
            }
        }
        Ok(rules)
    }

    /// The rule of a fault, when its envelope can be made.
    fn fault(
        &mut self,
        before: usize,
        operation: &Operation<'a>,
        conditions: &[Condition],
        name: &'a str,
        detail: Part<'a>,
    ) {
        let place = format!("{}, {}", operation.place, quoted_part(name));
        let item = Item::Fault {
            name,
            soap12: operation.soap == SOAP12,
            detail,
        };
        let writer = Writer::new(
            self.names,
            self.declared,
            &mut self.budget,
            operation.target,
        );
        let envelope = writer.envelope(envelope_of(operation.soap), &[], &[item]);
        let (body, notes) = envelope.unwrap_or_else(|spent| (None, vec![spent.message()]));
        if body.is_none() && notes.is_empty() {
            self.skip(&place, tr("Its faults have no rule: {0}.", &[&name]));
        }
        for reason in notes {
            self.skip(&place, reason);
        }
        if body.is_none() {
            return;
        }
        // A header only holds ASCII: a name with other letters is asked percent-encoded.
        let name = regex::escape(&percent_encoded(name));
        let asked = Condition {
            source: ConditionSource::Header("Prefer".into()),
            operator: Operator::Regex(format!("(^|[,;\\s])fault=\"?{name}\"?([,;\\s]|$)")),
        };
        // First, since most requests stop there: the others read the body.
        let conditions = [asked].into_iter().chain(conditions.iter().cloned());
        let conditions = conditions.collect();
        let name = self.rule_name(&place);
        let rule = rule(name, conditions, 500, Some(operation.soap), body);
        self.faults.push(Fault { before, rule });
    }

    fn rule_name(&mut self, name: &str) -> String {
        free_name(name, &mut self.rule_names)
    }

    fn too_many(&self) -> String {
        tr(
            "This document describes more than {0} answers: split it before importing it.",
            &[&self.limits.rules],
        )
    }
}

fn envelope_of(soap: Ns) -> Ns {
    match soap {
        SOAP12 => xml::ENVELOPE12,
        _ => xml::ENVELOPE11,
    }
}

/// `soap`: the version of the envelope it answers, when it answers one.
fn rule(
    name: String,
    conditions: Vec<Condition>,
    status: u16,
    soap: Option<Ns>,
    body: Option<String>,
) -> Rule {
    let media = soap.map(|soap| match soap {
        SOAP12 => "application/soap+xml; charset=utf-8",
        _ => "text/xml; charset=utf-8",
    });
    Rule {
        state: None,
        name,
        method: "POST".to_string(),
        sub_path: None,
        action: RuleAction::Mock,
        script: None,
        response_mode: None,
        conditions: ConditionGroup {
            all_of: conditions,
            any_of: vec![],
        },
        response: MockResponse {
            status,
            headers: media
                .map(|media| HeaderEntry {
                    name: "Content-Type".into(),
                    value: media.into(),
                })
                .into_iter()
                .collect(),
            body: body
                .map(|template| BodyFragment::Template { template })
                .into_iter()
                .collect(),
            chaos: None,
            events: None,
            file: None,
            callbacks: Vec::new(),
        },
        automatic: None,
        scenarios: Vec::new(),
    }
}

fn odd_part(part: &Element) -> String {
    let name = quoted_part(part.get("name").unwrap_or_default());
    tr(
        "The part {0} of its message does not give what the style of the operation asks: an element for \"document\", a type for \"rpc\".",
        &[&name],
    )
}

/// The part of a binding named `name`, which a message with attachments holds deeper.
fn soap_part<'a>(at: &'a Element, soap: Ns, name: &str, depth: usize) -> Option<&'a Element> {
    let found = at.children.iter().find(|child| child.is(soap, name));
    found.or_else(|| {
        let inside = at.children.iter().filter(|child| child.is_attachments());
        (depth < 4)
            .then_some(inside)?
            .find_map(|child| soap_part(child, soap, name, depth + 1))
    })
}

/// What a request must hold for the rule of an operation. `shared`: another one starts with the same element.
fn conditions(operation: &Operation, shared: bool) -> Vec<Condition> {
    let header = |name: &str, operator| Condition {
        source: ConditionSource::Header(name.into()),
        operator,
    };
    let action = regex::escape(operation.action);
    let mut all = Vec::new();
    if operation.soap == SOAP12 {
        all.push(header(
            "Content-Type",
            Operator::Contains("application/soap+xml".into()),
        ));
        if shared && !action.is_empty() {
            let asked = format!("action=\"?{action}(\"|;|\\s|$)");
            all.push(header("Content-Type", Operator::Regex(asked)));
        }
    } else if !action.is_empty() {
        all.push(header(
            "SOAPAction",
            Operator::Regex(format!("^\"?{action}\"?$")),
        ));
    }
    let path = match operation.opens {
        Some((_, name)) => format!("/Envelope/Body/{name}"),
        None => "/Envelope/Body".to_string(),
    };
    all.push(Condition {
        source: ConditionSource::XPath(path),
        operator: Operator::Exists,
    });
    all
}
