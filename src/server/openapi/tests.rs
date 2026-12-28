//! What a document becomes, rule by rule, and what is refused. The bodies have a judge of their own (`judge.rs`).
use super::*;
use crate::engine::{MatchEngine, RequestData};
use crate::server::validation::validate_service;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The time this thread has worked, where Linux tells it, which another build running beside does not lengthen; the time
/// gone by elsewhere.
struct Worked {
    before: Option<std::time::Duration>,
    at: std::time::Instant,
}

impl Worked {
    fn start() -> Self {
        Self {
            before: Self::on_a_processor(),
            at: std::time::Instant::now(),
        }
    }

    fn on_a_processor() -> Option<std::time::Duration> {
        let said = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
        let nanoseconds = said.split(' ').next()?.parse().ok()?;
        Some(std::time::Duration::from_nanos(nanoseconds))
    }

    fn so_far(&self) -> std::time::Duration {
        match (self.before, Self::on_a_processor()) {
            (Some(before), Some(now)) => now - before,
            _ => self.at.elapsed(),
        }
    }
}

fn document(paths: Value) -> String {
    json!({ "openapi": "3.0.3", "info": { "title": "Shop API" }, "paths": paths }).to_string()
}

/// The draft of a document of these paths, which must make a service the API takes.
fn draft(paths: Value) -> Draft {
    let draft = read(&document(paths)).unwrap();
    validate_service(&draft.service).unwrap();
    draft
}

fn answers(statuses: &[&str]) -> Value {
    let described = statuses
        .iter()
        .map(|s| (s.to_string(), json!({ "description": "" })));
    json!({ "responses": serde_json::Map::from_iter(described) })
}

/// The name of the rule that answers a call, as the server chooses it.
fn answered<'a>(
    service: &'a Service,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> Option<&'a str> {
    let request = RequestData {
        tables: Default::default(),
        state: None,
        query_params: HashMap::new(),
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body: Vec::new(),
        content_type: None,
        path_params: HashMap::new(),
        method: method.into(),
        remaining_path: path.into(),
    };
    MatchEngine::first_match(&service.rules, &request).map(|(rule, _)| rule.name.as_str())
}

fn body(rule: &Rule) -> &str {
    match rule.response.body.as_slice() {
        [BodyFragment::Template { template }] => template,
        [] => "",
        other => panic!("{other:?}"),
    }
}

fn reasons(draft: &Draft) -> Vec<(&str, &str)> {
    draft
        .skipped
        .iter()
        .map(|s| (s.place.as_str(), s.reason.as_str()))
        .collect()
}

#[test]
fn a_path_answers_before_the_paths_with_parameters_that_would_take_its_calls() {
    let ok = || json!({ "get": answers(&["200"]) });
    let service = draft(json!({
        "/{any}/{thing}": ok(),
        "/pets/{id}": ok(),
        "/pets/{id}.json": ok(),
        "/{kind}/latest": ok(),
        "/pets/latest": ok(),
    }))
    .service;
    for (path, rule) in [
        ("/pets/latest", "GET /pets/latest 200"),
        ("/pets/12.json", "GET /pets/{id}.json 200"),
        ("/pets/12", "GET /pets/{id} 200"),
        ("/cats/latest", "GET /{kind}/latest 200"),
        ("/cats/12", "GET /{any}/{thing} 200"),
    ] {
        assert_eq!(answered(&service, "GET", path, &[]), Some(rule), "{path}");
    }
    assert_eq!(answered(&service, "POST", "/pets/latest", &[]), None);
}

#[test]
fn the_first_success_answers_and_the_other_statuses_wait_for_their_header() {
    let service =
        draft(json!({ "/pets": { "post": answers(&["404", "4XX", "202", "201", "default"]) } }))
            .service;
    let prefer = |code: &str| {
        answered(
            &service,
            "POST",
            "/pets",
            &[("prefer", &format!("code={code}"))],
        )
        .unwrap()
        .to_string()
    };
    assert_eq!(
        answered(&service, "POST", "/pets", &[]),
        Some("POST /pets 201")
    );
    // `4XX` answers 400, and `default`, beside a success, the error a server did not expect.
    for code in ["201", "202", "400", "404", "500"] {
        assert_eq!(prefer(code), format!("POST /pets {code}"));
    }
    assert_eq!(prefer("503"), "POST /pets 201");
}

