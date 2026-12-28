//! `schema.json` is written from the types that read the files, by `UPDATE_SCHEMA=1 cargo test schema_of_the_mock_files`;
//! a validator written by others then judges it on the files this repository ships.
use super::*;
use schemars::generate::SchemaSettings;
use serde_json::{Value, json};

/// What the comments of the code say to its readers only: `(`server::states`)`.
fn for_users(text: &str) -> String {
    let inside = regex::Regex::new(r" \([^()]*::[^()]*\)").unwrap();
    inside.replace_all(text, "").replace('\n', " ")
}

fn finished(schema: &mut Value) {
    match schema {
        Value::Array(items) => items.iter_mut().for_each(finished),
        Value::Object(members) => {
            if members.get("properties").is_some_and(Value::is_object)
                && members.contains_key("type")
            {
                members.insert("additionalProperties".into(), json!(false));
            }
            if let Some(Value::String(text)) = members.get_mut("description") {
                *text = for_users(text);
            }
            members.values_mut().for_each(finished);
        }
        _ => {}
    }
}

fn written() -> Value {
    let mut generator = SchemaSettings::draft2020_12().into_generator();
    let _ = generator.subschema_for::<Whole>();
    let _ = generator.subschema_for::<Service>();
    let _ = generator.subschema_for::<Group>();
    let mut kinds = Value::Object(generator.take_definitions(true));
    finished(&mut kinds);
    for (kind, schema) in kinds.as_object_mut().unwrap() {
        for (key, value) in given::left_out(kind) {
            schema["properties"][key]["default"] = value;
            if let Some(Value::Array(required)) = schema.get_mut("required") {
                required.retain(|one| one != key);
            }
        }
    }
    // How a JSON file names its schema to an editor.
    for kind in ["Configuration", "Service", "Group"] {
        kinds[kind]["properties"]["$schema"] = json!({ "type": "string" });
    }
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Mimicway mocks",
        "description": "A file of the directory that MOCKS_DIR names: a whole configuration, a service or a group.",
        "anyOf": [
            { "$ref": "#/$defs/Configuration" },
            { "$ref": "#/$defs/Service" },
            { "$ref": "#/$defs/Group" },
        ],
        "$defs": kinds,
    })
}

#[test]
fn schema_of_the_mock_files_is_the_one_of_the_types() {
    let written = serde_json::to_string_pretty(&written()).unwrap() + "\n";
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/server/mock_files/schema.json"
    );
    if std::env::var_os("UPDATE_SCHEMA").is_some() {
        std::fs::write(file, &written).unwrap();
        return;
    }
    assert!(
        written == SCHEMA,
        "the types changed: UPDATE_SCHEMA=1 cargo test schema_of_the_mock_files"
    );
}
