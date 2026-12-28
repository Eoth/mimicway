//! The keys of a file that nothing reads, by the JSON Schema of the files: what a type leaves out is dropped by its
//! reading, and a schema says every key there is.
use super::SCHEMA;
use serde_json::Value;
use std::sync::LazyLock;

static READ: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(SCHEMA).unwrap_or_default());

/// The unknown keys of `given`, which the definition `kind` of the schema describes, each by its place.
pub(super) fn unknown(kind: &str, given: &Value) -> Vec<String> {
    let mut unknown = Vec::new();
    walk(&[&READ["$defs"][kind]], given, "", &mut unknown);
    unknown
}

/// `ways`: the schemas `given` may follow.
fn walk(ways: &[&'static Value], given: &Value, at: &str, unknown: &mut Vec<String>) {
    let mut shapes = Vec::new();
    for way in ways {
        shapes_of(way, given, &mut shapes);
    }
    match given {
        Value::Array(items) => {
            let of_items: Vec<_> = shapes.iter().filter_map(|one| one.get("items")).collect();
            for (index, item) in items.iter().enumerate() {
                walk(&of_items, item, &format!("{at}[{index}]"), unknown);
            }
        }
        Value::Object(members) => {
            let known: Vec<_> = shapes
                .iter()
                .filter_map(|one| one.get("properties"))
                .collect();
            // A map whose keys are the author's, or a value of the wrong type, which the reading refuses.
            if known.is_empty() {
                return;
            }
            for (key, value) in members {
                let place = match at {
                    "" => key.clone(),
                    _ => format!("{at}.{key}"),
                };
                let ways: Vec<_> = known.iter().filter_map(|one| one.get(key)).collect();
                if ways.is_empty() {
                    unknown.push(place);
                } else {
                    walk(&ways, value, &place, unknown);
                }
            }
        }
        _ => {}
    }
}

/// The schemas without alternatives that `way` leads to. Among those that a member `type` tells apart, the one `given`
/// names.
fn shapes_of(way: &'static Value, given: &Value, shapes: &mut Vec<&'static Value>) {
    if let Some(name) = way.get("$ref").and_then(Value::as_str) {
        let name = name.trim_start_matches("#/$defs/");
        shapes_of(&READ["$defs"][name], given, shapes);
    }
    for either in ["oneOf", "anyOf", "allOf"] {
        for one in way
            .get(either)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            shapes_of(one, given, shapes);
        }
    }
    let tag = way.pointer("/properties/type/const");
    if (way.get("properties").is_some() || way.get("items").is_some())
        && tag.is_none_or(|tag| given.get("type") == Some(tag))
    {
        shapes.push(way);
    }
}
