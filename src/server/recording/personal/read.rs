//! Where each field of a text stands: the names it is under and the place of its value in the bytes, for a JSON text, an
//! XML or HTML one, and the pairs of a form. Nothing is written again from what is read here, so a text that breaks the
//! rules of its format is no error: what is read of it is only less.
//!
//! Every text is read once, from its start to its end, without recursion: a backend chooses its depth.
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

/// Elements left open that a closing tag looks through for its own, so that a text of closing tags without an opening
/// one costs its length.
const MAX_LOOKED_THROUGH: usize = 32;
/// HTML elements that nothing closes.
const VOID_ELEMENTS: [&str; 8] = ["area", "br", "col", "hr", "img", "input", "link", "meta"];

/// A text as it reads, with where each of its bytes stands in the text it comes from.
#[derive(Debug, Clone)]
pub(super) struct Decoded<'a> {
    pub text: Cow<'a, str>,
    start: usize,
    /// The place of each byte then that of the end, when something was escaped.
    places: Option<Vec<u32>>,
}

impl<'a> Decoded<'a> {
    pub fn plain(source: &'a str, range: Range<usize>) -> Self {
        Self {
            start: range.start,
            text: Cow::Borrowed(&source[range]),
            places: None,
        }
    }

    /// `source[range]` with each piece that `escape` knows, at one of the bytes `signs`, read as what it says: `escape`
    /// gives the characters and the length of the piece.
    fn unescaped(
        source: &'a str,
        range: Range<usize>,
        signs: &[u8],
        escape: fn(&str) -> Option<(Unescaped, usize)>,
    ) -> Self {
        let raw = &source[range.clone()];
        if !raw.bytes().any(|b| signs.contains(&b)) {
            return Self::plain(source, range);
        }
        let mut text = Vec::with_capacity(raw.len());
        let mut places = Vec::with_capacity(raw.len() + 1);
        let mut at = 0;
        while at < raw.len() {
            let byte = raw.as_bytes()[at];
            let read = signs.contains(&byte).then(|| escape(&raw[at..])).flatten();
            let place = (range.start + at) as u32;
            match read {
                Some((Unescaped::Char(c), length)) => {
                    let mut bytes = [0; 4];
                    for b in c.encode_utf8(&mut bytes).bytes() {
                        text.push(b);
                        places.push(place);
                    }
                    at += length;
                }
                Some((Unescaped::Byte(b), length)) => {
                    text.push(b);
                    places.push(place);
                    at += length;
                }
                None => {
                    text.push(byte);
                    places.push(place);
                    at += 1;
                }
            }
        }
        places.push(range.end as u32);
        // Bytes that make no text (`%FF`): read as written, or their places would no longer be theirs.
        match String::from_utf8(text) {
            Ok(text) => Self {
                text: Cow::Owned(text),
                start: range.start,
                places: Some(places),
            },
            Err(_) => Self::plain(source, range),
        }
    }

    /// The place in the source of a range of this text.
    pub fn place(&self, range: Range<usize>) -> Range<usize> {
        match &self.places {
            Some(places) => places[range.start] as usize..places[range.end] as usize,
            None => self.start + range.start..self.start + range.end,
        }
    }
}

enum Unescaped {
    Char(char),
    Byte(u8),
}

/// How a value is written, which says what may take its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Written {
    /// Between quotes, or as the text of an element.
    Text,
    /// A JSON number.
    Number,
    /// A value of a form.
    Form,
    /// A part of an address: a segment of its path, or a value of its query.
    Address,
}

/// Something that holds fields: a JSON object or list, an XML element.
#[derive(Debug)]
pub(super) struct Holder<'a> {
    pub parent: usize,
    /// Empty for an item of a list, which has no name.
    pub name: Cow<'a, str>,
}

