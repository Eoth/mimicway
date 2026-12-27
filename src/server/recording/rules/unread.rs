//! What the fields read from a request body (`suggestion::body_fields`) leave out of it. That reader serves suggestions,
//! which look for the few values that decide: it reads short values, the first of a list of alike elements, no attribute.
//! A recorded rule asks for all that its request said, so what was not read has to be known.
//!
//! | Body                                          | Left out                                                          |
//! |-----------------------------------------------|-------------------------------------------------------------------|
//! | JSON                                          | a value past the bounds of the reader, but for a long text, which |
//! |                                               | is added here; `null` and an empty list say nothing               |
//! | XML                                           | an element read at its first place only, a long text, an          |
//! |                                               | attribute without a prefix outside the header of an envelope      |
//! |                                               | (those of a prefix number and type the elements)                  |
//! | another text                                  | all of it                                                         |
use crate::models::ConditionSource;
use crate::server::suggestion::MAX_FIELD_VALUE as MAX_SHORT_TEXT;
use serde_json::Value;

/// Longest text of a JSON body asked for by its pointer: a GraphQL query, a comment.
const MAX_LONG_TEXT: usize = 64 * 1024;
/// Longest pointer, as for the fields read (`body_fields::MAX_FIELD_PATH`).
const MAX_POINTER: usize = 256;

/// Whether `fields`, read from `text`, say all that it says; the long texts of a JSON body are added to them.
pub(super) fn read_whole(text: &str, fields: &mut Vec<(ConditionSource, String)>) -> bool {
    match text.trim_start().as_bytes().first() {
        Some(b'{' | b'[') => {
            let Ok(body) = serde_json::from_str::<Value>(text) else {
                return false;
            };
            // None of its fields was read: a key written twice, of which a condition reads the last.
            let mut values = 0;
            let mut long = Vec::new();
            walk(&body, &mut String::new(), &mut values, &mut long);
            if !(fields.is_empty() && values > long.len()) {
                fields.extend(long);
            }
            values == fields.len()
        }
        Some(b'<') => elements(text).is_some_and(|leaves| leaves == fields.len()),
        _ => false,
    }
}

/// Counts the values of `body`, and takes its long texts.
fn walk(
    body: &Value,
    path: &mut String,
    values: &mut usize,
    long: &mut Vec<(ConditionSource, String)>,
) {
    let start = path.len();
    match body {
        Value::Null => {}
        Value::Object(members) => {
            for (key, value) in members {
                path.push('/');
                path.push_str(&key.replace('~', "~0").replace('/', "~1"));
                walk(value, path, values, long);
                path.truncate(start);
            }
        }
        Value::Array(items) => {
            for (at, value) in items.iter().enumerate() {
                path.push('/');
                path.push_str(&at.to_string());
                walk(value, path, values, long);
                path.truncate(start);
            }
        }
        value => {
            *values += 1;
            if let Value::String(text) = value
                && (MAX_SHORT_TEXT + 1..=MAX_LONG_TEXT).contains(&text.len())
                && (1..=MAX_POINTER).contains(&path.len())
            {
                long.push((ConditionSource::JsonPointer(path.clone()), text.clone()));
            }
        }
    }
}

/// The elements of an XML text that hold no other one; `None` when an attribute says something, or when it cannot be
/// read to its end.
fn elements(text: &str) -> Option<usize> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::reader::Reader::from_str(text);
    let mut leaves = 0;
    let mut depth = 0_usize;
    // Whether the last tag read opened an element, which is a leaf when the next one closes it.
    let mut opened = false;
    let mut in_header = false;
    loop {
        let (element, closed) = match reader.read_event().ok()? {
            Event::Start(element) => (element, false),
            Event::Empty(element) => (element, true),
            Event::End(_) => {
                leaves += usize::from(std::mem::take(&mut opened));
                depth = depth.checked_sub(1)?;
                in_header &= depth > 1;
                continue;
            }
            Event::Eof => return Some(leaves),
            _ => continue,
        };
        in_header |= depth == 1 && element.local_name().as_ref() == "Header";
        for attribute in element.attributes().with_checks(false) {
            let key = attribute.ok()?.key;
            let says_nothing = key.prefix().is_some() || key.as_ref() == "xmlns";
            if !in_header && !says_nothing {
                return None;
            }
        }
        opened = !closed;
        leaves += usize::from(closed);
        depth += usize::from(!closed);
        if closed && depth <= 1 {
            in_header = false;
        }
    }
}
