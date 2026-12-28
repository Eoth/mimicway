//! What a mocked answer and the real one do not have in common (`server::api::drift`): the status, the format, the
//! fields and the type of their values. Never a value: the answers of a real service hold real people, and two answers
//! to the same request differ by their dates and identifiers without the mock being wrong. A field whose name is one
//! (`{"alice@example.com": …}`, an object with an entry for each identifier) is listed as `{*}`.
//!
//! What cannot be told is said, never taken for the same: see `Found::has_entries`.
//!
//! JSON and XML are read into one `Shape`. A place where one side says nothing (null, an empty list, an empty element)
//! is no difference: the answer that would tell is another one.
//!
//! The real answer is not trusted: it is read once, from its start to its end, straight into the shape, which stops at
//! `MAX_SHAPES` places.
use crate::engine::MatchEngine;
use quick_xml::events::Event;
use serde::Serialize;
use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// Differences listed for one answer; past them, their number only.
pub(super) const MAX_LISTED: usize = 50;
/// Characters of a path that are listed: the names come from the answer.
const MAX_PATH: usize = 200;
/// Elements within elements that are read; deeper ones are passed over. serde_json stops at 128 by itself.
const MAX_DEPTH: usize = 128;
/// Places of one body that are told apart. An answer has some hundreds; past this one it is not compared.
const MAX_SHAPES: usize = 20_000;
/// Fields that one side of an object has alone, past which they are listed as entries: they are then those of a table
/// more than names somebody chose.
const MAX_ALONE: usize = 20;
/// What is listed in the place of a name that is a value.
const ENTRY: &str = "{*}";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Object,
    List,
    Text,
    Number,
    Boolean,
}

/// The format of a body, as far as its fields can be compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Format {
    Empty,
    Json,
    Xml,
    Other,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub(super) enum Difference {
    Status {
        mock: u16,
        real: u16,
    },
    /// Their `Content-Type`, without its parameters; `None` when the answer has none.
    ContentType {
        mock: Option<String>,
        real: Option<String>,
    },
    Format {
        mock: Format,
        real: Format,
    },
    /// The real answer has this field, the mock has not.
    Missing {
        path: String,
    },
    /// The mock has this field, the real answer has not.
    Extra {
        path: String,
    },
    Type {
        path: String,
        mock: Vec<Kind>,
        real: Vec<Kind>,
    },
}

/// What is known of the values at one place of a body: of one value, or of every item of a list together.
#[derive(Debug, Default, PartialEq)]
struct Shape {
    /// Without null, which says nothing of the type.
    kinds: Vec<Kind>,
    /// The fields of an object, the elements of an element and its attributes (`@name`).
    fields: BTreeMap<String, Shape>,
    items: Option<Box<Shape>>,
}

/// Whether the name of a field is an identifier, a number, a date or an address: the same object may have another one at
/// its next call.
fn is_entry(name: &str) -> bool {
    let name = name.strip_prefix('@').unwrap_or(name);
    let digits = name.bytes().filter(u8::is_ascii_digit).count();
    name.len() > 80
        || digits > 3
        || (digits > 2 && name.contains('-'))
        || name.contains('@')
        || name.starts_with(|c: char| c.is_ascii_digit())
}

/// Whether the name of a field may be a value, so that it is not listed: an entry, or words with anything between them
/// that a name chosen for a program has not. A word is taken for a name: nothing tells a user name from the one of a
/// field.
fn is_hidden(name: &str) -> bool {
    let is_of_a_name = |c: char| c.is_alphanumeric() || "_-.:$#@".contains(c);
    is_entry(name) || !name.chars().all(is_of_a_name)
}

/// A body holds more places than are told apart.
#[derive(Debug)]
struct TooMany;

impl Shape {
    fn is(&mut self, kind: Kind) {
        if let Err(at) = self.kinds.binary_search(&kind) {
            self.kinds.insert(at, kind);
        }
    }

