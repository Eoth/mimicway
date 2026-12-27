//! A WSDL or schema file as a tree of the elements that matter here: those of WSDL, of its SOAP and MIME bindings and of
//! XML Schema, documentation left out. Each name comes with its namespace, and each element keeps the prefixes it
//! sees: the values of its attributes (`type="tns:Order"`) are read through them.
//!
//! The file is untrusted: no DTD is read, so no entity unfolds, and what the tree holds is bounded by `MAX_SIZE`.
use crate::i18n::tr;
use crate::server::openapi::document::{Looks, too_large};
use indexmap::IndexSet;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::ops::Range;

/// A namespace, by its place in `Names::uris`.
pub(super) type Ns = usize;

const KNOWN: [&str; 14] = [
    "",
    "http://www.w3.org/2001/XMLSchema",
    "http://schemas.xmlsoap.org/wsdl/",
    "http://schemas.xmlsoap.org/wsdl/soap/",
    "http://schemas.xmlsoap.org/wsdl/soap12/",
    "http://schemas.xmlsoap.org/wsdl/mime/",
    "http://schemas.xmlsoap.org/soap/encoding/",
    "http://www.w3.org/2003/05/soap-encoding",
    "http://schemas.xmlsoap.org/soap/envelope/",
    "http://www.w3.org/2003/05/soap-envelope",
    "http://www.w3.org/XML/1998/namespace",
    "http://www.w3.org/2001/XMLSchema-instance",
    "http://www.w3.org/ns/wsdl",
    "http://schemas.xmlsoap.org/wsdl/http/",
];
pub(super) const NONE: Ns = 0;
pub(super) const XSD: Ns = 1;
pub(super) const WSDL: Ns = 2;
pub(super) const SOAP11: Ns = 3;
pub(super) const SOAP12: Ns = 4;
const MIME: Ns = 5;
pub(super) const ENCODING11: Ns = 6;
pub(super) const ENCODING12: Ns = 7;
pub(super) const ENVELOPE11: Ns = 8;
pub(super) const ENVELOPE12: Ns = 9;
pub(super) const XML: Ns = 10;
pub(super) const XSI: Ns = 11;
pub(super) const WSDL2: Ns = 12;
const HTTP: Ns = 13;

/// The bytes the trees of one import may hold, counted per element and per text: the API takes bodies of 2 MiB.
pub(super) const MAX_SIZE: usize = 32 * 1024 * 1024;
const ELEMENT_SIZE: usize = 200;
const ATTRIBUTE_SIZE: usize = 80;
const MAX_ATTRIBUTES: usize = 200;
/// Elements inside elements. Reading a tree and dropping it both go down it.
const MAX_DEPTH: usize = 100;

#[derive(Debug)]
pub(super) struct Element {
    pub(super) ns: Ns,
    pub(super) name: String,
    /// Those without a prefix, the only ones read here. Without the blanks around them, but where they are a value.
    attributes: Vec<(String, String)>,
    pub(super) children: Vec<Element>,
    scope: usize,
}

impl Element {
    pub(super) fn get(&self, attribute: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(name, _)| name == attribute)
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn is(&self, ns: Ns, name: &str) -> bool {
        self.ns == ns && self.name == name
    }

    pub(super) fn all<'a>(&'a self, ns: Ns, name: &'static str) -> impl Iterator<Item = &'a Self> {
        self.children.iter().filter(move |c| c.is(ns, name))
    }

    /// Whether it describes a message with attachments, or one of its parts.
    pub(super) fn is_attachments(&self) -> bool {
        self.ns == MIME
    }

    /// The first child of XML Schema with one of these names, each child looked at being paid.
    pub(super) fn child(&self, names: &[&str], looks: &Looks) -> Option<&Self> {
        let mut children = self.children.iter();
        children.find(|c| looks.pay(1) && c.ns == XSD && names.contains(&c.name.as_str()))
    }
}

/// A prefix declared by an element, for itself and what it holds.
struct Scope {
    prefix: String,
    ns: Ns,
    /// The declaration seen before this one.
    outer: usize,
}

/// The namespaces and the prefixes of every file of an import.
pub(super) struct Names {
    pub(super) uris: IndexSet<String>,
    scopes: Vec<Scope>,
}

impl Names {
    pub(super) fn new() -> Self {
        let root = |prefix: &str, ns| Scope {
            prefix: prefix.into(),
            ns,
            outer: 0,
        };
        Self {
            uris: KNOWN.iter().map(|uri| uri.to_string()).collect(),
            scopes: vec![root("", NONE), root("xml", XML)],
        }
    }

