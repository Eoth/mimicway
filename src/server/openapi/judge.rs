//! The judge of the bodies made from a document: a JSON Schema validator written by others (`jsonschema`) reads each
//! one against the schema the document gives for it, on the Petstore documents, published by the OpenAPI project's
//! tools under the Apache 2.0 license (`public/`), and on documents drawn at random.
//!
//! What it does not see: a `oneOf` whose branches accept each other's values (the drawn ones differ by their type or
//! by a discriminator); the keywords the reader names as not read; and whether a value makes sense to a reader.
use super::*;
use crate::engine::template::{TemplateContext, render_template};
use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashMap;

const PETSTORE_3: &str = include_str!("public/petstore-3.yaml");
const PETSTORE_2: &str = include_str!("public/petstore-2.json");

fn rendered(rule: &Rule) -> String {
    let (none, no_body) = (HashMap::new(), Vec::new());
    let context = TemplateContext {
        row: None,
        state: crate::models::START,
        path_params: &none,
        query_params: &none,
        headers: &none,
        request_body: &no_body,
        request_path: "",
        seq_counter: 0,
        script_result: None,
    };
    match rule.response.body.as_slice() {
        [BodyFragment::Template { template }] => render_template(template, &context),
        _ => String::new(),
    }
}

fn follow_json<'a>(root: &'a Value, mut node: &'a Value) -> &'a Value {
    while let Some(reference) = node.get("$ref").and_then(Value::as_str) {
        node = root.pointer(reference.trim_start_matches('#')).unwrap();
    }
    node
}

/// OpenAPI 3.0 and Swagger 2 say in words of their own what JSON Schema says otherwise: a value that may be `null`,
/// and a field only a request sends, required of no answer.
fn as_json_schema(node: &Value) -> Value {
    match node {
        Value::Object(members) => {
            let mut out: serde_json::Map<String, Value> = members
                .iter()
                .map(|(key, value)| (key.clone(), as_json_schema(value)))
                .collect();
            if let (Some(Value::Array(required)), Some(Value::Object(fields))) =
                (members.get("required"), members.get("properties"))
            {
                let sent: Vec<Value> = required
                    .iter()
                    .filter(|name| {
                        fields
                            .get(name.as_str().unwrap())
                            .and_then(|f| f.get("writeOnly"))
                            != Some(&json!(true))
                    })
                    .cloned()
                    .collect();
                out.insert("required".into(), json!(sent));
                if sent.is_empty() {
                    out.remove("required");
                }
            }
            if members.get("nullable") == Some(&json!(true)) {
                out.remove("nullable");
                return json!({ "anyOf": [{ "type": "null" }, out] });
            }
            Value::Object(out)
        }
        Value::Array(items) => items.iter().map(as_json_schema).collect(),
        other => other.clone(),
    }
}

struct Judged {
    judged: usize,
    empty: usize,
    wrong: Vec<String>,
}

