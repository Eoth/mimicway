//! An envelope for an answer, written as a response template from the schemas of the import.
//!
//! What each part of a schema becomes:
//!
//! | Part                          | What is written                                                              |
//! |-------------------------------|------------------------------------------------------------------------------|
//! | an element, an attribute      | `fixed`, else `default`, else a value made for its type (`simple.rs`)        |
//! | `minOccurs="0"`               | once, unless no value can be made; an optional attribute likewise            |
//! | `choice`                      | the first branch that can be written                                         |
//! | an extension                  | what its base holds, then what it adds                                       |
//! | a restriction                 | what it holds, with the attributes of its base it does not forbid            |
//! | an abstract element           | the first element that can take its place (`substitutionGroup`)              |
//! | an abstract type              | the first type made from it that has a value, named by `xsi:type`            |
//! | a type inside itself          | nothing: the element is left out, or `xsi:nil`, else what holds it has none  |
//! | `any`                         | an element that no schema describes, where the schema takes one              |
//!
//! An element of a namespace is written with a prefix, one without a namespace is not: no element changes the default
//! namespace of those it holds.
//!
//! What it does not see: the keys of a schema (`unique`, `key`), its assertions (1.1), and text between the elements of
//! a `mixed` type. The judge of the envelopes is a schema validator (`frontend/e2e/wsdl-import.spec.js`).
use super::simple::{self, Bound, Facets, Kind, Means, Patterns, Simple, Value};
use super::xml::{self, Element, Names, Ns};
use crate::engine::escape::Escaping;
use crate::engine::template::literal_template;
use crate::i18n::tr;
use crate::server::openapi::document::{Looks, too_large};
use crate::server::openapi::sample::quoted_part;
use std::collections::{HashMap, HashSet};

/// Elements inside elements, before a value is given up.
const MAX_DEPTH: usize = 40;
/// Types made from one another, groups inside groups, before a type is given up.
const MAX_CHAIN: usize = 50;
const MAX_ITEMS: usize = 1000;
const MAX_NOTES: usize = 20;
/// The elements one envelope holds before its optional ones are left out.
const LARGE_BODY: usize = 1000;
/// What a pattern costs, in steps, the first time a schema gives it.
const PATTERN_STEPS: usize = 1000;

/// A part of a schema, with the schema it is written in.
#[derive(Debug, Clone, Copy)]
pub(super) struct Part<'a> {
    pub(super) node: &'a Element,
    pub(super) schema: usize,
}

pub(super) struct Schema {
    pub(super) target: Ns,
    /// Included by a schema of a namespace without having one: its names without a prefix are in that namespace.
    pub(super) adopted: bool,
    pub(super) qualified_elements: bool,
    pub(super) qualified_attributes: bool,
}

pub(super) type Name<'a> = (Ns, &'a str);

/// What the schemas of the import declare, by name.
#[derive(Default)]
pub(super) struct Declared<'a> {
    pub(super) schemas: Vec<Schema>,
    pub(super) elements: HashMap<Name<'a>, Part<'a>>,
    pub(super) types: HashMap<Name<'a>, Part<'a>>,
    pub(super) groups: HashMap<Name<'a>, Part<'a>>,
    pub(super) attributes: HashMap<Name<'a>, Part<'a>>,
    pub(super) attribute_groups: HashMap<Name<'a>, Part<'a>>,
    /// The elements that can take the place of another, and the types made from another.
    pub(super) substitutes: HashMap<Name<'a>, Vec<Name<'a>>>,
    pub(super) derived: HashMap<Name<'a>, Vec<Name<'a>>>,
}

/// The value of a type, when one could be made, and what is said of it.
type Made = (Option<Value>, Vec<String>);

/// What the envelopes of one import may cost together, and what is kept from one to the next.
pub(super) struct Budget<'a> {
    pub(super) steps: usize,
    pub(super) bytes: usize,
    pub(super) looks: &'a Looks,
    pub(super) patterns: Patterns<'a>,
    /// Of each type that narrows another: made once, however many elements have it.
    pub(super) values: HashMap<(usize, *const Element), Made>,
}

/// Why an envelope could not be made: `Spent` ends the reading of the import.
#[derive(Debug, PartialEq)]
pub(super) struct Spent;

impl Spent {
    pub(super) fn message(&self) -> String {
        too_large()
    }
}

type Written = Result<bool, Spent>;

/// A `fixed` or `default` value, with the part it is written in.
type Given<'a> = Option<(&'a Element, &'a str)>;

/// The types made from another, looked for one at a time.
struct Derived<'a, 'b> {
    made: std::slice::Iter<'b, Name<'a>>,
    waiting: Vec<Name<'a>>,
    seen: HashSet<Name<'a>>,
}

impl<'a> Derived<'a, '_> {
    fn of(declared: &Declared<'a>, part: Part<'a>) -> Self {
        let name = part.node.get("name");
        let own = name.map(|name| (declared.schemas[part.schema].target, name));
        Self {
            made: [].iter(),
            waiting: own.into_iter().collect(),
            seen: HashSet::new(),
        }
    }
}