    pub(super) fn intern(&mut self, uri: &str) -> Ns {
        self.uris.insert_full(uri.to_string()).0
    }

    fn declared(&self, mut scope: usize, prefix: &str, looks: &Looks) -> Option<Ns> {
        loop {
            if !looks.pay(1) {
                return None;
            }
            let at = &self.scopes[scope];
            if at.prefix == prefix {
                return Some(at.ns);
            }
            if scope == 0 {
                return None;
            }
            scope = at.outer;
        }
    }

    /// The name an attribute of `at` gives (`tns:Order`): its namespace, and its local part.
    pub(super) fn resolve<'a>(
        &self,
        at: &Element,
        name: &'a str,
        looks: &Looks,
    ) -> Option<(Ns, &'a str)> {
        // The name is compared with others, and looked for in a table.
        if !looks.pay(name.len() / 16) {
            return None;
        }
        let (prefix, local) = name.trim().split_once(':').unwrap_or(("", name.trim()));
        Some((self.declared(at.scope, prefix, looks)?, local))
    }
}

/// Where a file gives an address: the value of an attribute, by its bytes in the text.
pub(super) struct Link {
    pub(super) value: Range<usize>,
    pub(super) to: LinkTo,
}

pub(super) enum LinkTo {
    /// The address of the service (`<soap:address location>`, or that of a port without SOAP).
    Service,
    /// Another file (`<xs:include schemaLocation>`, `<wsdl:import location>`): what a request for it asks (`xsd` or
    /// `wsdl`), where it is, and the namespace it is said to hold.
    File {
        parameter: &'static str,
        location: String,
        namespace: Option<String>,
    },
}

/// What an element of the file links to, when it does.
fn link(
    text: &str,
    start: &BytesStart,
    element: &Element,
    parent: Option<&Element>,
) -> Option<Link> {
    let (key, to) = match (element.ns, element.name.as_str()) {
        (SOAP11 | SOAP12 | HTTP, "address") => ("location", LinkTo::Service),
        (WSDL, "import") | (XSD, "import" | "include" | "redefine") => {
            let (key, parameter) = match element.ns {
                WSDL => ("location", "wsdl"),
                _ => ("schemaLocation", "xsd"),
            };
            let to = LinkTo::File {
                parameter,
                location: element.get(key)?.to_string(),
                // What is included has the namespace of the schema that includes it.
                namespace: match element.name.as_str() {
                    "import" => element.get("namespace"),
                    _ => parent.and_then(|schema| schema.get("targetNamespace")),
                }
                .map(str::to_string),
            };
            (key, to)
        }
        _ => return None,
    };
    element.get(key)?;
    let found = start.try_get_attribute(key).ok()??;
    // The value is a part of the text, as nothing was decoded.
    let at = (found.value.as_ptr() as usize).checked_sub(text.as_ptr() as usize)?;
    let value = at..at + found.value.len();
    (text.get(value.clone())? == &*found.value).then_some(Link { value, to })
}

/// Reads one file. `left` is what the trees of the import may still hold.
pub(super) fn parse(
    text: &str,
    names: &mut Names,
    left: &mut usize,
    looks: &Looks,
    links: &mut Vec<Link>,
) -> Result<Element, String> {
    let malformed = |reason: String| tr("This file is not well-formed XML: {0}", &[&reason]);
    let mut reader = Reader::from_str(text.trim_start_matches('\u{feff}').trim_start());
    let mut open: Vec<Element> = Vec::new();
    // Elements open inside one that is not read.
    let mut unread = 0usize;
    let mut has_dtd = false;
    loop {
        let event = reader.read_event().map_err(|e| malformed(e.to_string()))?;
        let (start, closed) = match &event {
            Event::Start(start) => (start, false),
            Event::Empty(start) => (start, true),
            Event::End(_) if unread > 0 => {
                unread -= 1;
                continue;
            }
            Event::End(_) => {
                if let Some(root) = close(&mut open) {
                    return Ok(root);
                }
                continue;
            }
            Event::Eof => {
                return Err(malformed(tr("an element is not closed", &[])));
            }
            Event::DocType(_) => {
                has_dtd = true;
                continue;
            }
            _ => continue,
        };
        if unread > 0 {
            unread += usize::from(!closed);
            continue;
        }
        if open.len() >= MAX_DEPTH {
            return Err(tr("The elements of this file are nested too deep.", &[]));
        }
        let outer = open.last().map_or(1, |parent| parent.scope);
        let element = element(start, outer, names, left, looks);
        let element = element.map_err(|reason| match has_dtd {
            // Its entities are not unfolded, nor the values it gives to attributes.
            true if !looks.spent() && *left > 0 => tr(
                "This file has a DTD, which Mimicway does not read, and cannot be read without it: {0}",
                &[&reason],
            ),
            _ => reason,
        })?;
        links.extend(link(text, start, &element, open.last()));
        // What the file says for its readers, and what another specification adds to it, are not read. The root is kept
        // whatever it is: its name says why the file cannot be imported.
        let read = matches!(element.ns, XSD | WSDL | SOAP11 | SOAP12 | MIME)
            && !matches!(element.name.as_str(), "annotation" | "documentation");
        if !read && !open.is_empty() {
            unread += usize::from(!closed);
            continue;
        }
        open.push(element);
        if closed && let Some(root) = close(&mut open) {
            return Ok(root);
        }
    }
}