#[derive(Debug)]
pub(super) struct Leaf<'a> {
    /// The holder it is in, by its number.
    pub parent: usize,
    pub name: Cow<'a, str>,
    pub value: Decoded<'a>,
    pub written: Written,
    /// The element whose text this is.
    pub element: Option<usize>,
    /// It is the name of a field, which may be a value itself (`{"someone@example.com": …}`).
    pub is_name: bool,
}

/// The fields of a text, in their order. The first holder is the text itself, its own parent.
#[derive(Debug)]
pub(super) struct Fields<'a> {
    pub holders: Vec<Holder<'a>>,
    pub leaves: Vec<Leaf<'a>>,
    /// They are those of a request, not of a text.
    pub asked: bool,
}

impl<'a> Fields<'a> {
    pub fn new() -> Self {
        Self {
            holders: vec![Holder {
                parent: 0,
                name: Cow::Borrowed(""),
            }],
            leaves: Vec::new(),
            asked: false,
        }
    }

    pub fn hold(&mut self, parent: usize, name: Cow<'a, str>) -> usize {
        self.holders.push(Holder { parent, name });
        self.holders.len() - 1
    }

    fn leaf(&mut self, parent: usize, name: Cow<'a, str>, value: Decoded<'a>, written: Written) {
        self.leaves.push(Leaf {
            parent,
            name,
            value,
            written,
            element: None,
            is_name: false,
        });
    }
}

fn hexadecimal(digits: Option<&str>) -> Option<u32> {
    let digits = digits.filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))?;
    u32::from_str_radix(digits, 16).ok()
}

fn json_escape(text: &str) -> Option<(Unescaped, usize)> {
    let simple = |c| Some((Unescaped::Char(c), 2));
    match text.as_bytes().get(1)? {
        b'n' => simple('\n'),
        b't' => simple('\t'),
        b'r' => simple('\r'),
        b'b' => simple('\u{8}'),
        b'f' => simple('\u{c}'),
        b'u' => {
            let high = hexadecimal(text.get(2..6))?;
            if let Some(c) = char::from_u32(high) {
                return Some((Unescaped::Char(c), 6));
            }
            // A character past U+FFFF is written as two halves.
            let low = hexadecimal(text.get(6..12)?.strip_prefix("\\u"))?;
            let halves = [high as u16, low as u16];
            let c = char::decode_utf16(halves).next()?.ok()?;
            Some((Unescaped::Char(c), 12))
        }
        b @ (b'"' | b'\\' | b'/') => simple(char::from(*b)),
        _ => None,
    }
}

fn xml_escape(text: &str) -> Option<(Unescaped, usize)> {
    // Among its first characters alone: a text of `&` is read once.
    let end = text.bytes().take(12).position(|b| b == b';')?;
    let name = &text[1..end];
    let c = match name {
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "amp" => '&',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(digits) => hexadecimal(Some(digits))?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some((Unescaped::Char(c), end + 1))
}

fn form_escape(text: &str) -> Option<(Unescaped, usize)> {
    if text.starts_with('+') {
        return Some((Unescaped::Byte(b' '), 1));
    }
    let byte = hexadecimal(text.get(1..3))?;
    Some((Unescaped::Byte(byte as u8), 3))
}

/// The fields of a JSON text, or of several one after the other.
pub(super) fn json(text: &str) -> Fields<'_> {
    struct Open {
        holder: usize,
        object: bool,
    }
    let bytes = text.as_bytes();
    let mut fields = Fields::new();
    let mut open: Vec<Open> = Vec::new();
    // The name just read, whose value comes next.
    let mut name: Option<Cow<str>> = None;
    let mut at = 0;
    while at < bytes.len() {
        let parent = open.last().map_or(0, |o| o.holder);
        match bytes[at] {
            sign @ (b'{' | b'[') => {
                let holder = fields.hold(parent, name.take().unwrap_or_default());
                let object = sign == b'{';
                open.push(Open { holder, object });
                at += 1;
            }
            b'}' | b']' => {
                open.pop();
                name = None;
                at += 1;
            }
            b',' => {
                name = None;
                at += 1;
            }
            b'"' => {
                let start = at + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end] != b'"' {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                // Cut in the middle of a text, or of one of its escapes.
                if end >= bytes.len() {
                    break;
                }
                let value = Decoded::unescaped(text, start..end, b"\\", json_escape);
                at = end + 1;
                let after = bytes[at..].iter().position(|b| !b.is_ascii_whitespace());
                let is_name = open.last().is_some_and(|o| o.object)
                    && name.is_none()
                    && after.is_some_and(|after| bytes[at + after] == b':');
                if is_name {
                    name = Some(value.text.clone());
                    fields.leaf(parent, Cow::Borrowed(""), value, Written::Text);
                    if let Some(leaf) = fields.leaves.last_mut() {
                        leaf.is_name = true;
                    }
                } else {
                    let name = name.take().unwrap_or_default();
                    fields.leaf(parent, name, value, Written::Text);
                }
            }
            b'-' | b'0'..=b'9' => {
                let of_number =
                    |b: &u8| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E');
                let length = bytes[at..].iter().position(|b| !of_number(b));
                let end = length.map_or(bytes.len(), |length| at + length);
                let value = Decoded::plain(text, at..end);
                let name = name.take().unwrap_or_default();
                fields.leaf(parent, name, value, Written::Number);
                at = end;
            }
            _ => at += 1,
        }
    }
    fields
}