#[test]
fn an_operation_without_a_success_answers_its_default() {
    let service = draft(json!({ "/pets": { "get": answers(&["404", "default"]) } })).service;
    assert_eq!(
        answered(&service, "GET", "/pets", &[]),
        Some("GET /pets 200")
    );
}

#[test]
fn a_status_that_ends_no_answer_is_left_out_and_said() {
    let draft = draft(
        json!({ "/pets": { "get": answers(&["101", "20", "200", "x-note"]), "trace": answers(&["200"]) } }),
    );
    assert_eq!(draft.service.rules.len(), 1);
    assert_eq!(
        reasons(&draft),
        [
            ("GET /pets 101", "This is not a status Mimicway can answer."),
            ("GET /pets 20", "This is not a status Mimicway can answer."),
            ("TRACE /pets", "Mimicway does not answer this method."),
        ]
    );
}

#[test]
fn a_swagger_2_document_gives_its_example_type_and_server() {
    let text = json!({
        "swagger": "2.0",
        "info": { "title": "Pets (v1)" },
        "host": "pets.example",
        "basePath": "/v1/",
        "schemes": ["https", "http"],
        "produces": ["application/xml", "application/json"],
        "paths": { "/pets": { "get": { "responses": { "200": {
            "description": "",
            "schema": { "type": "array", "items": { "type": "string" } },
            "headers": { "X-Total": { "type": "integer", "minimum": 3 } },
            "examples": { "application/json": ["cat"] },
        } } } } },
    });
    let service = read(&text.to_string()).unwrap().service;
    assert_eq!(service.name, "pets-v1");
    assert_eq!(service.real_target_url, "https://pets.example/v1");
    let response = &service.rules[0].response;
    let headers: Vec<(&str, &str)> = response
        .headers
        .iter()
        .map(|h| (h.name.as_str(), h.value.as_str()))
        .collect();
    assert_eq!(
        headers,
        [("Content-Type", "application/json"), ("X-Total", "3")]
    );
    assert_eq!(
        serde_json::from_str::<Value>(body(&service.rules[0])).unwrap(),
        json!(["cat"])
    );
}

#[test]
fn a_reference_outside_the_document_is_said_and_never_followed() {
    let of = |reference: &str| json!({ "200": { "description": "", "content": { "application/json": { "schema": { "$ref": reference } } } } });
    let draft = draft(json!({
        "/a": { "get": { "responses": of("https://schemas.example/pet.json") } },
        "/b": { "get": { "responses": of("file:///etc/passwd") } },
        "/c": { "get": { "responses": of("#/components/schemas/Nowhere") } },
        "/d": { "$ref": "paths/d.yaml" },
    }));
    assert_eq!(draft.service.rules.len(), 3);
    assert!(draft.service.rules.iter().all(|rule| body(rule).is_empty()));
    let said = |place: &str, part: &str| {
        assert!(
            reasons(&draft)
                .iter()
                .any(|(p, reason)| *p == place && reason.contains(part)),
            "{place}: {:?}",
            draft.skipped
        );
    };
    said("GET /a 200", "https://schemas.example/pet.json");
    said("GET /b 200", "file:///etc/passwd");
    said("GET /c 200", "#/components/schemas/Nowhere");
    said("/d", "paths/d.yaml");
}

#[test]
fn text_of_the_document_is_never_read_as_a_template_nor_as_code() {
    let hostile = "{{script.x}} {{header.authorization}} \"},{";
    let draft = draft(json!({ "/pets": { "get": { "responses": { "200": {
        "description": "",
        "headers": { "X-Note": { "example": hostile } },
        "content": { "application/json": { "example": { hostile: hostile } } },
    } } } } }));
    let rule = &draft.service.rules[0];
    assert_eq!(rule.script, None);
    let none = HashMap::new();
    let context = crate::engine::template::TemplateContext {
        row: None,
        state: crate::models::START,
        path_params: &none,
        query_params: &none,
        headers: &HashMap::from([("authorization".to_string(), "secret".to_string())]),
        request_body: &Vec::new(),
        request_path: "",
        seq_counter: 0,
        script_result: None,
    };
    let render = |template: &str| crate::engine::template::render_template(template, &context);
    assert_eq!(
        serde_json::from_str::<Value>(&render(body(rule))).unwrap(),
        json!({ hostile: hostile })
    );
    assert_eq!(render(&rule.response.headers[1].value), hostile);
}