/// Closes the element opened last: the root, when it is the only one.
fn close(open: &mut Vec<Element>) -> Option<Element> {
    let mut closed = open.pop()?;
    closed.children.shrink_to_fit();
    match open.last_mut() {
        Some(parent) => {
            parent.children.push(closed);
            None
        }
        None => Some(closed),
    }
}

fn element(
    start: &BytesStart,
    outer: usize,
    names: &mut Names,
    left: &mut usize,
    looks: &Looks,
) -> Result<Element, String> {
    let mut take = |size: usize| {
        *left = left.saturating_sub(size);
        (*left > 0).then_some(()).ok_or_else(too_large)
    };
    take(ELEMENT_SIZE + start.name().into_inner().len())?;
    let mut scope = outer;
    let mut attributes = Vec::new();
    // Two attributes of one name are not looked for: each would be compared with all the others.
    for (count, attribute) in start.attributes().with_checks(false).enumerate() {
        let read = attribute
            .map_err(|e| e.to_string())
            .and_then(|attribute| {
                attribute
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map(|value| (attribute.key.into_inner(), value))
                    .map_err(|e| e.to_string())
            })
            .map_err(|reason| tr("This file is not well-formed XML: {0}", &[&reason]))?;
        let (key, value) = read;
        if count >= MAX_ATTRIBUTES {
            return Err(tr("An element of this file has too many attributes.", &[]));
        }
        take(ATTRIBUTE_SIZE + key.len() + value.len())?;
        let prefix = match key.split_once(':') {
            Some(("xmlns", prefix)) => prefix,
            None if key == "xmlns" => "",
            None => {
                let value = match key {
                    "value" | "fixed" | "default" => value.into_owned(),
                    _ => value.trim().to_string(),
                };
                attributes.push((key.to_string(), value));
                continue;
            }
            Some(_) => continue,
        };
        let ns = names.intern(&value);
        names.scopes.push(Scope {
            prefix: prefix.to_string(),
            ns,
            outer: scope,
        });
        scope = names.scopes.len() - 1;
    }
    attributes.shrink_to_fit();
    let name = start.name().into_inner();
    let (prefix, local) = name.split_once(':').unwrap_or(("", name));
    let ns = names.declared(scope, prefix, looks);
    if looks.spent() {
        return Err(too_large());
    }
    let ns = ns.ok_or_else(|| {
        let prefix = crate::server::openapi::sample::quoted_part(prefix);
        let reason = tr("the prefix {0} is not declared", &[&prefix]);
        tr("This file is not well-formed XML: {0}", &[&reason])
    })?;
    let element = Element {
        ns,
        name: local.to_string(),
        attributes,
        children: Vec::new(),
        scope,
    };
    // The namespace a binding gives to a call, which no prefix may declare.
    if matches!(ns, SOAP11 | SOAP12)
        && element.name == "body"
        && let Some(uri) = element.get("namespace")
    {
        names.intern(uri.trim());
    }
    Ok(element)
}

/// Whether a name of the file can be written as the name of an element (`NCName`): the reader takes any text for one.
pub(super) fn is_name(name: &str) -> bool {
    let first = |c: char| {
        matches!(c, '_' | 'A'..='Z' | 'a'..='z' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}'
            | '\u{F8}'..='\u{2FF}' | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}'
            | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}'
            | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}'
            | '\u{10000}'..='\u{EFFFF}')
    };
    let next = |c: char| {
        first(c)
            || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
    };
    name.len() <= 200 && name.starts_with(first) && name.chars().all(next)
}
