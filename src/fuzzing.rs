//! Entry points of the fuzz targets (fuzz/fuzz_targets/). Compiled by cargo-fuzz (`--cfg fuzzing`) and with the tests,
//! so that a change that breaks them is seen before the weekly campaign, never in the shipped binary: each one hands untrusted bytes to a parser or a matcher the way a request or an import reaches it,
//! and checks what must hold whatever the bytes. A panic, a timeout or a failed assertion is a finding.
use crate::engine::template::render_template;
use crate::engine::{MatchEngine, RequestData, TemplateContext};
use crate::models::{
    Condition, ConditionGroup, ConditionSource, MockConfig, Operator, Table, Tables,
};
use std::collections::HashMap;

/// Splits the input at its 0xFF bytes, which never occur in UTF-8 text, into the `N` fields of one case. Missing fields
/// are empty; the last one keeps the rest of the input.
fn fields<const N: usize>(data: &[u8]) -> [&[u8]; N] {
    let mut out = [&data[..0]; N];
    let mut rest = data;
    for slot in out.iter_mut().take(N - 1) {
        let end = rest.iter().position(|&b| b == 0xFF).unwrap_or(rest.len());
        *slot = &rest[..end];
        rest = rest.get(end + 1..).unwrap_or_default();
    }
    out[N - 1] = rest;
    out
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Query parameters as the interception reads them from a request's URL.
fn query_params(query: &[u8]) -> HashMap<String, String> {
    url::form_urlencoded::parse(query).into_owned().collect()
}

/// A rule's sub-path pattern (`/orders/:id`, `/files/*`) against the rest of a request's path.
pub fn sub_path(data: &[u8]) {
    let [pattern, path] = fields(data);
    let _ = crate::engine::matcher::match_path(&text(pattern), &text(path));
}

/// A request (query string, a header, a body) against one condition per source, all with the input's operator: what the
/// rule tester reports (`evaluate_group`) must agree with what production decides (`matches_group`).
pub fn request_conditions(data: &[u8]) {
    let [selector, query, header, body, key, operand] = fields(data);
    let operator = match selector.first().map_or(0, |b| b % 5) {
        0 => Operator::Eq(text(operand)),
        1 => Operator::Contains(text(operand)),
        2 => Operator::Regex(text(operand)),
        3 => Operator::InTable {
            table: "t".into(),
            column: "c".into(),
        },
        _ => Operator::Exists,
    };
    let key = text(key);
    let conditions: Vec<Condition> = [
        ConditionSource::QueryParam(key.clone()),
        ConditionSource::Header(key.clone()),
        ConditionSource::JsonPointer(key.clone()),
        ConditionSource::XPath(key.clone()),
        ConditionSource::FormField(key.clone()),
        ConditionSource::PathParam(key.clone()),
        ConditionSource::BodyRaw,
    ]
    .into_iter()
    .map(|source| Condition {
        source,
        operator: operator.clone(),
    })
    .collect();
    let req = RequestData {
        query_params: query_params(query),
        headers: HashMap::from([(key.clone(), text(header))]),
        body: body.to_vec(),
        content_type: None,
        path_params: HashMap::from([(key, text(operand))]),
        method: "POST".into(),
        remaining_path: String::new(),
        state: None,
        tables: Tables::from(vec![Table::new(
            "t",
            vec!["c".into()],
            vec![vec![text(operand)]],
        )])
        .into(),
    };
    for group in [
        ConditionGroup {
            all_of: conditions.clone(),
            any_of: Vec::new(),
        },
        ConditionGroup {
            all_of: Vec::new(),
            any_of: conditions,
        },
    ] {
        assert_eq!(
            MatchEngine::evaluate_group(&group, &req).matched,
            MatchEngine::matches_group(&group, &req, None),
            "the rule tester and production disagree"
        );
    }
}

/// An XML or SOAP body read through a slash-separated path, as conditions and `{{xpath.…}}` read it.
pub fn xml_path(data: &[u8]) {
    let [path, body] = fields(data);
    let _ = MatchEngine::extract_xpath(body, &text(path));
}

/// A response template rendered with a request's values (`{{query.…}}`, `{{json.…}}`, `{{xpath.…}}`, fake data, dates).
pub fn template(data: &[u8]) {
    let [template, query, body] = fields(data);
    let empty = HashMap::new();
    let query_params = query_params(query);
    let ctx = TemplateContext {
        path_params: &empty,
        query_params: &query_params,
        headers: &empty,
        request_body: body,
        request_path: "",
        seq_counter: 0,
        script_result: None,
        state: "",
        row: None,
    };
    let _ = render_template(&text(template), &ctx);
}

/// Exchanges as traffic observation keeps them (a path, a query string, a status, a response body and its kind),
/// through the rule suggestions: paths and bodies are whatever a proxied application and its backend sent. The calls
/// are cut at the 0xFE bytes, ten at most, so that every route lists all its paths. Checked: each suggested pattern
/// matches the paths it lists, the suggested rules, replayed on the calls they come from, answer exactly what the
/// backend answered, and the addresses of a backend that a service stands in front of are all rewritten
/// (`suggestion::links::check`).
pub fn suggestions(data: &[u8]) {
    use crate::server::observation::{ObservationKey, ObservedExchange};
    let mut endpoints: Vec<(ObservationKey, Vec<ObservedExchange>)> = Vec::new();
    for call in data.split(|&b| b == 0xFE).take(10) {
        let [selector, path, query, body] = fields(call);
        let selector = selector.first().copied().unwrap_or(0);
        let status = [200, 201, 404, 500][usize::from(selector % 4)];
        let content_type =
            ["application/json", "text/xml", "text/plain"][usize::from(selector / 4 % 3)];
        let mut exchange = ObservedExchange::new(
            query_params(query),
            HashMap::new(),
            b"",
            None,
            status,
            HashMap::new(),
            body,
            Some(content_type.into()),
        );
        exchange.request_host = Some("mimic.test".into());
        let path = text(path);
        match endpoints.iter_mut().find(|(key, _)| key.sub_path == path) {
            Some((_, exchanges)) => exchanges.push(exchange),
            None => endpoints.push((
                ObservationKey {
                    group_name: None,
                    service_name: "fuzz".into(),
                    method: "GET".into(),
                    sub_path: path,
                    operation: None,
                },
                vec![exchange],
            )),
        }
    }
    if let Err(failure) = crate::server::suggestion::replay::check(&endpoints) {
        panic!("{failure}");
    }
    if let Err(failure) = crate::server::suggestion::links::check(&endpoints) {
        panic!("{failure}");
    }
}

/// The hexadecimal text that raw TCP mocks keep in YAML: any bytes encode and decode back to themselves, and any text
/// that decodes re-encodes to the same bytes.
#[cfg(feature = "tcp-mock")]
pub fn tcp_hex(data: &[u8]) {
    use crate::tcp::hex::{decode, encode};
    assert_eq!(decode(&encode(data)).as_deref(), Ok(data));
    if let Ok(bytes) = decode(&text(data)) {
        assert_eq!(decode(&encode(&bytes)), Ok(bytes));
    }
}

/// A configuration imported through `PUT /api/config`: parsed from JSON and checked as the API checks it, then written
/// and read back the way the store keeps it (YAML), which must give the same configuration.
pub fn config_import(data: &[u8]) {
    let Ok(config) = serde_json::from_slice::<MockConfig>(data) else {
        return;
    };
    let Some(config) = crate::server::accepted_import(config) else {
        return;
    };
    let yaml = yaml_serde::to_string(&config).expect("an accepted configuration serializes");
    let stored: MockConfig =
        yaml_serde::from_str(&yaml).expect("the store reads back what it wrote");
    assert_eq!(
        stored, config,
        "the configuration changed on its way through the file:\n{yaml}"
    );
}

/// A document imported through `POST /api/import/openapi`: whatever it holds, the service read from it is one the API
/// takes, and a JSON body is JSON once its template is rendered.
pub fn openapi(data: &[u8]) {
    let Ok(draft) = crate::server::openapi::read(&text(data)) else {
        return;
    };
    let service = &draft.service;
    if let Err(refusal) = crate::server::validation::validate_service(service) {
        panic!("{}: {}", refusal.field, refusal.message);
    }
    for rule in &service.rules {
        let headers = &rule.response.headers;
        let json = headers
            .iter()
            .any(|h| h.name == "Content-Type" && h.value == "application/json");
        for fragment in &rule.response.body {
            let crate::models::BodyFragment::Template { template } = fragment else {
                panic!("a body that is not a template: {fragment:?}");
            };
            let body = rendered(template);
            if json && let Err(e) = serde_json::from_str::<serde::de::IgnoredAny>(&body) {
                panic!("{}: {e}: {body}", rule.name);
            }
        }
    }
}

/// The files imported through `POST /api/import/wsdl`, separated by a zero byte: whatever they hold, the service read
/// from them is one the API takes, an envelope is well-formed XML once its template is rendered, and the WSDL that the
/// service gives back describes the same operations.
pub fn wsdl(data: &[u8]) {
    let files: Vec<_> = text(data)
        .split('\0')
        .enumerate()
        .map(|(n, text)| crate::server::wsdl::File {
            name: format!("{n}.xsd"),
            text: text.to_string(),
        })
        .collect();
    let Ok(draft) = crate::server::wsdl::read(&files) else {
        return;
    };
    let service = &draft.service;
    if let Err(refusal) = crate::server::validation::validate_service(service) {
        panic!("{}: {}", refusal.field, refusal.message);
    }
    for rule in &service.rules {
        for fragment in &rule.response.body {
            let crate::models::BodyFragment::Template { template } = fragment else {
                panic!("a body that is not a template: {fragment:?}");
            };
            let body = rendered(template);
            // The files are given as they were written, whatever a stricter reader says of them.
            if rule.name.starts_with('?') {
                if files.len() == 1 {
                    let read = crate::server::wsdl::read(&[crate::server::wsdl::File {
                        name: files[0].name.clone(),
                        text: body,
                    }]);
                    assert_eq!(
                        operations(&read.expect("read once already")),
                        operations(&draft)
                    );
                }
            } else if let Err(e) = well_formed(&body) {
                panic!("{}: {e}: {body}", rule.name);
            }
        }
    }
}

fn operations(draft: &crate::server::openapi::Draft) -> Vec<&crate::models::Rule> {
    let rules = draft.service.rules.iter();
    rules.filter(|rule| rule.method == "POST").collect()
}

/// Whether each element is closed by its own name, and each of its attributes is written once.
fn well_formed(xml: &str) -> Result<(), String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::reader::Reader::from_str(xml);
    let mut open = 0_usize;
    loop {
        let event = reader.read_event().map_err(|e| e.to_string())?;
        let (Event::Start(start) | Event::Empty(start)) = &event else {
            match event {
                Event::End(_) => open -= 1,
                Event::Eof if open == 0 => return Ok(()),
                Event::Eof => return Err("an element is not closed".into()),
                _ => {}
            }
            continue;
        };
        open += usize::from(matches!(event, Event::Start(_)));
        for attribute in start.attributes() {
            let attribute = attribute.map_err(|e| e.to_string())?;
            attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_err(|e| e.to_string())?;
        }
    }
}

/// A template rendered for a request that holds nothing.
fn rendered(template: &str) -> String {
    let (none, no_body) = (HashMap::new(), Vec::new());
    let context = TemplateContext {
        path_params: &none,
        query_params: &none,
        headers: &none,
        request_body: &no_body,
        request_path: "",
        seq_counter: 0,
        script_result: None,
        state: "",
        row: None,
    };
    render_template(template, &context)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_operator_is_judged_alike_by_the_tester_and_production() {
        for selector in 0..5 {
            let case = [&[selector][..], b"k=v", b"v", b"{\"k\":\"v\"}", b"k", b"v"];
            request_conditions(&case.join(&0xFF));
        }
    }
}