/// Reads every JSON body of the draft of a document, three times each since its fake data change.
fn judge(text: &str, draft: &Draft, every: usize) -> Judged {
    let document: Value = match text.trim_start().starts_with('{') {
        true => serde_json::from_str(text).unwrap(),
        false => yaml_serde::from_str(text).unwrap(),
    };
    let swagger = document.get("swagger").is_some();
    let recent = document["openapi"]
        .as_str()
        .is_some_and(|v| v.starts_with("3.1"));
    let schemas = as_json_schema(&document);
    let mut result = Judged {
        judged: 0,
        empty: 0,
        wrong: Vec::new(),
    };
    for rule in draft.service.rules.iter().step_by(every) {
        let mut name = rule.name.split(' ');
        let (method, path) = (name.next().unwrap().to_lowercase(), name.next().unwrap());
        let responses = &follow_json(&document, &document["paths"][path])[&method]["responses"];
        let status = rule.response.status;
        let range = format!("{}XX", status / 100);
        let Some(response) = responses
            .get(status.to_string())
            .or(responses.get(&range))
            .or(responses.get("default"))
        else {
            result
                .wrong
                .push(format!("{}: no such answer in the document", rule.name));
            continue;
        };
        let response = follow_json(&document, response);
        let schema = if swagger {
            response.get("schema")
        } else {
            let content = response.get("content").and_then(Value::as_object);
            content
                .and_then(|c| c.iter().find(|(media, _)| is_json(media)))
                .and_then(|(_, described)| described.get("schema"))
        };
        let Some(schema) = schema else { continue };
        if rule.response.body.is_empty() {
            result.empty += 1;
            continue;
        }
        let mut root = schemas.clone();
        root["allOf"] = json!([as_json_schema(schema)]);
        let draft = if recent {
            jsonschema::Draft::Draft202012
        } else {
            jsonschema::Draft::Draft4
        };
        let validator = match jsonschema::options()
            .with_draft(draft)
            .should_validate_formats(true)
            .build(&root)
        {
            Ok(validator) => validator,
            Err(e) => {
                let reason = format!("{}: the schema itself: {e}", rule.name);
                result.wrong.push(reason);
                continue;
            }
        };
        for _ in 0..3 {
            let body = rendered(rule);
            let error = match serde_json::from_str::<Value>(&body) {
                Ok(value) => validator
                    .iter_errors(&value)
                    .next()
                    .map(|e| format!("at {}: {e}", e.instance_path())),
                Err(e) => Some(format!("not JSON ({e})")),
            };
            if let Some(error) = error {
                result.wrong.push(format!(
                    "{}: {error}\nbody: {body}\nschema: {schema}",
                    rule.name
                ));
                break;
            }
        }
        result.judged += 1;
    }
    result
}

#[test]
fn every_body_of_the_petstore_documents_is_valid_for_its_schema() {
    for (text, name) in [
        (PETSTORE_3, "swagger-petstore-openapi-3-0"),
        (PETSTORE_2, "swagger-petstore"),
    ] {
        let draft = read(text).unwrap();
        assert!(draft.service.name.starts_with("swagger-petstore"), "{name}");
        crate::server::validation::validate_service(&draft.service).unwrap();
        let result = judge(text, &draft, 1);
        assert!(result.wrong.is_empty(), "{}", result.wrong.join("\n\n"));
        assert!(result.judged >= 5, "{name}: {} judged", result.judged);
        assert_eq!(result.empty, 0, "{name}");
    }
}

