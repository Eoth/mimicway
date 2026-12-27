//! The document as a tree, read from JSON or YAML under one bound: what a text of a few kilobytes unfolds to (a YAML
//! alias repeated a million times) is counted as it is built, and refused past `MAX_SIZE`.
use crate::i18n::tr;
use indexmap::IndexMap;
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::cell::Cell;

/// The bytes a document may hold once read: its texts, and `NODE_SIZE` for each value. The API takes bodies of 2 MiB,
/// which hold a few hundred thousand values at most.
pub(super) const MAX_SIZE: usize = 32 * 1024 * 1024;
const NODE_SIZE: usize = std::mem::size_of::<Node>();
/// The YAML reader holds the whole document as events, some hundred bytes each, before the first of them is counted
/// here: the characters that make them are counted first, a bracket for two. A real document has one every twelve bytes
/// or so.
const MARKS_PER_SIZE: usize = 160;
/// References that lead to a reference, before the last one is given up.
const MAX_REF_CHAIN: usize = 32;
const MAX_REF: usize = 1000;
/// What following a reference costs beside its length: each step of it is decoded, then searched.
const REF_LOOKS: usize = 20;

/// A value of the document. The members of an object keep the order of the document, so that a body reads like it.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Node {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    Text(String),
    List(Vec<Node>),
    Map(IndexMap<String, Node>),
}

/// What reading a document may cost in all, whoever reads it: members, items and characters looked at. A part of the
/// document that a thousand answers share by a reference is read, and paid, a thousand times.
pub(in crate::server) struct Looks(Cell<Option<usize>>);

impl Looks {
    pub(in crate::server) fn new(most: usize) -> Self {
        Self(Cell::new(Some(most)))
    }

    /// Whether `count` more could be paid. Once it could not, nothing can.
    pub(in crate::server) fn pay(&self, count: usize) -> bool {
        self.0
            .set(self.0.get().and_then(|left| left.checked_sub(count)));
        !self.spent()
    }

    pub(in crate::server) fn spent(&self) -> bool {
        self.0.get().is_none()
    }
}

impl Node {
    /// The values it holds, itself included, a long text counting for several.
    pub(super) fn weight(&self) -> usize {
        1 + match self {
            Node::Text(text) => text.len() / 16,
            Node::List(items) => items.iter().map(Node::weight).sum(),
            Node::Map(members) => members
                .iter()
                .map(|(key, value)| key.len() / 16 + value.weight())
                .sum(),
            _ => 0,
        }
    }

    /// The bytes `write_json` writes at least, escapes aside: known before they are written, since each level of a
    /// deep value moves it to the right.
    pub(super) fn json_size(&self, indent: usize) -> usize {
        let block = |inside: usize, count: usize| {
            let line = 2 * (indent + 1) + 2;
            2 + 2 * indent + inside + count * line
        };
        match self {
            Node::Text(text) => text.len() + 2,
            Node::List(items) => block(
                items.iter().map(|item| item.json_size(indent + 1)).sum(),
                items.len(),
            ),
            Node::Map(members) => block(
                members
                    .iter()
                    .map(|(key, value)| key.len() + 4 + value.json_size(indent + 1))
                    .sum(),
                members.len(),
            ),
            _ => 4,
        }
    }