/// The type of an element or of an attribute.
#[derive(Clone, Copy)]
pub(super) enum Type<'a> {
    Builtin(&'a str),
    Of(Part<'a>),
    /// `anyType`, or none given.
    Any,
}

/// A type read down to its base.
struct Shape<'a> {
    /// The value of a type without elements.
    simple: Option<Simple<'a>>,
    /// What holds its elements, in the order they are written.
    contents: Vec<Part<'a>>,
    /// What holds its attributes, the base's first.
    attributes: Vec<Part<'a>>,
}

pub(super) struct Writer<'a, 'b> {
    pub(super) names: &'a Names,
    pub(super) declared: &'b Declared<'a>,
    pub(super) budget: &'b mut Budget<'a>,
    /// The namespace of the WSDL, whose prefix is `tns`.
    pub(super) target: Ns,
    out: String,
    prefixes: Vec<Ns>,
    /// Why a part of the envelope is missing or may be wrong, for the user.
    pub(super) notes: Vec<String>,
    active: Vec<*const Element>,
    large_at: usize,
    /// Those of type `ID` written so far: each is there once.
    ids: HashSet<String>,
}

/// What goes into the body of an envelope.
pub(super) enum Item<'a> {
    Element(Part<'a>),
    /// The answer of an operation in the `rpc` style: an element named after it, one element per part inside.
    Call {
        name: String,
        ns: Ns,
        parts: Vec<(&'a str, Type<'a>)>,
    },
    /// An error the operation declares, and the element that details it.
    Fault {
        name: &'a str,
        soap12: bool,
        detail: Part<'a>,
    },
    /// Declared nowhere: no envelope can be made.
    Missing,
}

impl<'a, 'b> Writer<'a, 'b> {
    pub(super) fn new(
        names: &'a Names,
        declared: &'b Declared<'a>,
        budget: &'b mut Budget<'a>,
        target: Ns,
    ) -> Self {
        Self {
            names,
            declared,
            large_at: budget.steps.saturating_sub(LARGE_BODY),
            budget,
            target,
            out: String::new(),
            prefixes: Vec::new(),
            notes: Vec::new(),
            active: Vec::new(),
            ids: HashSet::new(),
        }
    }