#[test]
fn a_schema_that_holds_itself_ends() {
    let text = json!({
        "openapi": "3.1.0",
        "paths": { "/tree": { "get": { "responses": { "200": { "description": "", "content": {
            "application/json": { "schema": { "$ref": "#/components/schemas/Tree" } } } } } } } },
        "components": { "schemas": { "Tree": { "type": "object", "required": ["name", "children"], "properties": {
            "name": { "type": "string" },
            "children": { "type": "array", "items": { "$ref": "#/components/schemas/Tree" } },
            "parent": { "$ref": "#/components/schemas/Tree" },
        } } } },
    });
    let service = read(&text.to_string()).unwrap().service;
    let made: Value = serde_json::from_str(body(&service.rules[0])).unwrap();
    assert!(
        made["name"].is_string() && made["children"].is_array(),
        "{made}"
    );
}

#[test]
fn a_document_that_unfolds_past_the_limit_is_refused_as_it_is_read() {
    // Ten aliases of ten aliases, eight times: a hundred million values in a few hundred bytes.
    let mut yaml = String::from("openapi: 3.0.0\nl0: &l0 [a, a, a, a, a, a, a, a, a, a]\n");
    for level in 1..9 {
        let below = vec![format!("*l{}", level - 1); 10].join(", ");
        yaml.push_str(&format!("l{level}: &l{level} [{below}]\n"));
    }
    let started = Worked::start();
    let refusal = read(&yaml).unwrap_err();
    assert!(!refusal.is_empty());
    assert!(started.so_far().as_secs() < 60, "{:?}", started.so_far());
}

/// A document of `count` paths, whose answers all have the schema `S0`.
fn sharing(schemas: Value, count: usize) -> String {
    let schema = json!({ "$ref": "#/components/schemas/S0" });
    let answer = json!({ "200": { "description": "", "content": { "application/json": { "schema": schema } } } });
    let paths: serde_json::Map<String, Value> = (0..count)
        .map(|n| (format!("/p{n}"), json!({ "get": { "responses": answer } })))
        .collect();
    json!({ "openapi": "3.0.0", "paths": paths, "components": { "schemas": schemas } }).to_string()
}

#[test]
fn what_the_references_of_a_document_unfold_to_is_bounded() {
    // Sixty schemas that each hold the next one twice, 2^60 values: no body is made, and the rules are.
    let schemas: serde_json::Map<String, Value> = (0..60)
        .map(|n| {
            let next = json!({ "$ref": format!("#/components/schemas/S{}", n + 1) });
            (format!("S{n}"), json!({ "type": "object", "required": ["a", "b"], "properties": { "a": next, "b": next } }))
        })
        .chain([("S60".to_string(), json!({ "type": "string" }))])
        .collect();
    let started = Worked::start();
    let draft = read(&sharing(Value::Object(schemas), 900)).unwrap();
    assert_eq!(draft.service.rules.len(), 900);
    assert!(draft.service.rules.iter().all(|rule| body(rule).is_empty()));
    assert_eq!(
        (draft.skipped.len(), draft.skipped_more),
        (MAX_SKIPPED, 900 - MAX_SKIPPED)
    );
    // A list of a thousand values, asked for by each answer.
    let list =
        json!({ "S0": { "type": "array", "minItems": 1000, "items": { "type": "string" } } });
    let refusal = read(&sharing(list, 900)).unwrap_err();
    assert_eq!(refusal, document::too_large());
    assert!(started.so_far().as_secs() < 60, "{:?}", started.so_far());
}