/// Schemas that hold a constraint each, and lead to each other by the names S0 to S3, themselves included.
fn schema(recent: bool) -> impl Strategy<Value = Value> {
    let exclusive = move |key: &'static str, bound: &'static str, n: i64| match recent {
        true => json!({ key: n }),
        false => json!({ bound: n, key: true }),
    };
    let text = prop_oneof![
        Just(json!({ "type": "string" })),
        (0..12usize, 0..12usize).prop_map(
            |(min, more)| json!({ "type": "string", "minLength": min, "maxLength": min + more })
        ),
        prop::sample::select(vec![
            "^[a-z]{3}$",
            "^\\d{2,4}-[A-F]+$",
            "^(foo|bar)+$",
            "[^a-z]+",
            "^a*b?$",
            "^\\w+@x\\.y$",
            "^(?!no)a$",
        ])
        .prop_flat_map(|pattern| (Just(pattern), 0..9usize))
        .prop_map(
            |(pattern, min)| json!({ "type": "string", "pattern": pattern, "minLength": min })
        ),
        prop::sample::select(vec![
            "date-time",
            "date",
            "time",
            "uuid",
            "email",
            "uri",
            "hostname",
            "ipv4",
            "ipv6",
            "byte",
            "password",
            "duration",
            "json-pointer",
            "regex",
            "unheard-of",
        ])
        .prop_flat_map(|format| (Just(format), prop::option::of(5..40usize)))
        .prop_map(|(format, max)| match max {
            Some(max) => json!({ "type": "string", "format": format, "maxLength": max }),
            None => json!({ "type": "string", "format": format }),
        }),
        Just(json!({ "type": "string", "enum": ["a", "b", "{{fake.Email}}", "\"\n"] })),
        ".{0,12}"
            .prop_map(|example| json!({ "type": "string", "example": example, "maxLength": 8 })),
    ];
    let number = prop_oneof![
        Just(json!({ "type": "integer" })),
        (-50..50i64, 0..30i64).prop_map(
            |(min, more)| json!({ "type": "integer", "minimum": min, "maximum": min + more })
        ),
        (-50..50i64, 1..9i64)
            .prop_map(|(min, by)| json!({ "type": "integer", "minimum": min, "multipleOf": by })),
        (-50..50i64).prop_map(move |n| exclusive("exclusiveMinimum", "minimum", n)),
        (-50..50i64).prop_map(move |n| exclusive("exclusiveMaximum", "maximum", n)),
        (-5..5i64, prop::sample::select(vec![0.01, 0.25, 0.5, 1.5]))
            .prop_map(|(max, by)| json!({ "type": "number", "maximum": max, "multipleOf": by })),
        (-5..5i64).prop_map(|min| {
            json!({ "type": "number", "minimum": min as f64 + 0.25, "maximum": min as f64 + 0.75 })
        }),
        (-9..9i64).prop_map(|given| json!({ "type": "integer", "example": given, "minimum": 0 })),
    ];
    let leaf = prop_oneof![
        3 => text,
        3 => number,
        1 => Just(json!({ "type": "boolean" })),
        1 => Just(json!({})),
        2 => (0..4usize).prop_map(|n| json!({ "$ref": format!("#/components/schemas/S{n}") })),
    ];
    leaf.prop_recursive(4, 40, 5, move |inner| {
        let names = prop::sample::select(vec!["id", "email", "firstName", "city", "a b", "{{x}}"]);
        let object = (prop::collection::btree_map(names, (inner.clone(), any::<bool>(), 0..9u8), 0..5), 0..4usize)
            .prop_map(|(fields, least)| {
                let required: Vec<&str> =
                    fields.iter().filter(|(_, (_, required, _))| *required).map(|(name, _)| *name).collect();
                let mut object = json!({ "type": "object", "properties": {}, "minProperties": least });
                if !required.is_empty() {
                    object["required"] = json!(required);
                }
                for (name, (mut field, _, write_only)) in fields {
                    if write_only == 0 && field.get("$ref").is_none() {
                        field["writeOnly"] = json!(true);
                    }
                    object["properties"][name] = field;
                }
                object
            })
            .boxed();
        let list = (inner.clone(), 0..4usize, 0..3usize, any::<bool>()).prop_map(|(items, min, more, unique)| {
            json!({ "type": "array", "items": items, "minItems": min, "maxItems": min + more, "uniqueItems": unique })
        });
        let map = inner.clone().prop_map(|other| json!({ "type": "object", "additionalProperties": other }));
        let all = prop::collection::vec(object.clone(), 1..4).prop_map(|all| json!({ "allOf": all }));
        let any_of = prop::collection::vec(inner.clone(), 1..3).prop_map(|any| json!({ "anyOf": any }));
        let one = (object.clone(), any::<bool>()).prop_map(|(object, first)| {
            let mut branches = vec![json!({ "type": "boolean" }), object, json!({ "type": "string" })];
            if first {
                branches.swap(0, 1);
            }
            json!({ "oneOf": branches })
        });
        let or_null = inner.prop_filter_map("a reference holds nothing else", move |mut schema| {
            schema.get("$ref").is_none().then(|| {
                match schema["type"].take() {
                    Value::String(kind) if recent => schema["type"] = json!([kind, "null"]),
                    Value::String(kind) => {
                        schema["type"] = json!(kind);
                        schema["nullable"] = json!(true);
                    }
                    _ => {
                        schema.as_object_mut().unwrap().remove("type");
                    }
                }
                schema
            })
        });
        prop_oneof![4 => object, 3 => list, 1 => map, 2 => all, 1 => any_of, 1 => one, 1 => or_null]
    })
}