    pub(super) fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(members) => members.get(key),
            _ => None,
        }
    }

    pub(super) fn members(&self) -> impl Iterator<Item = (&str, &Node)> {
        let members = match self {
            Node::Map(members) => Some(members),
            _ => None,
        };
        members
            .into_iter()
            .flatten()
            .map(|(key, node)| (key.as_str(), node))
    }

    pub(super) fn items(&self) -> &[Node] {
        match self {
            Node::List(items) => items,
            _ => &[],
        }
    }

    /// How many members or items it has.
    pub(super) fn len(&self) -> usize {
        match self {
            Node::Map(members) => members.len(),
            Node::List(items) => items.len(),
            _ => 0,
        }
    }

    pub(super) fn text(&self) -> Option<&str> {
        match self {
            Node::Text(text) => Some(text),
            _ => None,
        }
    }

    pub(super) fn number(&self) -> Option<f64> {
        match self {
            Node::Number(number) => number.as_f64(),
            _ => None,
        }
    }

    /// The value as JSON, its members and items on lines of their own.
    pub(super) fn write_json(&self, out: &mut String, indent: usize) {
        match self {
            Node::Null => out.push_str("null"),
            Node::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Node::Number(number) => out.push_str(&number.to_string()),
            Node::Text(text) => write_text(out, text),
            Node::List(items) => write_block(out, indent, ['[', ']'], items, |out, item| {
                item.write_json(out, indent + 1);
            }),
            Node::Map(members) => {
                write_block(out, indent, ['{', '}'], members, |out, (key, value)| {
                    write_text(out, key);
                    out.push_str(": ");
                    value.write_json(out, indent + 1);
                });
            }
        }
    }
}

pub(super) fn write_text(out: &mut String, text: &str) {
    out.push('"');
    out.push_str(&crate::engine::escape::Escaping::JsonString.apply(text));
    out.push('"');
}

/// Items between two brackets, one per line, `{}` or `[]` when there is none.
pub(super) fn write_block<T>(
    out: &mut String,
    indent: usize,
    [open, close]: [char; 2],
    items: impl IntoIterator<Item = T>,
    mut write: impl FnMut(&mut String, T),
) {
    out.push(open);
    let mut empty = true;
    for item in items {
        if !empty {
            out.push(',');
        }
        empty = false;
        new_line(out, indent + 1);
        write(out, item);
    }
    if !empty {
        new_line(out, indent);
    }
    out.push(close);
}

fn new_line(out: &mut String, indent: usize) {
    out.push('\n');
    for _ in 0..indent {
        out.push_str("  ");
    }
}

/// Reads a document, or says why it cannot be read.
pub(super) fn parse(text: &str, max_size: usize) -> Result<Node, String> {
    let size = Reader {
        left: &Cell::new(max_size),
    };
    let text = text.trim_start_matches('\u{feff}');
    let yaml = || {
        let marks: usize = text
            .bytes()
            .map(|byte| match byte {
                b'{' | b'[' => 2,
                b',' | b':' | b'-' | b'?' | b'\n' => 1,
                _ => 0,
            })
            .sum();
        if marks > max_size / MARKS_PER_SIZE {
            size.left.set(0);
            return Err(String::new());
        }
        size.deserialize(yaml_serde::Deserializer::from_str(text))
            .map_err(|e| e.to_string())
    };
    let read = if text.trim_start().starts_with('{') {
        let mut json = serde_json::Deserializer::from_str(text);
        size.deserialize(&mut json)
            .and_then(|node| json.end().map(|()| node))
            .map_err(|e| e.to_string())
            // YAML has braces too; the reason JSON gives is the one most documents need.
            .or_else(|reason| {
                let again = size.left.replace(max_size);
                yaml().map_err(|_| {
                    size.left.set(again.min(size.left.get()));
                    reason
                })
            })
    } else {
        yaml()
    };
    read.map_err(|reason| {
        if size.left.get() == 0 {
            too_large()
        } else {
            tr(
                "This document is neither valid JSON nor valid YAML: {0}",
                &[&reason],
            )
        }
    })
}

pub(in crate::server) fn too_large() -> String {
    tr(
        "This document is too large once its references are followed.",
        &[],
    )
}

#[derive(Clone, Copy)]
struct Reader<'a> {
    /// What is left of the bound; 0 once it is passed.
    left: &'a Cell<usize>,
}

impl Reader<'_> {
    fn take<E: de::Error>(self, text: usize) -> Result<(), E> {
        match self.left.get().checked_sub(NODE_SIZE + text) {
            Some(left) if left > 0 => {
                self.left.set(left);
                Ok(())
            }
            _ => {
                self.left.set(0);
                Err(E::custom("too large"))
            }
        }
    }
}