/// The name of an element or of an attribute without its prefix.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The fields of an XML or HTML text: its attributes, and the texts of its elements, each piece apart.
pub(super) fn xml(text: &str) -> Fields<'_> {
    let mut fields = Fields::new();
    // The elements open, by their name as written, with their holder.
    let mut open: Vec<(&str, usize)> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if !rest.starts_with('<') {
            let end = rest.find('<').map_or(text.len(), |length| at + length);
            let value = Decoded::unescaped(text, at..end, b"&", xml_escape);
            text_of(&mut fields, &open, value);
            at = end;
            continue;
        }
        let past = |sign: &str| rest.find(sign).map_or(text.len(), |n| at + n + sign.len());
        if let Some(inside) = rest.strip_prefix("<![CDATA[") {
            let start = text.len() - inside.len();
            let end = inside.find("]]>").map_or(text.len(), |n| start + n);
            text_of(&mut fields, &open, Decoded::plain(text, start..end));
            at = (end + 3).min(text.len());
        } else if rest.starts_with("<!--") {
            at = past("-->");
        } else if rest.starts_with("<?") {
            at = past("?>");
        } else if let Some(name) = rest.strip_prefix("</") {
            let name = name.split('>').next().unwrap_or_default().trim_end();
            let looked = open.iter().rev().take(MAX_LOOKED_THROUGH);
            if let Some(above) = looked.map(|(n, _)| *n).position(|n| n == name) {
                open.truncate(open.len() - above - 1);
            }
            at = past(">");
        } else {
            at = tag(text, at, &mut fields, &mut open);
        }
    }
    fields
}

fn text_of<'a>(fields: &mut Fields<'a>, open: &[(&str, usize)], value: Decoded<'a>) {
    if value.text.trim().is_empty() {
        return;
    }
    let element = open.last().map_or(0, |(_, holder)| *holder);
    let holder = &fields.holders[element];
    let (parent, name) = (holder.parent, holder.name.clone());
    fields.leaf(parent, name, value, Written::Text);
    if let Some(leaf) = fields.leaves.last_mut() {
        leaf.element = Some(element);
    }
}