    /// The field of that name, made when it is a new one, which takes one of the places `left`.
    fn field(&mut self, name: &str, left: &mut usize) -> Result<&mut Shape, TooMany> {
        if !self.fields.contains_key(name) {
            *left = left.checked_sub(1).ok_or(TooMany)?;
            self.fields.insert(name.to_string(), Shape::default());
        }
        self.fields.get_mut(name).ok_or(TooMany)
    }

    fn join(&mut self, other: Shape) {
        other.kinds.into_iter().for_each(|kind| self.is(kind));
        for (name, field) in other.fields {
            self.fields.entry(name).or_default().join(field);
        }
        if let Some(items) = other.items {
            self.items.get_or_insert_default().join(*items);
        }
    }

    /// An XML document: an element has its attributes (`@name`) and is an object of its elements, a text when it has
    /// text and none. `None` when it is not well formed.
    fn of_xml(body: &str, left: &mut usize) -> Result<Option<Self>, TooMany> {
        let mut root = Shape::default();
        let mut reader = quick_xml::Reader::from_str(body);
        let read = root.elements(&mut reader, 0, left)?;
        Ok((read.is_some() && !root.fields.is_empty()).then_some(root))
    }

    /// What is inside an element, up to its end.
    fn elements(
        &mut self,
        reader: &mut quick_xml::Reader<&[u8]>,
        depth: usize,
        left: &mut usize,
    ) -> Result<Option<()>, TooMany> {
        // Beside elements, text is what their layout or a mixed content leaves.
        let (mut has_text, mut has_elements) = (false, false);
        loop {
            let Ok(event) = reader.read_event() else {
                return Ok(None);
            };
            match event {
                Event::Start(e) => {
                    has_elements = true;
                    if depth == MAX_DEPTH {
                        if reader.read_to_end(e.name()).is_err() {
                            return Ok(None);
                        }
                        continue;
                    }
                    let Some(element) = self.element(&e, left)? else {
                        return Ok(None);
                    };
                    if element.elements(reader, depth + 1, left)?.is_none() {
                        return Ok(None);
                    }
                }
                Event::Empty(e) => {
                    has_elements = true;
                    if depth < MAX_DEPTH && self.element(&e, left)?.is_none() {
                        return Ok(None);
                    }
                }
                Event::End(_) => {
                    if has_text && !has_elements {
                        self.is(Kind::Text);
                    }
                    return Ok(Some(()));
                }
                Event::Eof => return Ok((depth == 0).then_some(())),
                Event::Text(text) if text.trim().is_empty() => {}
                Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) => {
                    // Text belongs to an element.
                    if depth == 0 {
                        return Ok(None);
                    }
                    has_text = true;
                }
                _ => {}
            }
        }
    }

    fn element(
        &mut self,
        e: &quick_xml::events::BytesStart<'_>,
        left: &mut usize,
    ) -> Result<Option<&mut Shape>, TooMany> {
        self.is(Kind::Object);
        let element = self.field(MatchEngine::local_name_ref(e), left)?;
        for attribute in e.attributes() {
            let Ok(attribute) = attribute else {
                return Ok(None);
            };
            let name: &str = attribute.key.as_ref();
            // Prefixes and schema locations are how the document is written, not what it says.
            let written = ["xmlns", "xsi:"];
            if written.iter().any(|prefix| name.starts_with(prefix)) {
                continue;
            }
            let local = name.rsplit(':').next().unwrap_or(name);
            element.field(&format!("@{local}"), left)?.is(Kind::Text);
        }
        Ok(Some(element))
    }

    /// Whether nothing is known of the values here.
    fn is_silent(&self) -> bool {
        self.kinds.is_empty() && self.fields.is_empty()
    }
}

/// Reads a JSON value into the shape: no tree of its values is made.
struct Reading<'s> {
    shape: &'s mut Shape,
    left: &'s mut usize,
    too_many: &'s mut bool,
}