    /// The envelope of an answer; none when a part of its body cannot be made. A header that cannot be is left out.
    pub(super) fn envelope(
        mut self,
        envelope: Ns,
        headers: &[Part<'a>],
        body: &[Item<'a>],
    ) -> Result<(Option<String>, Vec<String>), Spent> {
        let mut blocks = String::new();
        for &header in headers {
            if self.element(header, true, 2)? {
                blocks.push_str(&self.out);
            } else {
                self.note(no_header(header.node.get("name").unwrap_or_default()));
            }
            self.out.clear();
        }
        for item in body {
            let written = match item {
                Item::Element(part) => self.element(*part, true, 2)?,
                Item::Call { name, ns, parts } => self.call(name, *ns, parts)?,
                Item::Fault {
                    name,
                    soap12,
                    detail,
                } => self.fault(name, *soap12, *detail)?,
                Item::Missing => false,
            };
            if !written {
                return Ok((None, self.notes));
            }
        }
        let uri = |ns: Ns| literal_template(&Escaping::XmlAttr.apply(&self.names.uris[ns]));
        let mut open = format!("<soap:Envelope xmlns:soap=\"{}\"", uri(envelope));
        for (at, &ns) in self.prefixes.iter().enumerate() {
            let prefix = self.prefix_at(at);
            open.push_str(&format!(" xmlns:{prefix}=\"{}\"", uri(ns)));
        }
        let header = match blocks.is_empty() {
            true => String::new(),
            false => format!("\n  <soap:Header>{blocks}\n  </soap:Header>"),
        };
        let body = match self.out.is_empty() {
            true => "<soap:Body/>".to_string(),
            false => format!("<soap:Body>{}\n  </soap:Body>", self.out),
        };
        let whole = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{open}>{header}\n  {body}\n</soap:Envelope>\n"
        );
        let notes = std::mem::take(&mut self.notes);
        self.spend(0, whole.len() - self.out.len())?;
        Ok((Some(whole), notes))
    }

    fn spend(&mut self, steps: usize, bytes: usize) -> Result<(), Spent> {
        self.budget.steps = self.budget.steps.checked_sub(steps).ok_or(Spent)?;
        self.budget.bytes = self.budget.bytes.checked_sub(bytes).ok_or(Spent)?;
        self.look(steps)
    }

    fn look(&self, at: usize) -> Result<(), Spent> {
        self.budget.looks.pay(at).then_some(()).ok_or(Spent)
    }

    fn note(&mut self, reason: String) {
        if self.notes.len() < MAX_NOTES && !self.notes.contains(&reason) {
            self.notes.push(reason);
        }
    }

    /// Writes texts already escaped, each paid once.
    fn write(&mut self, texts: &[&str]) -> Result<(), Spent> {
        self.spend(0, texts.iter().map(|text| text.len()).sum())?;
        self.out.extend(texts.iter().copied());
        Ok(())
    }

    fn line(&mut self, indent: usize) -> Result<(), Spent> {
        self.write(&["\n", &"  ".repeat(indent)])
    }

    fn prefix_at(&self, at: usize) -> String {
        match self.prefixes[at] {
            ns if ns == self.target => "tns".to_string(),
            xml::XSI => "xsi".to_string(),
            _ => format!("ns{}", at + 1),
        }
    }

    /// A name as it is written: with the prefix of its namespace, declared on the envelope.
    fn written(&mut self, ns: Ns, name: &str) -> Result<String, Spent> {
        if ns == xml::NONE {
            return Ok(name.to_string());
        }
        if ns == xml::XML {
            return Ok(format!("xml:{name}"));
        }
        self.look(self.prefixes.len())?;
        let at = match self.prefixes.iter().position(|known| *known == ns) {
            Some(at) => at,
            None => {
                self.prefixes.push(ns);
                self.prefixes.len() - 1
            }
        };
        Ok(format!("{}:{name}", self.prefix_at(at)))
    }

    /// The name an attribute of a part gives.
    fn named(&self, part: Part<'a>, attribute: &str) -> Option<Name<'a>> {
        named(
            self.names,
            self.declared,
            self.budget.looks,
            part,
            attribute,
        )
    }

    fn lost(&mut self, part: Part<'a>, attribute: &str) {
        self.note(lost(part.node.get(attribute).unwrap_or_default()));
    }

    /// The type a part names or holds; none, and a remark, when it is declared nowhere.
    fn type_of(&mut self, part: Part<'a>, attribute: &str) -> Option<Type<'a>> {
        let found = type_of(
            self.names,
            self.declared,
            self.budget.looks,
            part,
            attribute,
        );
        if found.is_none() {
            self.lost(part, attribute);
        }
        found
    }

    /// `name` is a name of XML, so nothing in it is escaped.
    fn fault(&mut self, name: &str, soap12: bool, detail: Part<'a>) -> Written {
        // The elements of a SOAP 1.1 fault are in no namespace.
        let (before, around) = match soap12 {
            true => (
                [
                    "<soap:Code><soap:Value>soap:Receiver</soap:Value></soap:Code>",
                    "<soap:Reason><soap:Text xml:lang=\"en\">",
                    name,
                    "</soap:Text></soap:Reason>",
                ],
                "soap:Detail",
            ),
            false => (
                [
                    "<faultcode>soap:Server</faultcode>",
                    "<faultstring>",
                    name,
                    "</faultstring>",
                ],
                "detail",
            ),
        };
        self.line(2)?;
        self.write(&["<soap:Fault>"])?;
        self.line(3)?;
        self.write(&before[..1])?;
        self.line(3)?;
        self.write(&before[1..])?;
        self.line(3)?;
        self.write(&["<", around, ">"])?;
        if !self.element(detail, true, 4)? {
            return Ok(false);
        }
        self.line(3)?;
        self.write(&["</", around, ">"])?;
        self.line(2)?;
        self.write(&["</soap:Fault>"])?;
        Ok(true)
    }

    fn call(&mut self, name: &str, ns: Ns, parts: &[(&'a str, Type<'a>)]) -> Written {
        let name = self.written(ns, name)?;
        self.line(2)?;
        if parts.is_empty() {
            self.write(&["<", &name, "/>"])?;
            return Ok(true);
        }
        self.write(&["<", &name, ">"])?;
        for (part, of) in parts {
            if !self.typed(part, part, *of, None, false, 3)? {
                return Ok(false);
            }
        }
        self.line(2)?;
        self.write(&["</", &name, ">"])?;
        Ok(true)
    }

    /// Writes an element, or nothing when it has no value.
    fn element(&mut self, part: Part<'a>, global: bool, indent: usize) -> Written {
        self.spend(1, 0)?;
        if indent > MAX_DEPTH {
            return Ok(false);
        }
        let node = part.node;
        // Only an element inside a type is a reference: one that every schema sees names itself, whatever it says.
        if !global && node.get("ref").is_some() {
            let found = self.named(part, "ref");
            let found = found.and_then(|name| self.declared.elements.get(&name).copied());
            return match found {
                Some(target) => self.element(target, true, indent),
                None => {
                    self.lost(part, "ref");
                    Ok(false)
                }
            };
        }
        let Some(name) = node.get("name").filter(|name| xml::is_name(name)) else {
            return Ok(false);
        };
        let schema = &self.declared.schemas[part.schema];
        let (target, qualified) = (schema.target, schema.qualified_elements);
        if node.get("abstract").is_some_and(is_true) {
            let others = self.declared.substitutes.get(&(target, name));
            for other in others.into_iter().flatten() {
                if let Some(&other) = self.declared.elements.get(other)
                    && self.element(other, true, indent + 1)?
                {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        let qualified = match node.get("form") {
            Some(form) => form == "qualified",
            None => qualified,
        };
        let ns = if global || qualified {
            target
        } else {
            xml::NONE
        };
        let mut of = part;
        // An element that takes the place of another has its type when it gives none.
        for _ in 0..MAX_CHAIN {
            let bare = of.node.get("type").is_none()
                && of
                    .node
                    .child(&["complexType", "simpleType"], self.budget.looks)
                    .is_none();
            let head = bare.then(|| self.named(of, "substitutionGroup")).flatten();
            match head.and_then(|head| self.declared.elements.get(&head)) {
                Some(&head) => of = head,
                None => break,
            }
        }
        let Some(of) = self.type_of(of, "type") else {
            return Ok(false);
        };
        let given = node.get("fixed").or_else(|| node.get("default"));
        let given = given.map(|given| (node, given));
        let nillable = node.get("nillable").is_some_and(is_true);
        let before = self.prefixes.len();
        let written = self.written(ns, name)?;
        let made = self.typed(&written, name, of, given, nillable, indent)?;
        if !made {
            self.prefixes.truncate(before);
        }
        Ok(made)
    }

    /// Writes an element of a type; `false`, and nothing written, when it has no value.
    fn typed(
        &mut self,
        written: &str,
        name: &str,
        of: Type<'a>,
        given: Given<'a>,
        nillable: bool,
        indent: usize,
    ) -> Written {
        self.spend(1, 0)?;
        let (start, prefixes) = (self.out.len(), self.prefixes.len());
        self.line(indent)?;
        self.write(&["<", written])?;
        let opened = self.out.len();
        let key: *const Element = match of {
            Type::Of(part) => part.node,
            _ => std::ptr::null(),
        };
        self.look(self.active.len())?;
        if key.is_null() || !self.active.contains(&key) {
            self.active.push(key);
            let made = self.content(written, name, of, given, indent)?;
            self.active.pop();
            if made {
                return Ok(true);
            }
        }
        self.out.truncate(opened);
        self.prefixes.truncate(prefixes);
        if nillable && given.is_none() {
            // An element without a value still has the attributes its type requires.
            let attributes = match of {
                Type::Of(part) => match self.shape(part)? {
                    Some(shape) => self.attributes(&shape, true)?,
                    None => false,
                },
                _ => true,
            };
            if attributes {
                let nil = self.written(xml::XSI, "nil")?;
                self.write(&[" ", &nil, "=\"true\"/>"])?;
                return Ok(true);
            }
        }
        self.out.truncate(start);
        self.prefixes.truncate(prefixes);
        Ok(false)
    }

    /// The attributes of an element, what it holds, and its end.
    fn content(
        &mut self,
        written: &str,
        name: &str,
        of: Type<'a>,
        given: Given<'a>,
        indent: usize,
    ) -> Written {
        let Type::Of(part) = of else {
            return self.held(written, name, of, given, indent);
        };
        if !part.node.get("abstract").is_some_and(is_true) {
            return self.held(written, name, of, given, indent);
        }
        let (start, prefixes) = (self.out.len(), self.prefixes.len());
        let mut others = Derived::of(self.declared, part);
        while let Some((derived, target)) = self.next_concrete(&mut others)? {
            let kind = self.written(xml::XSI, "type")?;
            let named = self.written(derived.0, derived.1)?;
            self.write(&[" ", &kind, "=\"", &named, "\""])?;
            if self.held(written, name, Type::Of(target), given, indent)? {
                return Ok(true);
            }
            self.out.truncate(start);
            self.prefixes.truncate(prefixes);
        }
        Ok(false)
    }

    /// What an element holds once its type is known: its attributes, its content, and its end.
    fn held(
        &mut self,
        written: &str,
        name: &str,
        of: Type<'a>,
        given: Given<'a>,
        indent: usize,
    ) -> Written {
        let shape = match of {
            Type::Of(part) => match self.shape(part)? {
                Some(shape) => shape,
                None => return Ok(false),
            },
            Type::Builtin(builtin) => Shape {
                simple: Some(Simple::builtin(builtin)),
                contents: Vec::new(),
                attributes: Vec::new(),
            },
            Type::Any => Shape {
                simple: None,
                contents: Vec::new(),
                attributes: Vec::new(),
            },
        };
        if !self.attributes(&shape, false)? {
            return Ok(false);
        }
        if let Some(simple) = &shape.simple {
            let value = match given {
                Some(given) => self.given(simple, given)?,
                None => self.simple_value(simple, name)?,
            };
            let Some(value) = value else {
                return Ok(false);
            };
            let text = escaped(value, Escaping::XmlText);
            match text.is_empty() {
                true => self.write(&["/>"])?,
                false => self.write(&[">", &text, "</", written, ">"])?,
            }
            return Ok(true);
        }
        self.write(&[">"])?;
        let inside = self.out.len();
        for part in &shape.contents {
            for node in &part.node.children {
                if !self.particle(Part { node, ..*part }, indent + 1, 0)? {
                    return Ok(false);
                }
            }
        }
        if self.out.len() == inside {
            self.out.truncate(inside - 1);
            self.write(&["/>"])?;
        } else {
            self.line(indent)?;
            self.write(&["</", written, ">"])?;
        }
        Ok(true)
    }

    /// The next type made from an abstract one that is not abstract itself.
    fn next_concrete(
        &mut self,
        others: &mut Derived<'a, 'b>,
    ) -> Result<Option<(Name<'a>, Part<'a>)>, Spent> {
        loop {
            self.spend(1, 0)?;
            let Some(&name) = others.made.next() else {
                let Some(base) = others.waiting.pop() else {
                    return Ok(None);
                };
                if others.seen.insert(base) {
                    let made = self.declared.derived.get(&base);
                    others.made = made.map_or(&[][..], Vec::as_slice).iter();
                }
                continue;
            };
            match self.declared.types.get(&name) {
                Some(target) if target.node.get("abstract").is_some_and(is_true) => {
                    others.waiting.push(name);
                }
                Some(target) if !self.active.contains(&(target.node as *const Element)) => {
                    return Ok(Some((name, *target)));
                }
                _ => {}
            }
        }
    }

    /// Reads a type down to its base; none when a base is missing.
    fn shape(&mut self, part: Part<'a>) -> Result<Option<Shape<'a>>, Spent> {
        let mut shape = Shape {
            simple: None,
            contents: Vec::new(),
            attributes: Vec::new(),
        };
        let mut facets: Vec<(Facets<'a>, Option<Simple<'a>>)> = Vec::new();
        // Whether what the base holds is written: a restriction says it all again.
        let mut inherits = true;
        let mut at = part;
        for _ in 0..MAX_CHAIN {
            self.spend(1, 0)?;
            if at.node.name == "simpleType" {
                shape.simple = self.simple(at, 0)?;
                if shape.simple.is_none() {
                    return Ok(None);
                }
                return Ok(finished(shape, facets));
            }
            let Some(content) = at
                .node
                .child(&["simpleContent", "complexContent"], self.budget.looks)
            else {
                shape.attributes.push(at);
                if inherits {
                    shape.contents.push(at);
                }
                return Ok(finished(shape, facets));
            };
            let Some(node) = content.child(&["extension", "restriction"], self.budget.looks) else {
                return Ok(None);
            };
            let step = Part { node, ..at };
            shape.attributes.push(step);
            let restricts = node.name == "restriction";
            if content.name == "simpleContent" {
                if restricts {
                    let inline = match node.child(&["simpleType"], self.budget.looks) {
                        Some(node) => match self.simple(Part { node, ..at }, 0)? {
                            Some(simple) => Some(simple),
                            None => return Ok(None),
                        },
                        None => None,
                    };
                    facets.push((self.facets(step)?, inline));
                }
            } else if inherits {
                shape.contents.push(step);
                inherits = !restricts;
            }
            match self.type_of(step, "base") {
                Some(Type::Of(base)) => at = base,
                Some(Type::Builtin(builtin)) => {
                    shape.simple = Some(Simple::builtin(builtin));
                    return Ok(finished(shape, facets));
                }
                Some(Type::Any) => return Ok(finished(shape, facets)),
                None => return Ok(None),
            }
        }
        Ok(None)
    }

    /// A value the schema gives itself. The prefix of a name is one of the schema: the envelope has its own.
    fn given(
        &mut self,
        simple: &Simple<'a>,
        (node, text): (&'a Element, &'a str),
    ) -> Result<Option<Value>, Spent> {
        self.look(text.len() / 16)?;
        if !simple.comes_from("QName") {
            return Ok(Some(Value::Text(text.to_string())));
        }
        let name = self.names.resolve(node, text, self.budget.looks);
        let Some((ns, name)) = name.filter(|(_, name)| xml::is_name(name)) else {
            return Ok(None);
        };
        Ok(Some(Value::Text(self.written(ns, name)?)))
    }

    fn simple_value(&mut self, simple: &Simple<'a>, name: &str) -> Result<Option<Value>, Spent> {
        if simple.comes_from("ID") && simple.is_free() {
            return self.id(None);
        }
        let last = simple.steps.last().and_then(|step| step.from);
        let key = last.filter(|_| !simple.is_free());
        let (value, notes) = match key.and_then(|key| self.budget.values.get(&key)) {
            Some(made) => made.clone(),
            None => {
                let made = self.made(simple, name)?;
                if let Some(key) = key {
                    self.budget.values.insert(key, made.clone());
                }
                made
            }
        };
        for note in notes {
            self.note(note);
        }
        let value = match value {
            Some(Value::Text(text)) if simple.comes_from("ID") => self.id(Some(text))?,
            value => value,
        };
        if value.is_none() {
            self.note(tr(
                "No value could be made for {0} with all that its type asks.",
                &[&quoted_part(name)],
            ));
        }
        Ok(value)
    }

    /// An `ID` that is not in the envelope yet: the one its type asks for, or one more.
    fn id(&mut self, asked: Option<String>) -> Result<Option<Value>, Spent> {
        let id = asked.unwrap_or_else(|| format!("id{}", self.ids.len() + 1));
        Ok(self.ids.insert(id.clone()).then_some(Value::Text(id)))
    }

    fn made(&mut self, simple: &Simple<'a>, name: &str) -> Result<Made, Spent> {
        let mut notes = Vec::new();
        for pattern in simple.patterns() {
            if !self.budget.patterns.contains_key(pattern) {
                self.spend(PATTERN_STEPS, 0)?;
                // Which makes the envelope no larger.
                self.large_at = self.large_at.saturating_sub(PATTERN_STEPS);
                let compiled = simple::compile(pattern);
                self.budget.patterns.insert(pattern, compiled);
            }
            self.look(1 + pattern.len())?;
            if notes.len() < MAX_NOTES && simple::has_anchors(pattern) {
                notes.push(tr(
                    "The pattern {0} uses ^ or $, which a schema reads as plain characters: the value follows what its author likely meant.",
                    &[&quoted_part(pattern)],
                ));
            }
        }
        let means = Means {
            patterns: &self.budget.patterns,
            looks: self.budget.looks,
        };
        let value = simple.value(name, means);
        self.look(0)?;
        Ok((value, notes))
    }

    /// Reads a simple type down to its base; none when a base is missing.
    fn simple(&mut self, part: Part<'a>, depth: usize) -> Result<Option<Simple<'a>>, Spent> {
        self.spend(1, 0)?;
        if depth > MAX_CHAIN {
            return Ok(None);
        }
        let Some(node) = part
            .node
            .child(&["restriction", "list", "union"], self.budget.looks)
        else {
            return Ok(None);
        };
        let step = Part { node, ..part };
        let attribute = match node.name.as_str() {
            "restriction" => "base",
            "list" => "itemType",
            // The first of its types that has values; a list of values below may hold those of any.
            _ => "memberTypes",
        };
        let of = if attribute == "memberTypes" && node.get(attribute).is_some() {
            let members = node.get(attribute).unwrap_or_default();
            self.look(members.len() / 16)?;
            members.split_whitespace().find_map(|member| {
                let looks = self.budget.looks;
                match named_text(self.names, self.declared, looks, step, member)? {
                    (xml::XSD, name) => simple::has_values(name).then_some(Type::Builtin(name)),
                    name => self.declared.types.get(&name).copied().map(Type::Of),
                }
            })
        } else {
            self.type_of(step, attribute)
        };
        let base = match of {
            Some(Type::Builtin(builtin)) => Some(Simple::builtin(builtin)),
            Some(Type::Of(base)) if base.node.name == "simpleType" => {
                self.simple(base, depth + 1)?
            }
            _ => None,
        };
        let Some(mut base) = base else {
            return Ok(None);
        };
        match attribute {
            "base" => {
                let facets = self.facets(step)?;
                self.look(base.steps.len())?;
                base.steps.push(facets);
            }
            "itemType" => {
                base = Simple {
                    kind: Kind::List(Box::new(base)),
                    steps: Vec::new(),
                };
            }
            _ => {}
        }
        Ok(Some(base))
    }

    fn facets(&mut self, part: Part<'a>) -> Result<Facets<'a>, Spent> {
        let node = part.node;
        self.look(node.children.len())?;
        let mut facets = Facets {
            from: Some((part.schema, node)),
            ..Facets::default()
        };
        for child in &node.children {
            let Some(text) = child.get("value") else {
                continue;
            };
            self.look(text.len() / 16)?;
            let count = number(text);
            let bound = |exclusive| Some(Bound { text, exclusive });
            match child.name.as_str() {
                "enumeration" => facets.values.push(text),
                "pattern" => facets.patterns.push(text),
                "minInclusive" => facets.min = bound(false),
                "minExclusive" => facets.min = bound(true),
                "maxInclusive" => facets.max = bound(false),
                "maxExclusive" => facets.max = bound(true),
                "minLength" => facets.min_length = count,
                "maxLength" => facets.max_length = count,
                "length" => (facets.min_length, facets.max_length) = (count, count),
                "totalDigits" => facets.total_digits = count,
                "fractionDigits" => facets.fraction_digits = count,
                _ => {}
            }
        }
        Ok(facets)
    }

    /// Writes the attributes of a type: those it requires, and the others when `required` does not leave them out.
    fn attributes(&mut self, shape: &Shape<'a>, required: bool) -> Written {
        let mut uses: Vec<(Name<'a>, Option<Part<'a>>, Part<'a>)> = Vec::new();
        for holder in shape.attributes.iter().rev() {
            self.collect_attributes(*holder, 0, &mut uses)?;
        }
        for ((ns, name), declared, used) in uses {
            self.spend(1, 0)?;
            let must = used.node.get("use") == Some("required");
            // What `xml:lang` and its like hold is no part of the import.
            if required && !must || (ns == xml::XML && !must) {
                continue;
            }
            // What says how an element is read, which a schema cannot declare: written here only.
            if ns == xml::XSI {
                continue;
            }
            let given = ["fixed", "default"].iter().find_map(|key| {
                [Some(used), declared]
                    .into_iter()
                    .flatten()
                    .find_map(|part| Some((part.node, part.node.get(key)?)))
            });
            let value = match (given, declared) {
                (_, Some(declared)) => {
                    let simple = match self.type_of(declared, "type") {
                        Some(Type::Builtin(builtin)) => Some(Simple::builtin(builtin)),
                        Some(Type::Any) => Some(Simple::builtin("string")),
                        Some(Type::Of(part)) if part.node.name == "simpleType" => {
                            self.simple(part, 0)?
                        }
                        _ => None,
                    };
                    match (given, simple) {
                        (Some(given), Some(simple)) => self.given(&simple, given)?,
                        (Some((_, given)), None) => Some(Value::Text(given.to_string())),
                        (None, Some(simple)) => self.simple_value(&simple, name)?,
                        (None, None) => None,
                    }
                }
                (Some((_, given)), None) => Some(Value::Text(given.to_string())),
                (None, None) if ns == xml::XML => {
                    let text = match name {
                        "space" => "preserve",
                        "lang" => "en",
                        _ => "id",
                    };
                    Some(Value::Text(text.to_string()))
                }
                (None, None) => {
                    if must {
                        self.lost(used, "ref");
                    }
                    None
                }
            };
            match value {
                Some(value) => {
                    let name = self.written(ns, name)?;
                    let text = escaped(value, Escaping::XmlAttr);
                    self.write(&[" ", &name, "=\"", &text, "\""])?;
                }
                None if must => return Ok(false),
                None => {}
            }
        }
        Ok(true)
    }

    /// The attributes a type or a group of attributes holds: each name once, the last declaration winning.
    fn collect_attributes(
        &mut self,
        holder: Part<'a>,
        depth: usize,
        uses: &mut Vec<(Name<'a>, Option<Part<'a>>, Part<'a>)>,
    ) -> Result<(), Spent> {
        if depth > MAX_CHAIN {
            return Ok(());
        }
        self.look(holder.node.children.len())?;
        for node in &holder.node.children {
            let part = Part { node, ..holder };
            match node.name.as_str() {
                "attributeGroup" => {
                    self.spend(1, 0)?;
                    let named = self.named(part, "ref");
                    let group = named.and_then(|n| self.declared.attribute_groups.get(&n));
                    match group {
                        Some(&group) => self.collect_attributes(group, depth + 1, uses)?,
                        None => self.lost(part, "ref"),
                    }
                }
                "attribute" => {
                    let schema = &self.declared.schemas[part.schema];
                    let (name, declared) = if node.get("ref").is_some() {
                        let Some(name) = self.named(part, "ref") else {
                            continue;
                        };
                        (name, self.declared.attributes.get(&name).copied())
                    } else {
                        let Some(name) = node.get("name") else {
                            continue;
                        };
                        let qualified = match node.get("form") {
                            Some(form) => form == "qualified",
                            None => schema.qualified_attributes,
                        };
                        let ns = if qualified { schema.target } else { xml::NONE };
                        ((ns, name), Some(part))
                    };
                    self.spend(1, 0)?;
                    self.look(uses.len())?;
                    if !xml::is_name(name.1) {
                        continue;
                    }
                    let known = uses.iter().position(|(known, ..)| *known == name);
                    let prohibited = node.get("use") == Some("prohibited");
                    match known {
                        Some(at) if prohibited => {
                            uses.remove(at);
                        }
                        Some(at) => uses[at] = (name, declared, part),
                        None if prohibited => {}
                        None => uses.push((name, declared, part)),
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Writes a part of what a type holds as many times as it asks; `false` when it asks for more than can be made.
    fn particle(&mut self, part: Part<'a>, indent: usize, depth: usize) -> Written {
        self.spend(1, 0)?;
        let node = part.node;
        let kind = node.name.as_str();
        if !matches!(
            kind,
            "element" | "sequence" | "all" | "choice" | "group" | "any"
        ) {
            return Ok(true);
        }
        let count = |key: &str| node.get(key).and_then(number);
        let min = count("minOccurs").unwrap_or(1);
        // `unbounded` is no number.
        let max = match node.get("maxOccurs") {
            Some(_) => count("maxOccurs").unwrap_or(usize::MAX),
            None => 1.max(min),
        };
        if min > MAX_ITEMS || depth > MAX_CHAIN {
            return Ok(min == 0);
        }
        let mut wanted = min.max(1).min(max);
        if min == 0 && self.budget.steps < self.large_at {
            self.note(tr(
                "This body is large: past its first fields, only the required ones are written.",
                &[],
            ));
            wanted = 0;
        }
        for n in 0..wanted {
            let (start, prefixes) = (self.out.len(), self.prefixes.len());
            if !self.once(part, kind, min > 0, indent, depth)? {
                self.out.truncate(start);
                self.prefixes.truncate(prefixes);
                return Ok(n >= min);
            }
        }
        Ok(true)
    }

    fn once(
        &mut self,
        part: Part<'a>,
        kind: &str,
        required: bool,
        indent: usize,
        depth: usize,
    ) -> Written {
        let node = part.node;
        match kind {
            "element" => self.element(part, false, indent),
            "group" => {
                let found = self.named(part, "ref");
                let found = found.and_then(|name| self.declared.groups.get(&name).copied());
                match found {
                    Some(group) => {
                        for node in &group.node.children {
                            if !self.particle(Part { node, ..group }, indent, depth + 1)? {
                                return Ok(false);
                            }
                        }
                        Ok(true)
                    }
                    None => {
                        self.lost(part, "ref");
                        Ok(false)
                    }
                }
            }
            "choice" => {
                for node in &node.children {
                    let before = (self.out.len(), self.prefixes.len());
                    if self.particle(Part { node, ..part }, indent, depth + 1)? {
                        return Ok(true);
                    }
                    self.out.truncate(before.0);
                    self.prefixes.truncate(before.1);
                }
                Ok(false)
            }
            "any" => self.any(part, required, indent),
            _ => {
                for node in &node.children {
                    if !self.particle(Part { node, ..part }, indent, depth + 1)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
        }
    }

    /// Where a schema takes any element: nothing when it can, else one that no schema describes, if it takes that.
    fn any(&mut self, part: Part<'a>, required: bool, indent: usize) -> Written {
        if !required {
            return Ok(true);
        }
        let asked = part.node.get("processContents");
        if !matches!(asked, Some("lax" | "skip")) {
            self.note(tr(
                "The schema leaves a part of this body open to any element: Mimicway does not choose one.",
                &[],
            ));
            return Ok(false);
        }
        let own = self.declared.schemas[part.schema].target;
        let allowed = part.node.get("namespace").unwrap_or("##any");
        let ns = match allowed.split_whitespace().next() {
            Some("##local") => xml::NONE,
            Some("##targetNamespace") => own,
            Some("##any" | "##other") | None => {
                self.line(indent)?;
                self.write(&["<any xmlns=\"urn:example\"/>"])?;
                return Ok(true);
            }
            Some(uri) => match self.names.uris.get_index_of(uri) {
                Some(ns) => ns,
                None => return Ok(false),
            },
        };
        let name = self.written(ns, "any")?;
        self.line(indent)?;
        self.write(&["<", &name, "/>"])?;
        Ok(true)
    }
}

/// The type once its base is known: what is written first comes from the base.
fn finished<'a>(
    mut shape: Shape<'a>,
    facets: Vec<(Facets<'a>, Option<Simple<'a>>)>,
) -> Option<Shape<'a>> {
    shape.contents.reverse();
    for (step, inline) in facets.into_iter().rev() {
        if inline.is_some() {
            shape.simple = inline;
        }
        shape.simple.as_mut()?.steps.push(step);
    }
    Some(shape)
}

fn escaped(value: Value, place: Escaping) -> String {
    match value {
        Value::Text(text) => literal_template(&place.apply(&text)),
        Value::Template(template) => template,
    }
}

/// How many times, or how long: more than any limit of this reader when it is too long to be read.
fn number(text: &str) -> Option<usize> {
    let text = text.trim();
    let text = text.strip_prefix('+').unwrap_or(text);
    let digits = |c: char| c.is_ascii_digit();
    match text.get(..40) {
        Some(start) => start.chars().all(digits).then_some(usize::MAX),
        None if text.chars().all(digits) && !text.is_empty() => {
            Some(text.parse().unwrap_or(usize::MAX))
        }
        None => None,
    }
}

pub(super) fn no_header(name: &str) -> String {
    tr(
        "The header {0} of its answer is left out: no element could be made for it.",
        &[&quoted_part(name)],
    )
}

pub(super) fn is_true(value: &str) -> bool {
    matches!(value, "true" | "1")
}

pub(super) fn lost(name: &str) -> String {
    tr(
        "{0} is declared in no file of this import.",
        &[&quoted_part(name)],
    )
}

/// The type a part names or holds; none when it is declared nowhere.
pub(super) fn type_of<'a>(
    names: &Names,
    declared: &Declared<'a>,
    looks: &Looks,
    part: Part<'a>,
    attribute: &str,
) -> Option<Type<'a>> {
    if part.node.get(attribute).is_none() {
        return Some(
            match part.node.child(&["complexType", "simpleType"], looks) {
                Some(node) => Type::Of(Part { node, ..part }),
                None => Type::Any,
            },
        );
    }
    let (ns, name) = named(names, declared, looks, part, attribute)?;
    match ns {
        xml::XSD if name == "anyType" => Some(Type::Any),
        // The types of the SOAP encoding that are those of XML Schema; its arrays are read as `anyType`.
        xml::XSD | xml::ENCODING11 | xml::ENCODING12 if simple::is_builtin(name) => {
            Some(Type::Builtin(name))
        }
        xml::ENCODING11 | xml::ENCODING12 => Some(Type::Any),
        _ => declared.types.get(&(ns, name)).copied().map(Type::Of),
    }
}

/// The name an attribute of a part gives, in the schema it is written in.
pub(super) fn named<'a>(
    names: &Names,
    declared: &Declared<'a>,
    looks: &Looks,
    part: Part<'a>,
    attribute: &str,
) -> Option<Name<'a>> {
    named_text(names, declared, looks, part, part.node.get(attribute)?)
}

fn named_text<'a>(
    names: &Names,
    declared: &Declared<'a>,
    looks: &Looks,
    part: Part<'a>,
    text: &'a str,
) -> Option<Name<'a>> {
    let (ns, local) = names.resolve(part.node, text, looks)?;
    let schema = declared.schemas.get(part.schema);
    match schema {
        Some(schema) if ns == xml::NONE && schema.adopted => Some((schema.target, local)),
        _ => Some((ns, local)),
    }
}