/// Reads the opening tag at `start`, and gives the place after it.
fn tag<'a>(
    text: &'a str,
    start: usize,
    fields: &mut Fields<'a>,
    open: &mut Vec<(&'a str, usize)>,
) -> usize {
    let bytes = text.as_bytes();
    let space = |b: u8| b.is_ascii_whitespace();
    let until = |from: usize, ends: &dyn Fn(u8) -> bool| {
        let length = bytes[from..].iter().position(|b| ends(*b));
        length.map_or(bytes.len(), |length| from + length)
    };
    let mut at = start + 1;
    // A `<` of a script or of a sentence opens nothing.
    if !bytes
        .get(at)
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_' || !b.is_ascii())
    {
        return at;
    }
    let end = until(at, &|b| space(b) || matches!(b, b'>' | b'/' | b'<'));
    let name = &text[at..end];
    let parent = open.last().map_or(0, |(_, holder)| *holder);
    let holder = fields.hold(parent, Cow::Borrowed(local(name)));
    at = end;
    let mut closed = false;
    while at < bytes.len() {
        match bytes[at] {
            b'>' => {
                at += 1;
                break;
            }
            b'<' => break,
            b'/' => {
                closed = true;
                at += 1;
            }
            b if space(b) || b == b'=' || b == b'"' || b == b'\'' => at += 1,
            _ => {
                closed = false;
                let end = until(at, &|b| space(b) || matches!(b, b'=' | b'>' | b'/' | b'<'));
                let attribute = &text[at..end];
                at = until(end, &|b| !space(b));
                if bytes.get(at) != Some(&b'=') {
                    continue;
                }
                at = until(at + 1, &|b| !space(b));
                let range = match bytes.get(at) {
                    Some(&quote @ (b'"' | b'\'')) => {
                        let end = until(at + 1, &|b| b == quote);
                        let range = at + 1..end;
                        at = (end + 1).min(bytes.len());
                        range
                    }
                    _ => {
                        let end = until(at, &|b| space(b) || b == b'>');
                        let range = at..end;
                        at = end;
                        range
                    }
                };
                // A namespace is the address of a vocabulary.
                if !attribute.starts_with("xmlns") {
                    let value = Decoded::unescaped(text, range, b"&", xml_escape);
                    let name = Cow::Borrowed(local(attribute));
                    fields.leaf(holder, name, value, Written::Text);
                }
            }
        }
    }
    if !closed
        && !VOID_ELEMENTS
            .iter()
            .any(|void| name.eq_ignore_ascii_case(void))
    {
        open.push((name, holder));
    }
    at
}

/// A segment of the path of an address.
pub(super) fn segment(source: &str, range: Range<usize>) -> Decoded<'_> {
    Decoded::unescaped(source, range, b"%", form_escape)
}

/// The pairs of a form, or of the query of an address, that `source[range]` writes.
pub(super) fn form(source: &str, range: Range<usize>) -> Fields<'_> {
    let mut fields = Fields::new();
    let mut held: HashMap<(usize, String), usize> = HashMap::new();
    let mut at = range.start;
    for pair in source[range].split('&') {
        let equal = pair.find('=');
        let name = at..at + equal.unwrap_or(pair.len());
        let name = Decoded::unescaped(source, name, b"%+", form_escape);
        if name.text.contains('@') {
            fields.leaf(0, Cow::Borrowed(""), name.clone(), Written::Form);
            if let Some(leaf) = fields.leaves.last_mut() {
                leaf.is_name = true;
            }
        }
        if let Some(equal) = equal {
            let value = at + equal + 1..at + pair.len();
            let value = Decoded::unescaped(source, value, b"%+", form_escape);
            // `customer[email]`: the field is under the name of what holds it.
            let mut parent = 0;
            let parts: Vec<&str> = name
                .text
                .split(['[', ']', '.'])
                .filter(|part| !part.is_empty())
                .collect();
            if let Some((own, around)) = parts.split_last() {
                for part in around {
                    let part = (*part).to_string();
                    let known = held.entry((parent, part.clone()));
                    parent = *known.or_insert_with(|| fields.hold(parent, Cow::Owned(part)));
                }
                fields.leaf(parent, Cow::Owned((*own).to_string()), value, Written::Form);
            }
        }
        at += pair.len() + 1;
    }
    fields
}