impl<'de> DeserializeSeed<'de> for Reading<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Reading<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        self.shape.is(Kind::Boolean);
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        self.shape.is(Kind::Number);
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        self.shape.is(Kind::Number);
        Ok(())
    }
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        self.shape.is(Kind::Number);
        Ok(())
    }
    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        self.shape.is(Kind::Text);
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
        self.shape.is(Kind::List);
        loop {
            let reading = Reading {
                shape: self.shape.items.get_or_insert_default(),
                left: self.left,
                too_many: self.too_many,
            };
            if items.next_element_seed(reading)?.is_none() {
                return Ok(());
            }
        }
    }
    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<(), A::Error> {
        self.shape.is(Kind::Object);
        while let Some(name) = fields.next_key::<Cow<'_, str>>()? {
            let Ok(shape) = self.shape.field(&name, self.left) else {
                *self.too_many = true;
                return Err(serde::de::Error::custom("too many fields"));
            };
            fields.next_value_seed(Reading {
                shape,
                left: self.left,
                too_many: self.too_many,
            })?;
        }
        Ok(())
    }
}

/// A body as it is compared.
pub(super) struct Body {
    pub format: Format,
    /// It has more fields than are told apart: its format alone is known.
    pub is_too_varied: bool,
    shape: Shape,
}

impl Body {
    pub fn read(body: &[u8]) -> Self {
        let of = |format, shape| Self {
            format,
            is_too_varied: false,
            shape,
        };
        let too_varied = |format| Self {
            format,
            is_too_varied: true,
            shape: Shape::default(),
        };
        // An encoding of one byte for each character: whichever it is, the names of the fields are most often ASCII.
        let text = match std::str::from_utf8(body) {
            Ok(text) => Cow::Borrowed(text),
            Err(_) => Cow::Owned(body.iter().map(|byte| char::from(*byte)).collect()),
        };
        let text = text.trim_start_matches('\u{feff}').trim();
        let mut left = MAX_SHAPES;
        match text.bytes().next() {
            None => of(Format::Empty, Shape::default()),
            // A word or a number alone is text as much as JSON.
            Some(b'{' | b'[') => {
                let (mut shape, mut too_many) = (Shape::default(), false);
                let mut json = serde_json::Deserializer::from_str(text);
                let reading = Reading {
                    shape: &mut shape,
                    left: &mut left,
                    too_many: &mut too_many,
                };
                let read = reading.deserialize(&mut json).and_then(|()| json.end());
                match read {
                    Ok(()) => of(Format::Json, shape),
                    Err(_) if too_many => too_varied(Format::Json),
                    Err(_) => of(Format::Other, Shape::default()),
                }
            }
            Some(b'<') => match Shape::of_xml(text, &mut left) {
                Ok(Some(shape)) => of(Format::Xml, shape),
                Ok(None) => of(Format::Other, Shape::default()),
                Err(TooMany) => too_varied(Format::Xml),
            },
            Some(_) => of(Format::Other, Shape::default()),
        }
    }
}

/// `application/json` of `Application/JSON; charset=utf-8`.
pub(super) fn media_type(content_type: &str) -> String {
    let essence = content_type.split(';').next().unwrap_or_default();
    essence.trim().to_ascii_lowercase()
}

/// Differences, the first ones listed and all of them counted.
#[derive(Debug, Default)]
pub(super) struct Found {
    pub listed: Vec<Difference>,
    pub count: usize,
    /// The two answers have entries of other names in one object (`is_entry`): they were compared all together, and
    /// nothing says that their names should have been the same.
    pub has_entries: bool,
}

impl Found {
    pub fn push(&mut self, difference: impl FnOnce() -> Difference) {
        self.count += 1;
        if self.listed.len() < MAX_LISTED {
            self.listed.push(difference());
        }
    }
}

/// Adds the differences of two bodies: of each object, the fields the mock has alone, then those the real one has alone,
/// then what is inside those they share.
pub(super) fn of_bodies(mock: Body, real: Body, found: &mut Found) {
    if mock.format != real.format {
        found.push(|| Difference::Format {
            mock: mock.format,
            real: real.format,
        });
    } else if !mock.is_too_varied && !real.is_too_varied {
        let (mut mock, mut real) = (mock.shape, real.shape);
        compare(&mut mock, &mut real, &mut String::new(), found);
    }
}