#[test]
fn every_body_made_from_a_drawn_schema_is_valid_for_it() {
    let (made, empty) = (Cell::new(0), Cell::new(0));
    let documents = any::<bool>()
        .prop_flat_map(|recent| (Just(recent), prop::collection::vec(schema(recent), 5)));
    let mut runner = TestRunner::new(crate::test_seed::config(1500, 0x6f70_656e_6170_6900));
    let outcome = runner.run(&documents, |(recent, mut schemas)| {
        let answer = schemas.pop().unwrap();
        let named: serde_json::Map<String, Value> = schemas
            .into_iter()
            .enumerate()
            .map(|(n, s)| (format!("S{n}"), s))
            .collect();
        let document = json!({
            "openapi": if recent { "3.1.0" } else { "3.0.3" },
            "paths": { "/a": { "get": { "responses": {
                "200": { "content": { "application/json": { "schema": answer } } }
            } } } },
            "components": { "schemas": named },
        })
        .to_string();
        let draft = read(&document).unwrap();
        let result = judge(&document, &draft, 1);
        prop_assert!(
            result.wrong.is_empty(),
            "{}\n{document}",
            result.wrong.join("\n")
        );
        prop_assert_eq!(
            result.empty == 0,
            draft.skipped.iter().all(|s| !s.reason.contains("No body"))
        );
        made.set(made.get() + result.judged);
        empty.set(empty.get() + result.empty);
        Ok(())
    });
    outcome.unwrap_or_else(|e| panic!("{e}"));
    // A reader that gave up on every schema would never be wrong.
    assert!(
        made.get() > 8 * empty.get(),
        "{} made, {} empty",
        made.get(),
        empty.get()
    );
}

/// Documents kept outside the repository, too large for it: `OPENAPI_DOCUMENTS=<directory> cargo test -- --ignored`.
#[test]
#[ignore = "needs a directory of documents, named by OPENAPI_DOCUMENTS"]
fn every_body_of_other_documents_is_valid_for_its_schema() {
    let limits = Limits {
        size: 1 << 30,
        rules: usize::MAX,
        steps: usize::MAX,
        bytes: usize::MAX,
        looks: usize::MAX,
        service: usize::MAX,
    };
    for file in std::fs::read_dir(std::env::var("OPENAPI_DOCUMENTS").unwrap()).unwrap() {
        let file = file.unwrap().path();
        let text = std::fs::read_to_string(&file).unwrap();
        let started = std::time::Instant::now();
        let draft = match read_within(&text, &limits) {
            Ok(draft) => draft,
            Err(reason) => {
                println!("{}: {reason}", file.display());
                continue;
            }
        };
        let took = started.elapsed();
        let every = (text.len() / 100_000).max(1);
        println!(
            "{}: {} rules in {took:?}, {} not taken",
            file.display(),
            draft.service.rules.len(),
            draft.skipped.len() + draft.skipped_more
        );
        let mut reasons: HashMap<&str, usize> = HashMap::new();
        for skipped in &draft.skipped {
            *reasons.entry(&skipped.reason).or_default() += 1;
        }
        println!("  {reasons:?}");
        let result = judge(&text, &draft, every);
        println!(
            "  {} judged, {} empty, {} wrong",
            result.judged,
            result.empty,
            result.wrong.len()
        );
        for wrong in result.wrong.iter().take(12) {
            println!("  WRONG {}", wrong.lines().next().unwrap_or_default());
        }
        if let Err(reason) = read(&text) {
            println!("  within the limits of the API: {reason}");
        }
    }
}