#[test]
fn what_a_document_repeats_a_thousand_times_is_paid_a_thousand_times() {
    // Each document is as large as the API takes, small to write by a reference, and each cost is one the number of
    // schemas read does not show.
    let long = "x".repeat(1_500_000);
    let names = |prefix: &str, n: usize| -> Vec<String> {
        (0..n).map(|i| format!("{prefix}{i}")).collect()
    };
    let map = |keys: Vec<String>, value: Value| -> Value {
        Value::Object(keys.into_iter().map(|key| (key, value.clone())).collect())
    };
    let string = json!({ "type": "string" });
    let schemas = [
        (
            "required",
            json!({ "type": "object", "required": names("r", 60_000), "properties": map(names("p", 30_000), json!(false)) }),
        ),
        (
            "enum",
            json!({ "enum": names("v", 100_000), "type": "integer" }),
        ),
        (
            "two enums",
            json!({ "allOf": [{ "enum": names("v", 50_000) }, { "enum": names("w", 50_000) }] }),
        ),
        (
            "allOf",
            json!({ "type": "object", "allOf": vec![json!({ "additionalProperties": string }); 20_000], "properties": map(names("p", 20_000), string.clone()) }),
        ),
        (
            "oneOf",
            json!({ "oneOf": vec![json!({ "type": "null" }); 60_000] }),
        ),
        (
            "formats",
            json!({ "allOf": (0..30_000).map(|i| json!({ "$ref": format!("#/nowhere/{i}") })).collect::<Vec<_>>() }),
        ),
        (
            "example",
            json!({ "type": "string", "pattern": "^y", "example": long }),
        ),
        ("pattern", json!({ "type": "string", "pattern": long })),
        (
            "patterns",
            json!({ "allOf": (0..5_000).map(|i| json!({ "type": "string", "pattern": format!("\\w{{100}}{i}") })).collect::<Vec<_>>() }),
        ),
        ("types", json!({ "type": names("t", 100_000) })),
        ("reference", json!({ "$ref": format!("#/{long}") })),
        (
            "mapping",
            json!({ "type": "object", "discriminator": { "propertyName": "k", "mapping": map(names("m", 50_000), json!("x")) }, "oneOf": [{ "$ref": "#/components/schemas/S1" }] }),
        ),
    ];
    let documents = schemas.map(|(what, schema)| {
        (
            what,
            sharing(json!({ "S0": schema, "S1": { "type": "object" } }), 900),
        )
    });
    let slow = slow_ones(documents.into());
    assert_eq!(slow, []);
}

