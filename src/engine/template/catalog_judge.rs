// The interface's help on templates (`frontend/src/lib/template-catalog.json`: the variables it suggests, the pipes
// with an example each, and the mistakes it warns about) judged by the engine that renders them. Every pipe example
// must give its output here, every trap the output the warning announces (an unknown pipe leaves the value as it is,
// a number argument that is not a number gives what the warning says), and every suggested variable a value.
//
// What it does not see: a pipe or variable of the engine that the catalogue leaves out (the engine has no list to
// compare with), and `script.`, which needs a script result.
use super::*;
use serde_json::Value;

const CATALOG: &str = include_str!("../../../frontend/src/lib/template-catalog.json");

fn catalog() -> Value {
    serde_json::from_str(CATALOG).expect("the catalogue is JSON")
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("{key} in {v}"))
}

fn render(template: &str, body: &str) -> String {
    let path: HashMap<String, String> = [("k".to_string(), "v".to_string())].into();
    let (query, mut headers) = (path.clone(), path.clone());
    headers.insert("host".to_string(), "localhost:7342".to_string());
    let table = serde_json::json!({"name": "t", "columns": ["k"], "rows": [["v"]]});
    let table: crate::models::Table = serde_json::from_value(table).unwrap();
    let ctx = TemplateContext {
        row: table.row("k", "v"),
        state: crate::models::START,
        path_params: &path,
        query_params: &query,
        headers: &headers,
        request_body: body.as_bytes(),
        request_path: "/svc/orders",
        seq_counter: 7,
        script_result: None,
    };
    render_template(template, &ctx)
}

fn literal(input: &str, pipe: &str) -> String {
    format!("{{{{\"{input}\" | {pipe}}}}}")
}

#[test]
fn every_pipe_example_gives_its_output() {
    for pipe in catalog()["pipes"].as_array().unwrap() {
        let template = literal(text(pipe, "input"), text(pipe, "insert"));
        assert_eq!(render(&template, ""), text(pipe, "output"), "{template}");
        assert!(
            text(pipe, "insert").starts_with(text(pipe, "name")),
            "{pipe}"
        );
    }
}

#[test]
fn every_trap_gives_what_its_warning_announces() {
    for trap in catalog()["traps"].as_array().unwrap() {
        let template = literal(text(trap, "input"), text(trap, "pipe"));
        assert_eq!(render(&template, ""), text(trap, "output"), "{template}");
    }
}

#[test]
fn every_suggested_variable_gives_a_value_and_an_unknown_one_none() {
    let catalog = catalog();
    for variable in catalog["variables"].as_array().unwrap() {
        let Some(probe) = variable["probe"].as_str() else {
            continue;
        };
        let body = variable["body"].as_str().unwrap_or("");
        let value = render(&format!("{{{{{probe}}}}}"), body);
        assert!(!value.is_empty(), "{probe}");
        assert!(probe.starts_with(text(variable, "insert")), "{variable}");
    }
    let unknown = text(&catalog, "unknownVariable");
    assert_eq!(render(&format!("{{{{{unknown}}}}}"), ""), "");
}

#[test]
fn every_fake_kind_gives_a_value() {
    for kind in catalog()["fake"].as_array().unwrap() {
        let kind = kind.as_str().unwrap();
        assert!(
            !render(&format!("{{{{fake.{kind}}}}}"), "").is_empty(),
            "{kind}"
        );
    }
}

#[test]
fn the_catalogue_offers_each_local_format() {
    let catalog = catalog();
    for kind in [
        "FirstName",
        "LastName",
        "StreetName",
        "City",
        "Postcode",
        "FullAddress",
        "PhoneNumber",
        "Iban",
    ] {
        assert!(
            catalog["fake"]
                .as_array()
                .unwrap()
                .contains(&Value::from(kind)),
            "{kind}"
        );
    }
}

#[test]
fn existing_templates_keep_their_draws() {
    crate::test_seed::draw_from(1525);
    // A snapshot of a specific stream has no expected value for an exploration seed.
    if fastrand::get_seed() != 1525 {
        return;
    }
    let sample = render(
        "{{fake.FirstName}} {{fake.LastName}} {{fake.StreetName}} {{fake.PhoneNumberFR}} {{fake.CityFR}} {{fake.PostcodeFR}} {{fake.FullAddressFR}} {{fake.IbanFR}} {{fake.Email}}",
        "",
    );
    assert_eq!(
        sample,
        "Sophie Petit Place du Commerce 0687222935 Le Havre 77689 174 Impasse Voltaire, 91327 Toulon FR7653468924126523723107239 bob.fournier329@mock.dev"
    );
}