fn compare(mock: &mut Shape, real: &mut Shape, path: &mut String, found: &mut Found) {
    if mock.is_silent() || real.is_silent() {
        return;
    }
    let both_said = !mock.kinds.is_empty() && !real.kinds.is_empty();
    if both_said && !mock.kinds.iter().any(|kind| real.kinds.contains(kind)) {
        found.push(|| Difference::Type {
            path: shortened(path),
            mock: mock.kinds.clone(),
            real: real.kinds.clone(),
        });
    }
    let length = path.len();
    let both_objects = mock.kinds.contains(&Kind::Object) && real.kinds.contains(&Kind::Object);
    // The attributes of an element are there whatever it holds.
    let is_compared = |name: &String| both_objects || name.starts_with('@');
    let alone = |one: &Shape, other: &Shape| -> Vec<String> {
        let names = one.fields.iter().filter(|(name, field)| {
            is_compared(name) && !field.is_silent() && !other.fields.contains_key(*name)
        });
        names.map(|(name, _)| name.clone()).collect()
    };
    let (mut only_mock, mut only_real) = (alone(mock, real), alone(real, mock));
    if only_mock.iter().any(|name| is_entry(name)) && only_real.iter().any(|name| is_entry(name)) {
        found.has_entries = true;
        let together = |shape: &mut Shape, names: &mut Vec<String>| {
            let mut entry = Shape::default();
            for name in names.extract_if(.., |name| is_entry(name)) {
                entry.join(shape.fields.remove(&name).unwrap_or_default());
            }
            entry
        };
        let (mut mock, mut real) = (
            together(mock, &mut only_mock),
            together(real, &mut only_real),
        );
        in_field(path, ENTRY, |path| {
            compare(&mut mock, &mut real, path, found)
        });
    }
    for (names, difference) in [
        (
            only_mock,
            (|path| Difference::Extra { path }) as fn(String) -> Difference,
        ),
        (only_real, |path| Difference::Missing { path }),
    ] {
        let are_many = names.len() > MAX_ALONE;
        let mut is_entry_said = false;
        for name in names {
            let is_entry = are_many || is_hidden(&name);
            // One line for all those that are not named.
            if is_entry && std::mem::replace(&mut is_entry_said, true) {
                continue;
            }
            in_field(path, if is_entry { ENTRY } else { &name }, |path| {
                found.push(|| difference(shortened(path)));
            });
        }
    }
    let real = &mut *real;
    for (name, mock) in &mut mock.fields {
        if is_compared(name)
            && let Some(real) = real.fields.get_mut(name)
        {
            let shown = if is_hidden(name) { ENTRY } else { name };
            in_field(path, shown, |path| compare(mock, real, path, found));
        }
    }
    if let (Some(mock), Some(real)) = (&mut mock.items, &mut real.items) {
        path.push_str("[]");
        compare(mock, real, path, found);
        path.truncate(length);
    }
}

/// Runs `with` on the path of a field of what `path` leads to.
fn in_field(path: &mut String, name: &str, with: impl FnOnce(&mut String)) {
    let length = path.len();
    if !path.is_empty() {
        path.push('.');
    }
    path.push_str(name);
    with(path);
    path.truncate(length);
}