/// Reads documents of the size the API takes, each made to cost much more than its size, and says those that did.
fn slow_ones(documents: Vec<(&'static str, String)>) -> Vec<(&'static str, std::time::Duration)> {
    let mut slow = Vec::new();
    for (what, text) in documents {
        assert!(text.len() < 2 * 1024 * 1024, "{what}: {}", text.len());
        let started = Worked::start();
        let read = read(&text);
        let took = started.so_far();
        println!(
            "{what}: {took:?} {:?}",
            read.as_ref().map(|d| d.service.rules.len())
        );
        // Twenty seconds at most in a build without optimizations, on a slow core whose other half works too; the build
        // shipped is some fifteen times faster. What is paid for each repetition takes many minutes.
        if took.as_secs() >= 60 {
            slow.push((what, took));
        }
        if let Ok(draft) = read {
            assert!(
                serde_json::to_string(&draft).unwrap().len() < 4 * 1024 * 1024,
                "{what}"
            );
        }
    }
    slow
}

#[test]
fn what_paths_and_references_share_is_paid_each_time_it_is_read() {
    let answer = |schema: Value| json!({ "get": { "responses": { "200": { "content": { "application/json": { "schema": schema } } } } } });
    let paths = |n: usize, item: Value| -> Value {
        Value::Object((0..n).map(|i| (format!("/p{i}"), item.clone())).collect())
    };
    let chain = |last: Value| -> serde_json::Map<String, Value> {
        (0..31)
            .map(|i| (format!("c{i}"), json!({ "$ref": format!("#/c{}", i + 1) })))
            .chain([("c31".to_string(), last)])
            .collect()
    };
    let with = |mut members: serde_json::Map<String, Value>, paths: Value| {
        members.insert("openapi".into(), json!("3.0.0"));
        members.insert("paths".into(), paths);
        Value::Object(members).to_string()
    };
    let every_method = json!({ "get": {}, "put": {}, "post": {}, "delete": {}, "options": {}, "head": {}, "patch": {}, "trace": {} });
    let deep: Value = Value::Object(
        (0..2000)
            .map(|i| (format!("{}{i}", "/a".repeat(490)), json!({ "$ref": "#/i" })))
            .collect(),
    );
    let junk: serde_json::Map<String, Value> =
        (0..80_000).map(|i| (format!("x{i}"), json!(0))).collect();
    let examples: serde_json::Map<String, Value> = (0..100)
        .map(|i| (format!("e{i}"), json!({ "$ref": "#/c0" })))
        .collect();
    let headers: serde_json::Map<String, Value> = (0..100)
        .map(|i| (format!("h{i}"), json!({ "$ref": "#/h" })))
        .collect();
    let mut shared_headers = chain(json!({}));
    shared_headers.insert("h".into(), json!({ "examples": examples }));
    shared_headers.insert("r".into(), json!({ "headers": headers }));
    let mut write_only = chain(json!({ "writeOnly": true }));
    let fields: serde_json::Map<String, Value> = (0..20_000)
        .map(|i| (format!("f{i}"), json!({ "$ref": "#/c0" })))
        .collect();
    write_only.insert(
        "s".into(),
        json!({ "type": "object", "properties": fields }),
    );
    let of = |key: &str, value: Value| serde_json::Map::from_iter([(key.to_string(), value)]);
    let slow = slow_ones(vec![
        ("segments", with(of("i", every_method), deep)),
        (
            "status names",
            with(
                of("i", json!({ "get": { "responses": junk } })),
                paths(20_000, json!({ "$ref": "#/i" })),
            ),
        ),
        (
            "examples",
            with(
                shared_headers,
                paths(
                    900,
                    json!({ "get": { "responses": { "200": { "$ref": "#/r" } } } }),
                ),
            ),
        ),
        (
            "write only",
            with(write_only, paths(900, answer(json!({ "$ref": "#/s" })))),
        ),
        (
            "long status",
            document(
                json!({ "/a": { "get": { "responses": { (format!("{}200", "0".repeat(1_900_000))): {}, "200": {} } } } }),
            ),
        ),
    ]);
    assert_eq!(slow, []);
}

/// The work of a pattern is not the size of a body: a field that no one requires is still written.
#[test]
fn a_pattern_leaves_no_field_out() {
    let field = json!({ "type": "string", "pattern": "^[A-Z]{3}$" });
    let schema =
        json!({ "type": "object", "properties": { "a": field, "b": { "type": "integer" } } });
    let response =
        json!({ "description": "", "content": { "application/json": { "schema": schema } } });
    let draft = draft(json!({ "/a": { "get": { "responses": { "200": response } } } }));
    assert!(body(&draft.service.rules[0]).contains("\"b\""));
    assert_eq!(reasons(&draft), []);
}

#[test]
fn a_pattern_is_unfolded_once_and_never_with_flags() {
    let schema = |pattern: String| {
        let items = json!({ "type": "string", "pattern": pattern, "minLength": 3000 });
        json!({ "S0": { "type": "array", "minItems": 100, "items": items } })
    };
    let slow = slow_ones(vec![
        (
            "flags",
            sharing(schema(format!("(?i){}", "[ -\\x{10FFFF}]".repeat(60))), 900),
        ),
        (
            "classes",
            sharing(schema(format!("^{}+$", "[^a-z]".repeat(20))), 900),
        ),
        (
            "letters",
            sharing(schema("^[\\p{Lo}--\\p{Han}]+$".to_string()), 900),
        ),
    ]);
    assert_eq!(slow, []);
}

#[test]
fn a_document_that_grows_as_it_is_read_or_written_is_refused_before() {
    let nested = format!(
        "{}{}{}",
        "[".repeat(100),
        vec!["0"; 300_000].join(","),
        "]".repeat(100)
    );
    let example = document(
        json!({ "/a": { "get": { "responses": { "200": { "content": { "application/json": { "example": 1 } } } } } } }),
    );
    let example = example.replace("\"example\":1", &format!("\"example\":{nested}"));
    assert_eq!(read(&example).unwrap_err(), document::too_large());
    let flow = format!("openapi: 3.0.0\na: [{}]", vec!["a"; 900_000].join(","));
    assert_eq!(read(&flow).unwrap_err(), document::too_large());
    let blocks = format!("openapi: 3.0.0\na:\n{}", "- a\n".repeat(500_000));
    assert_eq!(read(&blocks).unwrap_err(), document::too_large());
}

#[test]
fn a_redirection_answers_when_no_other_success_is_described() {
    let service = draft(json!({
        "/login": { "get": answers(&["302", "default"]) },
        "/moved": { "get": answers(&["301", "200"]) },
    }))
    .service;
    assert_eq!(
        answered(&service, "GET", "/login", &[]),
        Some("GET /login 302")
    );
    assert_eq!(
        answered(&service, "GET", "/login", &[("prefer", "code=500")]),
        Some("GET /login 500")
    );
    assert_eq!(
        answered(&service, "GET", "/moved", &[]),
        Some("GET /moved 200")
    );
}

#[test]
fn headers_that_say_how_a_body_travels_are_left_to_the_server() {
    let integer = json!({ "schema": { "type": "integer" } });
    let draft = draft(json!({ "/file": { "get": { "responses": { "200": {
        "headers": { "Content-Length": integer, "content-encoding": integer, "X-Pages": integer },
        "content": { "application/json; v={{header.x}}": { "example": 1 } },
    } } } } }));
    let headers: Vec<(&str, &str)> = draft.service.rules[0]
        .response
        .headers
        .iter()
        .map(|h| (h.name.as_str(), h.value.as_str()))
        .collect();
    assert_eq!(headers.len(), 2);
    assert_eq!(headers[1], ("X-Pages", "1"));
    // The type of the document, as it is written once the header is rendered.
    assert_eq!(
        headers[0].1,
        crate::engine::template::literal_template("application/json; v={{header.x}}")
    );
    assert_ne!(headers[0].1, "application/json; v={{header.x}}");
}

#[test]
fn a_mapping_may_name_its_schema_and_an_anchor_leads_nowhere() {
    let text = |reference: &str| {
        json!({
            "openapi": "3.0.0",
            "paths": { "/pet": { "get": { "responses": { "200": { "content": { "application/json": { "schema": { "$ref": reference } } } } } } } },
            "components": { "schemas": {
                "Pet": { "oneOf": [{ "$ref": "#/components/schemas/Dog" }], "discriminator": { "propertyName": "kind", "mapping": { "dog": "Dog" } } },
                "Dog": { "type": "object", "required": ["kind"], "properties": { "kind": { "type": "string" } } },
            } },
        })
        .to_string()
    };
    let pet = read(&text("#/components/schemas/Pet")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(body(&pet.service.rules[0])).unwrap(),
        json!({ "kind": "dog" })
    );
    let anchor = read(&text("#Pet")).unwrap();
    assert_eq!(body(&anchor.service.rules[0]), "");
    assert_eq!(
        anchor.skipped[0].reason,
        "The reference #Pet leads nowhere."
    );
}

#[test]
fn numbers_written_without_quotes_in_yaml_are_read() {
    let yaml = "openapi: 3.0.0\nservers:\n  - url: https://shop.example:{port}\n    variables:\n      port: {default: 8443}\npaths:\n  /a:\n    get:\n      responses:\n        200:\n          content:\n            application/json:\n              example: {id: 123456789012345678901234567890}\n";
    let service = read(yaml).unwrap().service;
    assert_eq!(service.real_target_url, "https://shop.example:8443");
    assert!(
        body(&service.rules[0]).contains("e29") || body(&service.rules[0]).contains("e+29"),
        "{}",
        body(&service.rules[0])
    );
}

#[test]
fn a_document_that_describes_too_much_for_one_service_is_refused() {
    let paths: serde_json::Map<String, Value> = (0..=1000)
        .map(|n| (format!("/p{n}"), json!({ "get": answers(&["200"]) })))
        .collect();
    let refusal = read(&document(Value::Object(paths))).unwrap_err();
    assert!(refusal.contains("1000"), "{refusal}");
    // Quotes, written with a backslash in the body, then with two more in the service.
    let paths = json!({ "/quotes": { "get": { "responses": { "200": { "description": "", "content": {
        "application/json": { "example": "\"".repeat(600_000) } } } } } } });
    let refusal = read(&document(paths)).unwrap_err();
    assert!(refusal.contains("in one go"), "{refusal}");
}

#[test]
fn what_is_not_an_api_description_is_refused_with_why() {
    for (text, part) in [
        ("", "OpenAPI"),
        ("hello", "OpenAPI"),
        ("{\"openapi\": ", "neither valid JSON nor valid YAML"),
        ("openapi: [", "neither valid JSON nor valid YAML"),
        ("{\"openapi\": \"4.0.0\"}", "OpenAPI"),
        ("{\"swagger\": \"1.2\"}", "OpenAPI"),
        ("openapi: 3.0.0\npaths: {}", "no operation"),
        ("openapi: 3.0.0\npaths:\n  /a:\n    get: {}", "GET /a"),
    ] {
        let refusal = read(text).unwrap_err();
        assert!(refusal.contains(part), "{text:?}: {refusal}");
    }
}

#[test]
fn a_document_of_several_texts_or_with_a_byte_order_mark_is_read_or_refused_never_half_read() {
    let one = "openapi: 3.0.0\npaths:\n  /a:\n    get:\n      responses:\n        200: {}\n";
    assert_eq!(
        read(&format!("\u{feff}{one}")).unwrap().service.rules.len(),
        1
    );
    let json = document(json!({ "/a": { "get": answers(&["200"]) } }));
    assert_eq!(
        read(&format!("\u{feff}{json}"))
            .unwrap()
            .service
            .rules
            .len(),
        1
    );
    let braces = "{openapi: 3.0.0, paths: {/a: {get: {responses: {200: {}}}}}}";
    assert_eq!(read(braces).unwrap().service.rules.len(), 1);
    assert_eq!(read(&format!("---\n{one}")).unwrap().service.rules.len(), 1);
    assert!(read(&format!("{one}---\n{one}")).is_err());
    assert!(read(&format!("{json}{json}")).is_err());
}

#[test]
fn a_part_of_a_path_that_a_rule_reads_otherwise_is_encoded_and_the_root_is_alone() {
    let service = draft(json!({
        "/": { "get": answers(&["200"]) },
        "/files/*": { "get": answers(&["200"]) },
        "/files/:id": { "get": answers(&["200"]) },
    }))
    .service;
    let answered = |path| answered(&service, "GET", path, &[]);
    assert_eq!(service.rules.len(), 3);
    for path in ["", "/files/*", "/files/:id"] {
        assert!(answered(path).is_some(), "{path:?}");
    }
    assert_ne!(answered("/files/*"), answered("/files/:id"));
    for path in ["/files", "/files/7", "/other"] {
        assert_eq!(answered(path), None, "{path:?}");
    }
}

#[test]
fn the_service_takes_a_name_and_a_target_the_api_accepts() {
    let of = |title: &str, url: &str| {
        let paths = json!({ "/a": { "get": answers(&["200"]) } });
        let text = json!({ "openapi": "3.0.0", "info": { "title": title }, "servers": [{ "url": url }], "paths": paths });
        let service = read(&text.to_string()).unwrap().service;
        validate_service(&service).unwrap();
        (service.name, service.real_target_url)
    };
    for (title, name) in [
        ("Commandes & Équipe — v2", "commandes-quipe-v2"),
        ("api", "imported-api"),
        ("API Orders", "imported-api-orders"),
        ("日本", "imported-api"),
        ("", "imported-api"),
    ] {
        assert_eq!(of(title, "/").0, name, "{title}");
    }
    for (url, target) in [
        ("https://shop.example/api/", "https://shop.example/api"),
        ("/api", ""),
        ("https://{region}.shop.example", ""),
        ("wss://shop.example", ""),
        ("javascript://x", ""),
    ] {
        assert_eq!(of("Shop", url).1, target, "{url}");
    }
}

#[tokio::test]
async fn the_route_answers_in_the_language_of_the_request() {
    use crate::i18n::Language;
    let refusal = |language| {
        crate::i18n::in_language(language, crate::server::api::openapi_refusal("openapi: ["))
    };
    assert!(
        refusal(Language::English)
            .await
            .contains("neither valid JSON nor valid YAML")
    );
    assert!(
        refusal(Language::French)
            .await
            .contains("n'est ni du JSON ni du YAML")
    );
}

#[test]
fn imported_fields_follow_the_service_locale() {
    // Shared by the OpenAPI and WSDL readers.
    for (field, kind) in [
        ("first_name", "FirstName"),
        ("surname", "LastName"),
        ("street", "StreetName"),
        ("city", "City"),
        ("zip", "Postcode"),
        ("telephone", "PhoneNumber"),
        ("iban", "Iban"),
    ] {
        assert_eq!(sample::of_name(field), Some(kind));
    }
}