impl<'de> DeserializeSeed<'de> for Reader<'_> {
    type Value = Node;

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Node, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Reader<'_> {
    type Value = Node;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Node, E> {
        self.take(0).map(|()| Node::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Node, E> {
        self.visit_unit()
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Node, E> {
        self.take(0).map(|()| Node::Bool(value))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Node, E> {
        self.take(0).map(|()| Node::Number(value.into()))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Node, E> {
        self.take(0).map(|()| Node::Number(value.into()))
    }

    // Integers past 64 bits, which YAML hands over whole and JSON as the nearest number.
    fn visit_i128<E: de::Error>(self, value: i128) -> Result<Node, E> {
        self.visit_f64(value as f64)
    }

    fn visit_u128<E: de::Error>(self, value: u128) -> Result<Node, E> {
        self.visit_f64(value as f64)
    }

    // YAML has numbers JSON has not (`.nan`, `.inf`).
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Node, E> {
        self.take(0)
            .map(|()| serde_json::Number::from_f64(value).map_or(Node::Null, Node::Number))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Node, E> {
        self.take(value.len())
            .map(|()| Node::Text(value.to_string()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
        self.take(0)?;
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(self)? {
            items.push(item);
        }
        // A list of one item reserves room for four, a map likewise: a document may hold a million of them.
        items.shrink_to_fit();
        Ok(Node::List(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        self.take(0)?;
        let mut members = IndexMap::new();
        while let Some(key) = map.next_key_seed(self)? {
            // YAML reads the status of a response written without quotes (`200:`) as a number.
            let key = match key {
                Node::Text(text) => text,
                Node::Number(number) => number.to_string(),
                Node::Bool(value) => value.to_string(),
                Node::Null => "null".to_string(),
                Node::List(_) | Node::Map(_) => {
                    return Err(de::Error::custom("a key is not a text"));
                }
            };
            members.insert(key, map.next_value_seed(self)?);
        }
        members.shrink_to_fit();
        Ok(Node::Map(members))
    }
}

/// Where a `$ref` leads.
pub(super) enum Target<'a> {
    Found(&'a Node),
    /// Outside the document: never followed.
    Outside(&'a str),
    /// Nowhere, or to itself.
    Lost(&'a str),
}

/// Follows the `$ref` of a value, if it has one, through the references it leads to.
pub(super) fn follow<'a>(root: &'a Node, node: &'a Node, looks: &Looks) -> Target<'a> {
    let mut node = node;
    let mut last = "";
    for _ in 0..MAX_REF_CHAIN {
        let Some(reference) = node.get("$ref").and_then(Node::text) else {
            return Target::Found(node);
        };
        last = reference;
        match resolve(root, reference, looks) {
            Target::Found(target) => node = target,
            other => return other,
        }
    }
    Target::Lost(last)
}

/// The value a reference names: a JSON pointer (RFC 6901) in the fragment of a URL (RFC 3986). Each reference followed
/// is paid by its length; past what is left, it leads nowhere, and the reader stops.
pub(super) fn resolve<'a>(root: &'a Node, reference: &'a str, looks: &Looks) -> Target<'a> {
    let Some(pointer) = reference.strip_prefix('#') else {
        return Target::Outside(reference);
    };
    let is_pointer = pointer.is_empty() || pointer.starts_with('/');
    if !is_pointer || pointer.len() > MAX_REF || !looks.pay(REF_LOOKS + pointer.len()) {
        return Target::Lost(reference);
    }
    let mut node = root;
    for step in pointer.split('/').skip(1) {
        let step = crate::engine::matcher::url_decode(step)
            .replace("~1", "/")
            .replace("~0", "~");
        let next = match node {
            Node::Map(members) => members.get(&step),
            Node::List(items) => step.parse::<usize>().ok().and_then(|i| items.get(i)),
            _ => None,
        };
        match next {
            Some(next) => node = next,
            None => return Target::Lost(reference),
        }
    }
    Target::Found(node)
}