fn shortened(path: &str) -> String {
    match path.char_indices().nth(MAX_PATH) {
        Some((end, _)) => format!("{}…", &path[..end]),
        None => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::{Value, json};

    fn differences(mock: &str, real: &str) -> Vec<Difference> {
        let found = found(mock, real);
        assert!(!found.has_entries);
        found.listed
    }

    fn found(mock: &str, real: &str) -> Found {
        let mut found = Found::default();
        let (mock, real) = (Body::read(mock.as_bytes()), Body::read(real.as_bytes()));
        of_bodies(mock, real, &mut found);
        assert_eq!(found.count.min(MAX_LISTED), found.listed.len());
        found
    }

    fn missing(path: &str) -> Difference {
        Difference::Missing { path: path.into() }
    }

    fn extra(path: &str) -> Difference {
        Difference::Extra { path: path.into() }
    }

    fn types(path: &str, mock: Kind, real: Kind) -> Difference {
        Difference::Type {
            path: path.into(),
            mock: vec![mock],
            real: vec![real],
        }
    }

    #[test]
    fn a_field_added_removed_or_of_another_type_is_named_by_its_path() {
        let mock =
            r#"{"id": 1, "customer": {"name": "A", "since": "2020"}, "lines": [{"sku": "x"}]}"#;
        let real = r#"{"id": "1", "customer": {"name": "B", "vat": true}, "lines": [{"sku": "y", "qty": 2}, {"sku": "z"}]}"#;
        assert_eq!(
            differences(mock, real),
            [
                extra("customer.since"),
                missing("customer.vat"),
                types("id", Kind::Number, Kind::Text),
                missing("lines[].qty"),
            ]
        );
        assert_eq!(
            differences("[]", "{}"),
            [types("", Kind::List, Kind::Object)]
        );
    }

    #[test]
    fn other_values_null_and_empty_lists_are_no_difference() {
        let mock = r#"{"id": 1, "at": "2020", "tags": [], "next": null, "lines": [{"n": 1}]}"#;
        let real = r#"{"at": "2026", "id": 2.5, "tags": ["a"], "next": {"id": 1}, "lines": null}"#;
        assert_eq!(differences(mock, real), []);
        assert_eq!(differences(r#"{"a": null}"#, "{}"), []);
        // Items of several types on one side only.
        assert_eq!(differences("[1]", r#"[1, "a"]"#), []);
    }

    #[test]
    fn xml_is_compared_by_its_elements_and_attributes_whatever_its_prefixes_and_layout() {
        let mock = r#"<s:Envelope xmlns:s="a"><s:Body><order id="1"><total>3</total><note/></order></s:Body></s:Envelope>"#;
        let same = "<?xml version=\"1.0\"?>\n<Envelope xmlns=\"a\">\n  <Body>\n    <order id=\"2\"><total>&lt;</total><note>x</note></order>\n  </Body>\n</Envelope>";
        assert_eq!(differences(mock, same), []);
        let real = r#"<Envelope><Body><order ref="1"><total><amount>3</amount></total></order><order><paid>1</paid></order></Body></Envelope>"#;
        assert_eq!(
            differences(mock, real),
            [
                extra("Envelope.Body.order.@id"),
                missing("Envelope.Body.order.@ref"),
                missing("Envelope.Body.order.paid"),
                types("Envelope.Body.order.total", Kind::Text, Kind::Object),
            ]
        );
    }

    #[test]
    fn text_beside_elements_says_nothing_wherever_it_is() {
        for mixed in ["<b>t<i>1</i></b>", "<b><i>1</i>t</b>"] {
            assert_eq!(
                differences("<b>t</b>", mixed),
                [types("b", Kind::Text, Kind::Object)]
            );
        }
    }

    #[test]
    fn an_attribute_is_told_whatever_its_element_holds() {
        assert_eq!(
            differences("<t cur=\"E\">3</t>", "<t>3</t>"),
            [extra("t.@cur")]
        );
        assert_eq!(
            differences("<t>3</t>", "<t cur=\"E\"/>"),
            [missing("t.@cur")]
        );
    }

    #[test]
    fn a_name_that_is_a_value_is_not_shown() {
        let people = |names: &[&str]| {
            let people = names
                .iter()
                .map(|name| (name.to_string(), json!({"age": 3})));
            json!({"people": people.collect::<serde_json::Map<_, _>>()}).to_string()
        };
        for name in [
            "alice.martin@example.com",
            "123",
            "2026-12-28",
            "f47ac10b-58cc-4372-a567-0e02b2c3d479",
            "FR7630006000011234567890189",
            "AB-123-CD",
        ] {
            let nobody = "{\"people\": {}}";
            assert_eq!(
                differences(nobody, &people(&[name])),
                [missing("people.{*}")]
            );
            assert_eq!(
                differences(nobody, &people(&[name, "9"])),
                [missing("people.{*}")]
            );
            // Another entry with the same fields is no difference, which is said; one with others is.
            let others = found(&people(&["1"]), &people(&[name, "2"]));
            assert!(others.has_entries && others.count == 0);
            let others = found(r#"{"people": {"9": {"name": "x"}}}"#, &people(&[name]));
            assert!(others.has_entries);
            assert_eq!(
                others.listed,
                [extra("people.{*}.name"), missing("people.{*}.age")]
            );
            // The same one is itself.
            assert_eq!(differences(&people(&[name]), &people(&[name])), []);
        }
        // Words between spaces may be a person: not listed, and still not the same.
        assert_eq!(
            differences(&people(&["First Name"]), &people(&["Alice Martin"])),
            [extra("people.{*}"), missing("people.{*}")]
        );
        for name in ["address_line_1", "@id", "$ref", "ns:name", "été", "sha256"] {
            assert_eq!(
                differences("{}", &json!({ name: 1 }).to_string()),
                [missing(name)]
            );
        }
    }

    /// An export of many columns: a field gone, a new one or one of another type is told, whatever their number.
    #[test]
    fn a_change_among_many_fields_is_told() {
        let word = |at: usize| {
            let letter = |at: usize| char::from(b'a' + (at % 26) as u8);
            format!("{}{}", letter(at / 26), letter(at))
        };
        let row = |from: usize, to: usize| -> serde_json::Map<String, Value> {
            (from..to).map(|at| (word(at), json!(1))).collect()
        };
        let text = |row: &serde_json::Map<String, Value>| json!(row).to_string();
        let mock = row(0, 120);
        assert_eq!(
            differences(&text(&mock), &text(&row(2, 121))),
            [extra("aa"), extra("ab"), missing(&word(120))]
        );
        let mut other = mock.clone();
        other["cc"] = json!("x");
        assert_eq!(
            differences(&text(&mock), &text(&other)),
            [types("cc", Kind::Number, Kind::Text)]
        );
        // Many that one side has alone are entries more than fields: one line for all.
        assert_eq!(
            differences(&text(&row(0, 2)), &text(&row(0, 500))),
            [missing("{*}")]
        );
    }

    /// The largest answers that are read, made to cost the most: each is read in the time of any other of its length, and
    /// told apart in a bounded number of places.
    #[test]
    fn answers_made_to_exhaust_the_memory_are_not_compared() {
        // Few names at each place, and more places than are told apart.
        let mut deep = String::new();
        for at in 0..50_000_u32 {
            let name = |place: u32| char::from(b'a' + (at >> (place * 4) & 15) as u8);
            let (a, b, c, d) = (name(3), name(2), name(1), name(0));
            deep.push_str(&format!(r#"{{"{a}":{{"{b}":{{"{c}":{{"{d}":0}}}}}}}},"#));
        }
        let deep = format!("[{deep}0]");
        let read = Body::read(deep.as_bytes());
        assert_eq!((read.format, read.is_too_varied), (Format::Json, true));
        assert_eq!(differences(&deep, "[{\"a\": \"b\"}]"), []);
    }

    #[test]
    fn two_formats_are_one_difference() {
        let formats = |mock, real| vec![Difference::Format { mock, real }];
        assert_eq!(
            differences("{}", "<a/>"),
            formats(Format::Json, Format::Xml)
        );
        assert_eq!(differences("{}", " "), formats(Format::Json, Format::Empty));
        assert_eq!(
            differences("{}", "{\"a\": "),
            formats(Format::Json, Format::Other)
        );
        // Neither is read further.
        assert_eq!(differences("<p>a<br>", "plain"), []);
    }

    #[test]
    fn documents_made_to_exhaust_the_stack_are_read_or_passed_over() {
        let nested = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
        assert_eq!(Body::read(nested(100_000).as_bytes()).format, Format::Xml);
        assert_eq!(differences(&nested(100_000), &nested(50_000)), []);
        let lists = "[".repeat(100_000);
        assert_eq!(Body::read(lists.as_bytes()).format, Format::Other);
        assert_eq!(Body::read(b"<a></b>").format, Format::Other);
        assert_eq!(Body::read(b"<a/>text").format, Format::Other);
        assert_eq!(Body::read(b"\xff\xfe").format, Format::Other);
        assert_eq!(Body::read(b"{\"nom\": \"\xe9\"}").format, Format::Json);
        assert_eq!(Body::read(b"123").format, Body::read(b"abc").format);
    }

    #[test]
    fn a_long_name_is_shortened() {
        let nested = |last: Value| {
            let name = "é".repeat(30);
            (0..10).fold(last, |inside, _| json!({ name.as_str(): inside }))
        };
        let (mock, real) = (nested(json!({})), nested(json!({"a": 1})));
        let [Difference::Missing { path }] = &differences(&mock.to_string(), &real.to_string())[..]
        else {
            panic!("one field is missing");
        };
        assert_eq!(path.chars().count(), MAX_PATH + 1);
    }

    #[test]
    fn a_media_type_is_compared_without_its_parameters() {
        assert_eq!(
            media_type("Application/JSON; charset=utf-8"),
            "application/json"
        );
        assert_eq!(media_type(""), "");
    }

    /// JSON whose objects have at least a field, so that each value can be changed at a path of its own.
    fn document() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            any::<i32>().prop_map(|n| json!(n)),
            "[a-z]{0,4}".prop_map(|s| json!(s)),
            any::<bool>().prop_map(|b| json!(b)),
        ];
        let leaf = leaf.prop_recursive(4, 24, 4, |inner| {
            prop::collection::btree_map("[a-d]", inner, 1..4).prop_map(|fields| json!(fields))
        });
        prop::collection::btree_map("[a-d]", leaf, 1..4).prop_map(|fields| json!(fields))
    }

    /// The paths of the fields of a document, as this module writes them, with the keys that lead to them.
    fn paths(value: &Value, at: &[String], all: &mut Vec<Vec<String>>) {
        let Value::Object(fields) = value else { return };
        for (name, value) in fields {
            let mut path = at.to_vec();
            path.push(name.clone());
            all.push(path.clone());
            paths(value, &path, all);
        }
    }

    fn holder<'v>(value: &'v mut Value, path: &[String]) -> &'v mut serde_json::Map<String, Value> {
        let holder = path[..path.len() - 1]
            .iter()
            .fold(value, |value, name| &mut value[name]);
        holder.as_object_mut().unwrap()
    }

    fn kind_of(value: &Value) -> Kind {
        match value {
            Value::Bool(_) => Kind::Boolean,
            Value::Number(_) => Kind::Number,
            Value::String(_) => Kind::Text,
            Value::Array(_) => Kind::List,
            _ => Kind::Object,
        }
    }

    proptest! {
        #![proptest_config(crate::test_seed::config(256, 0x6d6f_636b_2e64_7269))]

        /// One change of one field is that difference, and no other, in either direction.
        #[test]
        fn one_change_is_one_difference(document in document(), pick in any::<prop::sample::Index>()) {
            let mut all = Vec::new();
            paths(&document, &[], &mut all);
            let path = &all[pick.index(all.len())];
            let dotted = path.join(".");
            let name = path.last().unwrap();
            let text = document.to_string();

            let mut without = document.clone();
            let removed = holder(&mut without, path).remove(name).unwrap();
            prop_assert_eq!(differences(&without.to_string(), &text), [missing(&dotted)]);
            prop_assert_eq!(differences(&text, &without.to_string()), [extra(&dotted)]);

            let mut other = document.clone();
            holder(&mut other, path).insert(name.clone(), json!([1]));
            prop_assert_eq!(
                differences(&text, &other.to_string()),
                [types(&dotted, kind_of(&removed), Kind::List)]
            );

            let mut unknown = document.clone();
            holder(&mut unknown, path).insert(name.clone(), Value::Null);
            prop_assert_eq!(differences(&text, &unknown.to_string()), []);
            prop_assert_eq!(differences(&text, &text), []);
        }
    }
}
