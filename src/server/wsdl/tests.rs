//! What a WSDL becomes, rule by rule, and what is refused. The envelopes are judged as a whole by a schema validator, on
//! documents drawn at random (`frontend/e2e/wsdl-import.spec.js`).
use super::simple::{Facets, Kind, Means, Simple, Value, compile};
use super::*;
use crate::engine::{MatchEngine, RequestData};
use crate::server::validation::validate_service;

const PUBLIC: &str = include_str!("public/customer-service.wsdl");

fn files(texts: &[(&str, &str)]) -> Vec<File> {
    let file = |(name, text): &(&str, &str)| File {
        name: name.to_string(),
        text: text.to_string(),
    };
    texts.iter().map(file).collect()
}

/// A WSDL of these schemas and operations, `name` or `name|action`: the operation `a` asks the element `t:a` and
/// answers `t:aAnswer`, in SOAP 1.1 then 1.2.
fn wsdl(schemas: &str, operations: &[&str]) -> String {
    let (mut messages, mut asked, mut bound) =
        (String::new(), String::new(), [const { String::new() }; 2]);
    for operation in operations {
        let (name, action) = operation.split_once('|').unwrap_or((operation, ""));
        // `a-2` asks the same element as `a`.
        let element = name.split('-').next().unwrap();
        messages += &format!(
            r#"<message name="{name}"><part name="p" element="t:{element}"/></message>
            <message name="{name}Answer"><part name="p" element="t:{element}Answer"/></message>"#
        );
        asked += &format!(
            r#"<operation name="{name}"><input message="t:{name}"/><output message="t:{name}Answer"/></operation>"#
        );
        for (soap, bound) in ["s", "s12"].iter().zip(&mut bound) {
            *bound += &format!(
                r#"<operation name="{name}"><{soap}:operation soapAction="{action}"/>
                <input><{soap}:body use="literal"/></input><output><{soap}:body use="literal"/></output></operation>"#
            );
        }
    }
    let [first, second] = bound;
    format!(
        r#"<definitions xmlns="http://schemas.xmlsoap.org/wsdl/" xmlns:s="http://schemas.xmlsoap.org/wsdl/soap/"
            xmlns:s12="http://schemas.xmlsoap.org/wsdl/soap12/" xmlns:xs="http://www.w3.org/2001/XMLSchema"
            xmlns:t="urn:t" targetNamespace="urn:t">
        <types>{schemas}</types>{messages}<portType name="port">{asked}</portType>
        <binding name="b" type="t:port"><s:binding/>{first}</binding>
        <binding name="b12" type="t:port"><s12:binding/>{second}</binding>
        <service name="Orders"><port name="p" binding="t:b"><s:address location="https://example.com/orders/"/></port>
        <port name="p12" binding="t:b12"/></service></definitions>"#
    )
}

fn schema(inside: &str) -> String {
    format!(
        r#"<xs:schema targetNamespace="urn:t" elementFormDefault="qualified">{inside}</xs:schema>"#
    )
}

/// The draft without the rules that give its files, which `whole` keeps.
fn draft(texts: &[(&str, &str)]) -> Draft {
    let mut draft = whole(texts);
    draft
        .service
        .rules
        .retain(|rule| !rule.name.starts_with('?'));
    draft
}

fn whole(texts: &[(&str, &str)]) -> Draft {
    let draft = read(&files(texts)).unwrap();
    validate_service(&draft.service).unwrap();
    draft
}

/// The draft of a WSDL whose operation `a` answers an element of these contents.
fn answering(inside: &str, others: &str) -> Draft {
    let schema = schema(&format!(
        r#"<xs:element name="a"/><xs:element name="aAnswer">{inside}</xs:element>{others}"#
    ));
    draft(&[("a.wsdl", &wsdl(&schema, &["a"]))])
}

fn body(rule: &Rule) -> &str {
    match rule.response.body.as_slice() {
        [BodyFragment::Template { template }] => template,
        [] => "",
        other => panic!("{other:?}"),
    }
}

/// What is inside `<t:aAnswer>`, its lines joined.
fn inside(draft: &Draft) -> String {
    let body = body(draft.service.rules.last().unwrap());
    let body = body.split_once("<tns:aAnswer").expect(body).1;
    if body.starts_with("/>") {
        return String::new();
    }
    let body = body.split("</tns:aAnswer>").next().unwrap();
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    lines.concat().trim_start_matches('>').to_string()
}

fn reasons(draft: &Draft) -> Vec<(&str, &str)> {
    let said = |s: &'_ Skipped| (s.place.len(), s.reason.len());
    assert!(draft.skipped.iter().map(said).all(|(_, reason)| reason > 0));
    draft
        .skipped
        .iter()
        .map(|s| (s.place.as_str(), s.reason.as_str()))
        .collect()
}

fn refusal(texts: &[(&str, &str)]) -> String {
    read(&files(texts)).map(|_| ()).unwrap_err()
}

/// The name of the rule that answers a request, as the server chooses it.
fn answered<'a>(service: &'a Service, headers: &[(&str, &str)], element: &str) -> Option<&'a str> {
    let request = RequestData {
        tables: Default::default(),
        state: None,
        query_params: HashMap::new(),
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body: format!(
            r#"<e:Envelope xmlns:e="urn:e"><e:Header/><e:Body>{element}</e:Body></e:Envelope>"#
        )
        .into_bytes(),
        content_type: None,
        path_params: HashMap::new(),
        method: "POST".into(),
        remaining_path: "/any/path".into(),
    };
    MatchEngine::first_match(&service.rules, &request).map(|(rule, _)| rule.name.as_str())
}

#[test]
fn a_public_wsdl_becomes_a_service() {
    let draft = draft(&[("customer-service.wsdl", PUBLIC)]);
    let service = &draft.service;
    assert_eq!(service.name, "customerserviceservice");
    assert_eq!(
        service.real_target_url,
        "http://localhost:9090/CustomerServicePort"
    );
    let answers: Vec<_> = service
        .rules
        .iter()
        .map(|r| (r.name.as_str(), r.response.status))
        .collect();
    // An operation that answers nothing is only told that its message arrived.
    assert_eq!(
        answers,
        [
            ("updateCustomer", 202),
            ("getCustomersByName, NoSuchCustomerException", 500),
            ("getCustomersByName", 200),
        ]
    );
    assert_eq!(body(&service.rules[0]), "");
    assert!(service.rules[0].response.headers.is_empty());
    assert_eq!(
        service.rules[2].response.headers[0].value,
        "text/xml; charset=utf-8"
    );
    assert_eq!(
        body(&service.rules[2]),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/" xmlns:tns="http://customerservice.example.com/">
  <soap:Body>
    <tns:getCustomersByNameResponse>
      <return>
        <customerId>1</customerId>
        <name>string</name>
        <address>string</address>
        <numOrders>1</numOrders>
        <revenue>1</revenue>
        <test>1</test>
        <birthDate>{{now_iso | first(10)}}</birthDate>
        <type>PRIVATE</type>
      </return>
    </tns:getCustomersByNameResponse>
  </soap:Body>
</soap:Envelope>
"#
    );
    assert_eq!(
        body(&service.rules[1]),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/" xmlns:tns="http://customerservice.example.com/">
  <soap:Body>
    <soap:Fault>
      <faultcode>soap:Server</faultcode>
      <faultstring>NoSuchCustomerException</faultstring>
      <detail>
        <tns:NoSuchCustomer>
          <customerName>string</customerName>
        </tns:NoSuchCustomer>
      </detail>
    </soap:Fault>
  </soap:Body>
</soap:Envelope>
"#
    );
    assert_eq!(reasons(&draft), []);
}

/// What the service answers to `GET http://mock/orders?<query>`, as a client reads it.
fn served(service: &Service, query: &str) -> Option<String> {
    let headers = HashMap::from([("host".to_string(), "mock".to_string())]);
    let query_params: HashMap<String, String> = url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect();
    let request = RequestData {
        tables: Default::default(),
        state: None,
        query_params: query_params.clone(),
        headers: headers.clone(),
        body: Vec::new(),
        content_type: None,
        path_params: HashMap::new(),
        method: "GET".into(),
        remaining_path: String::new(),
    };
    let (rule, params) = MatchEngine::first_match(&service.rules, &request)?;
    let ctx = crate::engine::TemplateContext {
        row: None,
        state: crate::models::START,
        path_params: &params,
        query_params: &query_params,
        headers: &headers,
        request_body: b"",
        request_path: "/orders",
        seq_counter: 0,
        script_result: None,
    };
    Some(crate::engine::template::render_template(body(rule), &ctx))
}

#[test]
fn a_client_loads_the_wsdl_and_its_files_from_the_mock() {
    let xs = r#"xmlns:xs="http://www.w3.org/2001/XMLSchema""#;
    let types = format!(
        r#"<?xml version="1.0" encoding="ISO-8859-1"?>
<!-- {{{{kept}}}} --><xs:schema {xs} targetNamespace="urn:t" elementFormDefault="qualified"><xs:include schemaLocation='http://h/a/more%20types.xsd'/><xs:import namespace="urn:gone" schemaLocation="gone.xsd"/><xs:element name="a"/></xs:schema>"#
    );
    let more = format!(r#"<xs:schema {xs}><xs:element name="aAnswer"/></xs:schema>"#);
    let schema = r#"<xs:schema><xs:import namespace="urn:t" schemaLocation="https://example.com/orders?xsd=1"/></xs:schema>"#;
    let main = wsdl(schema, &["a"]);
    let service = whole(&[
        ("orders.wsdl", &main),
        ("more types.xsd", &more),
        ("types.xsd", &types),
    ])
    .service;
    assert_eq!(service.wsdl_mode, WsdlMode::Mock);
    let expected = main
        .replace("https://example.com/orders/", "http://mock/orders")
        .replace(
            "https://example.com/orders?xsd=1",
            "http://mock/orders?xsd=types.xsd",
        );
    for query in ["wsdl", "WSDL", "wsdl="] {
        assert_eq!(served(&service, query).as_deref(), Some(&*expected));
    }
    // The declaration is gone, since the text is sent in UTF-8, and nothing in it was read as a template.
    let expected = types.split_once("?>\n").unwrap().1.replace(
        "http://h/a/more%20types.xsd",
        "http://mock/orders?xsd=more%20types.xsd",
    );
    assert_eq!(served(&service, "xsd=types.xsd"), Some(expected));
    assert_eq!(served(&service, "xsd=more%20types.xsd"), Some(more));
    assert_eq!(served(&service, "xsd=other.xsd"), None);
    assert_eq!(served(&service, ""), None);
}

#[test]
fn files_without_a_name_of_their_own_are_told_apart() {
    let own = schema(r#"<xs:element name="a"/><xs:element name="aAnswer"/>"#);
    let part = |n: usize| {
        format!(r#"<definitions xmlns="http://schemas.xmlsoap.org/wsdl/" name="p{n}"/>"#)
    };
    let long = format!("{}.wsdl", "x".repeat(300));
    let texts = [
        ("3", part(1)),
        ("3", part(2)),
        ("", wsdl(&own, &["a"])),
        ("", part(4)),
        (&long, part(5)),
    ];
    let texts: Vec<(&str, &str)> = texts.iter().map(|(name, text)| (*name, &**text)).collect();
    let service = whole(&texts).service;
    // The one that offers a service is the WSDL, wherever it stands.
    assert!(served(&service, "wsdl").unwrap().contains("Orders"));
    for (query, name) in [("3", "p1"), ("2", "p2"), ("4", "p4"), ("5", "p5")] {
        let text = served(&service, &format!("wsdl={query}")).unwrap();
        assert!(text.contains(name), "{query}: {text}");
    }
}

#[test]
fn a_service_with_its_files_and_faults_still_fits_in_the_configuration() {
    let config_of = |service: Service| {
        let config = crate::models::MockConfig {
            services: vec![service],
            ..crate::models::MockConfig::empty()
        };
        yaml_serde::to_string(&config).unwrap().len()
    };
    let own = schema(r#"<xs:element name="a"/><xs:element name="aAnswer"/>"#);
    let lines = |count: usize| {
        let text = wsdl(&own, &["a"]);
        text.replace("<types>", &format!("{}<types>", "<!-- -->\n".repeat(count)))
    };
    let kept = whole(&[("a.wsdl", &lines(20_000))]).service;
    assert_eq!(kept.rules.len(), 3);
    assert!(config_of(kept) < 530 * 1024);
    let left = whole(&[("a.wsdl", &lines(60_000))]);
    assert_eq!((left.service.rules.len(), left.skipped.len()), (2, 1));
    // As many addresses as a hostile file may hold: each would grow with the path of the request.
    let addresses = format!(
        "<s:address location=''/>{}",
        "<s:address location=''/>".repeat(1000)
    );
    let many = wsdl(&own, &["a"]).replace("</definitions>", &format!("{addresses}</definitions>"));
    assert_eq!(whole(&[("a.wsdl", &many)]).service.rules.len(), 2);
    // Each operation with a fault: the group keeps room for other rules.
    let names: Vec<String> = (0..200).map(|n| format!("a-{n}|urn:{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let failing = wsdl(&own, &names).replace(
        "</operation>",
        r#"<fault name="Gone" message="t:a-1"/></operation>"#,
    );
    let draft = whole(&[("a.wsdl", &failing)]);
    assert_eq!(draft.service.rules.len(), 500);
    assert_eq!(
        draft.skipped[0].reason,
        "The service would be too large with a rule for every fault: 301 of them have none."
    );
}

#[test]
fn an_address_leads_to_the_file_it_names_or_is_told() {
    let xs = r#"xmlns:xs="http://www.w3.org/2001/XMLSchema""#;
    let part = |target: &str, inside: &str| {
        format!(r#"<xs:schema {xs} targetNamespace="{target}">{inside}</xs:schema>"#)
    };
    let import = |namespace: &str, location: &str| {
        format!(r#"<xs:import namespace="{namespace}" schemaLocation="{location}"/>"#)
    };
    let service = |imports: String, files: &[(&str, &str)]| {
        let own = schema(&format!(
            r#"{imports}<xs:element name="a"/><xs:element name="aAnswer"/>"#
        ));
        let main = wsdl(&own, &["a"]);
        whole(&[&[("", main.as_str())], files].concat())
    };
    // Named by the service that generated them, three files of one namespace.
    let (one, two) = (
        part(
            "urn:1",
            r#"<xs:include schemaLocation="http://real/orders?xsd=2.xsd"/>"#,
        ),
        part("urn:1", ""),
    );
    let imports = import("urn:1", "http://real/orders?xsd=1.xsd");
    let draft = service(
        imports,
        &[("1.xsd", &one), ("2.xsd", &two), ("3.xsd", &two)],
    );
    assert_eq!(reasons(&draft), []);
    let first = served(&draft.service, "xsd=1.xsd").unwrap();
    assert!(first.contains("http://mock/orders?xsd=2.xsd"), "{first}");
    let main = served(&draft.service, "wsdl").unwrap();
    assert!(main.contains("http://mock/orders?xsd=1.xsd"), "{main}");
    // One name for two files: the namespace tells them. An address without a name does not lead to the pasted text.
    let (one, two) = (part("urn:1", "<!--one-->"), part("urn:2", "<!--two-->"));
    let imports = import("urn:1", "v1/types.xsd")
        + &*import("urn:2", "v2/Types.xsd")
        + &*import("urn:3", "http://real/");
    let draft = service(imports, &[("v1/types.xsd", &one), ("v2/Types.xsd", &two)]);
    let main = served(&draft.service, "wsdl").unwrap();
    let to: Vec<&str> = main.split("schemaLocation=\"").skip(1).collect();
    for (at, text) in ["one", "two"].iter().enumerate() {
        let address = to[at].split('"').next().unwrap();
        let query = address.split_once('?').unwrap().1;
        assert!(
            served(&draft.service, query).unwrap().contains(text),
            "{address}"
        );
    }
    assert!(to[2].starts_with("http://real/\""), "{main}");
    // Two files may be the one that is asked: said, and left as it was.
    let imports = import("urn:1", "http://real/orders?xsd=9");
    let draft = service(imports, &[("a.xsd", &one), ("b.xsd", &one)]);
    assert!(reasons(&draft)[0].1.starts_with("Several files"));
    assert!(
        served(&draft.service, "wsdl")
            .unwrap()
            .contains("orders?xsd=9")
    );
}

#[test]
fn a_fault_is_answered_on_request() {
    let elements = ["a", "aAnswer", "Gone", "GoneFor"]
        .map(|name| format!(r#"<xs:element name="{name}" type="xs:int"/>"#));
    let never = r#"<xs:element name="Never" abstract="true"/>"#;
    let text = wsdl(&schema(&(elements.concat() + never)), &["a"])
        .replace(
            r#"<output message="t:aAnswer"/>"#,
            r#"<output message="t:aAnswer"/><fault name="Gone" message="t:Gone"/><fault name="Gone" message="t:GoneFor"/>
            <fault name="GoneFor" message="t:GoneFor"/><fault name="Typed" message="t:Typed"/>
            <fault name="Métier" message="t:Gone"/><fault name="Never" message="t:Never"/>"#,
        )
        .replace(
            "<portType",
            r#"<message name="Gone"><part name="p" element="t:Gone"/></message><message name="GoneFor"><part name="p"
            element="t:GoneFor"/></message><message name="Typed"><part name="p" type="xs:int"/></message>
            <message name="Never"><part name="p" element="t:Never"/></message><portType"#,
        );
    let draft = draft(&[("a.wsdl", &text)]);
    let left = "Its faults have no rule: Typed.";
    let said = reasons(&draft);
    assert_eq!(said[..2], [("a", left), ("a (SOAP 1.2)", left)]);
    assert!(
        said[2].0.ends_with(", Never") && said[3].0.ends_with(", Never"),
        "{said:?}"
    );
    let content = ("content-type", "application/soap+xml");
    for (prefer, suffix) in [
        ("fault=Gone", ", Gone"),
        ("respond-async, fault=\"GoneFor\"; x=1", ", GoneFor"),
        ("fault=M%C3%A9tier", ", Métier"),
        ("fault=Gon", ""),
        ("code=500", ""),
        ("default=Gone", ""),
    ] {
        for (headers, name) in [(&[][..], "a"), (&[content][..], "a (SOAP 1.2)")] {
            let headers: Vec<_> = headers
                .iter()
                .copied()
                .chain([("prefer", prefer)])
                .collect();
            let rule = answered(&draft.service, &headers, "<a/>");
            assert_eq!(rule, Some(&*format!("{name}{suffix}")), "{prefer}");
        }
    }
    let newer = draft
        .service
        .rules
        .iter()
        .find(|r| r.name == "a (SOAP 1.2), Gone");
    let newer = newer.unwrap();
    assert_eq!(newer.response.status, 500);
    assert!(
        body(newer).contains("<soap:Code><soap:Value>soap:Receiver</soap:Value></soap:Code>"),
        "{}",
        body(newer)
    );
}

#[test]
fn what_a_service_cannot_hold_is_left_out_faults_first() {
    let own = schema(r#"<xs:element name="a"/><xs:element name="aAnswer"/>"#);
    let text = wsdl(&own, &["a"])
        .replace(
            r#"<output message="t:aAnswer"/>"#,
            r#"<output message="t:aAnswer"/><fault name="Gone" message="t:a"/>"#,
        )
        .replace("<types>", &format!("<!--{}--><types>", "-".repeat(3000)));
    let files = files(&[("a.wsdl", &text)]);
    let made = |service, rules| {
        let limits = Limits {
            service,
            rules,
            ..LIMITS
        };
        let draft = read_within(&files, &limits).unwrap();
        let size = serde_json::to_string(&draft.service).unwrap().len();
        assert!(size <= service, "{size} for {service}");
        let count =
            |of: fn(&str) -> bool| draft.service.rules.iter().filter(|r| of(&r.name)).count();
        let served = count(|name| name.starts_with('?'));
        assert_eq!(draft.service.wsdl_mode == WsdlMode::Mock, served > 0);
        (
            served,
            count(|name| name.contains("Gone")),
            draft.skipped.len(),
        )
    };
    assert_eq!(made(LIMITS.service, LIMITS.rules), (1, 2, 0));
    let whole = serde_json::to_string(&whole(&[("a.wsdl", &text)]).service);
    let whole = whole.unwrap().len();
    // The faults fill half of the rules at most, the operations and the files included.
    assert_eq!(made(whole + 10, 10), (1, 2, 0));
    assert_eq!(made(whole + 10, 8), (1, 1, 1));
    assert_eq!(made(whole - 100, 10), (1, 1, 1));
    // They take what the files are too large for.
    assert_eq!(made(whole - 2500, 10), (0, 2, 1));
    assert_eq!(made(LIMITS.service, 2), (0, 0, 2));
}

#[test]
fn a_request_finds_the_rule_of_its_operation() {
    let elements =
        ["a", "aAnswer", "b", "bAnswer"].map(|name| format!(r#"<xs:element name="{name}"/>"#));
    let text = wsdl(
        &schema(&elements.concat()),
        &["a|urn:go?a", "a-2|urn:go?a2", "b"],
    );
    let service = draft(&[("a.wsdl", &text)]).service;
    assert_eq!(service.rules.len(), 6);
    let said = |action: &'static str| ("soapaction", action);
    let a = "<x:a xmlns:x='urn:t'><c/></x:a>";
    for (headers, element, rule) in [
        (vec![said("urn:go?a")], a, Some("a")),
        (vec![said("\"urn:go?a\"")], a, Some("a")),
        (vec![said("\"urn:go?a2\"")], a, Some("a-2")),
        (vec![said("urn:goa")], a, None),
        (vec![], a, None),
        (vec![said("urn:go?a")], "<b/>", Some("b")),
        // An operation without an action is known by its element alone.
        (vec![said("\"\"")], "<b/>", Some("b")),
        (vec![], "<b/>", Some("b")),
        (vec![], "<c/>", None),
        (
            vec![("content-type", "application/soap+xml; charset=utf-8")],
            "<b/>",
            Some("b (SOAP 1.2)"),
        ),
        // The action is asked only where two operations start with the same element.
        (
            vec![("content-type", "application/soap+xml; action=\"urn:go?a2\"")],
            a,
            Some("a-2 (SOAP 1.2)"),
        ),
        (
            vec![(
                "content-type",
                "application/soap+xml;action=urn:go?a; charset=utf-8",
            )],
            a,
            Some("a (SOAP 1.2)"),
        ),
        (vec![("content-type", "application/soap+xml")], a, None),
    ] {
        assert_eq!(
            answered(&service, &headers, element),
            rule,
            "{headers:?} {element}"
        );
    }
    let of_12 = |rule: &&Rule| rule.name.ends_with("(SOAP 1.2)");
    let newer: Vec<&Rule> = service.rules.iter().filter(of_12).collect();
    assert_eq!(newer.len(), 3);
    for rule in newer {
        assert_eq!(
            rule.response.headers[0].value,
            "application/soap+xml; charset=utf-8"
        );
        assert!(
            body(rule).contains("\"http://www.w3.org/2003/05/soap-envelope\""),
            "{}",
            body(rule)
        );
    }
}

#[test]
fn two_operations_that_the_same_request_would_call_are_told() {
    let text = wsdl(
        &schema(r#"<xs:element name="a"/><xs:element name="aAnswer"/>"#),
        &["a|x", "a-2|x"],
    );
    let draft = draft(&[("a.wsdl", &text)]);
    assert_eq!(draft.service.rules.len(), 2);
    let reason = "Another operation answers the same request already.";
    assert_eq!(
        reasons(&draft),
        [("a-2 (SOAP 1.2)", reason), ("a-2", reason)]
    );
}

/// One line per part of a schema, as the table at the top of `sample.rs` tells them.
#[test]
fn each_part_of_a_schema_becomes_what_it_says() {
    let complex = |inside: &str| format!("<xs:complexType>{inside}</xs:complexType>");
    let sequence = |inside: &str| complex(&format!("<xs:sequence>{inside}</xs:sequence>"));
    let base = r#"<xs:complexType name="Base"><xs:sequence><xs:element name="x" type="xs:int"/><xs:element name="y" type="xs:int" minOccurs="0"/></xs:sequence><xs:attribute name="k" type="xs:int"/><xs:attribute name="l" type="xs:int"/></xs:complexType>"#;
    let extends = |what: &str, inside: &str| {
        complex(&format!(
            r#"<xs:complexContent><xs:{what} base="t:Base">{inside}</xs:{what}></xs:complexContent>"#
        ))
    };
    let node = r#"<xs:complexType name="Node"><xs:sequence><xs:element name="next" type="t:Node" OCCURS/></xs:sequence></xs:complexType>"#;
    for (schema, others, expected) in [
        (
            sequence(r#"<xs:element name="v" type="xs:int" fixed="7"/>"#),
            "",
            "<tns:v>7</tns:v>",
        ),
        (
            sequence(r#"<xs:element name="v" default="a &lt; {{b}}"/>"#),
            "",
            "<tns:v/>",
        ),
        (
            sequence(r#"<xs:element name="v" type="xs:string" default="a &lt; {{b}}"/>"#),
            "",
            r#"<tns:v>a &lt; {{"{{"}}b}}</tns:v>"#,
        ),
        (
            sequence(r#"<xs:element name="v" form="unqualified" type="xs:int"/>"#),
            "",
            "<v>1</v>",
        ),
        (
            sequence(r#"<xs:element name="v" type="xs:int" minOccurs="2" maxOccurs="5"/>"#),
            "",
            "<tns:v>1</tns:v><tns:v>1</tns:v>",
        ),
        (
            sequence(r#"<xs:element name="v" type="xs:int" minOccurs="0" maxOccurs="0"/>"#),
            "",
            "",
        ),
        (
            sequence(r#"<xs:element name="Email" type="xs:string"/>"#),
            "",
            "<tns:Email>{{fake.Email}}</tns:Email>",
        ),
        (
            sequence(
                r#"<xs:choice><xs:element name="v" type="t:Gone"/><xs:element name="w" type="xs:int"/></xs:choice>"#,
            ),
            "",
            "<tns:w>1</tns:w>",
        ),
        (
            extends(
                "extension",
                r#"<xs:sequence><xs:element name="z" type="xs:int"/></xs:sequence><xs:attribute name="m" type="xs:int"/>"#,
            ),
            base,
            r#"k="1" l="1" m="1"><tns:x>1</tns:x><tns:y>1</tns:y><tns:z>1</tns:z>"#,
        ),
        (
            extends(
                "restriction",
                r#"<xs:sequence><xs:element name="x" type="xs:int"/></xs:sequence><xs:attribute name="k" use="prohibited"/>"#,
            ),
            base,
            r#"l="1"><tns:x>1</tns:x>"#,
        ),
        (
            sequence(r#"<xs:element ref="t:head"/>"#),
            r#"<xs:element name="head" abstract="true" type="xs:int"/><xs:element name="stands" substitutionGroup="t:head"/>"#,
            "<tns:stands>1</tns:stands>",
        ),
        (
            sequence(r#"<xs:element name="v" type="t:Open"/>"#),
            r#"<xs:complexType name="Open" abstract="true"/><xs:complexType name="Made"><xs:complexContent><xs:extension base="t:Open"><xs:attribute name="n" type="xs:int"/></xs:extension></xs:complexContent></xs:complexType>"#,
            r#"<tns:v xsi:type="tns:Made" n="1"/>"#,
        ),
        (
            sequence(r#"<xs:element name="v" type="t:Node"/>"#),
            &node.replace("OCCURS", r#"minOccurs="0""#),
            "<tns:v/>",
        ),
        (
            sequence(r#"<xs:element name="v" type="t:Node"/>"#),
            &node.replace("OCCURS", r#"nillable="true""#),
            r#"<tns:v><tns:next xsi:nil="true"/></tns:v>"#,
        ),
        (
            sequence(
                r###"<xs:element name="v" type="xs:int"/><xs:any namespace="##other" processContents="lax"/>"###,
            ),
            "",
            r#"<tns:v>1</tns:v><any xmlns="urn:example"/>"#,
        ),
        (
            sequence(r#"<xs:any minOccurs="0"/><xs:element name="v" type="xs:int"/>"#),
            "",
            "<tns:v>1</tns:v>",
        ),
        (
            complex(
                r#"<xs:simpleContent><xs:extension base="xs:decimal"><xs:attribute name="unit" fixed="&quot;kg&quot;"/></xs:extension></xs:simpleContent>"#,
            ),
            "",
            r#"unit="&quot;kg&quot;">1"#,
        ),
        (
            complex(r#"<xs:group ref="t:G"/><xs:attributeGroup ref="t:A"/>"#),
            r#"<xs:group name="G"><xs:sequence><xs:element name="v" type="xs:ID"/><xs:element name="w" type="xs:ID"/></xs:sequence></xs:group><xs:attributeGroup name="A"><xs:attribute ref="t:q"/></xs:attributeGroup><xs:attribute name="q" type="xs:boolean"/>"#,
            r#"tns:q="true"><tns:v>id1</tns:v><tns:w>id2</tns:w>"#,
        ),
    ] {
        assert_eq!(inside(&answering(&schema, others)), expected, "{schema}");
    }
}

#[test]
fn an_answer_that_cannot_be_written_is_empty_and_says_why() {
    let one = |inside: &str| {
        format!("<xs:complexType><xs:sequence>{inside}</xs:sequence></xs:complexType>")
    };
    let node = r#"<xs:complexType name="Node"><xs:sequence><xs:element name="next" type="t:Node"/></xs:sequence></xs:complexType>"#;
    let value = "No value could be made for v with all that its type asks.";
    let open =
        "The schema leaves a part of this body open to any element: Mimicway does not choose one.";
    for (inside, others, reason) in [
        (
            one(r#"<xs:element name="v" type="t:Gone"/>"#),
            "",
            Some("t:Gone is declared in no file of this import."),
        ),
        (
            one(r#"<xs:element ref="t:gone"/>"#),
            "",
            Some("t:gone is declared in no file of this import."),
        ),
        (
            one(r#"<xs:element name="v" type="xs:NOTATION"/>"#),
            "",
            Some(value),
        ),
        (one("<xs:any/>"), "", Some(open)),
        (one(r#"<xs:element name="v" type="t:Node"/>"#), node, None),
        (
            one(r#"<xs:element name="v&gt;&lt;w" type="xs:int"/>"#),
            "",
            None,
        ),
    ] {
        let draft = answering(&inside, others);
        assert!(
            draft.service.rules.iter().all(|rule| body(rule).is_empty()),
            "{inside}"
        );
        let empty = "No envelope could be made from the schema: the body is empty in the rule.";
        let expected: Vec<&str> = reason.into_iter().chain([empty]).collect();
        let said: Vec<&str> = reasons(&draft)
            .into_iter()
            .filter(|(at, _)| *at == "a")
            .map(|(_, r)| r)
            .collect();
        assert_eq!(said, expected, "{inside}");
    }
}

#[test]
fn the_files_a_wsdl_imports_are_read_when_given_and_named_otherwise() {
    let imports = r#"<xs:schema><xs:import namespace="urn:t" schemaLocation="http://example.com/x/types.xsd?v=1"/></xs:schema>"#;
    let main = wsdl(imports, &["a"]);
    let missing = draft(&[("a.wsdl", &main)]);
    assert_eq!(
        reasons(&missing)[0],
        (
            "http://example.com/x/types.xsd?v=1",
            "This file is not in the import: choose it together with the one that asks for it."
        )
    );
    assert!(body(&missing.service.rules[0]).is_empty());
    let xs = r#"xmlns:xs="http://www.w3.org/2001/XMLSchema""#;
    // The schema includes a file without a namespace, which takes its own.
    let types = format!(
        r#"<xs:schema {xs} xmlns:t="urn:t" targetNamespace="urn:t" elementFormDefault="qualified"><xs:include schemaLocation="./shared.xsd"/><xs:element name="a"/><xs:element name="aAnswer" type="t:Shared"/></xs:schema>"#
    );
    let shared = format!(
        r#"<xs:schema {xs}><xs:complexType name="Shared"><xs:sequence><xs:element name="v" type="Word"/></xs:sequence></xs:complexType><xs:simpleType name="Word"><xs:restriction base="xs:int"/></xs:simpleType></xs:schema>"#
    );
    let whole = draft(&[
        ("any name", &main),
        ("types.xsd", &types),
        ("shared.xsd", &shared),
    ]);
    assert_eq!(reasons(&whole), []);
    // Its elements are not qualified: the form is that of the file they are written in.
    assert_eq!(inside(&whole), "<v>1</v>");
}

#[test]
fn what_is_no_wsdl_1_1_is_refused_with_why() {
    let newer = r#"<description xmlns="http://www.w3.org/ns/wsdl"/>"#;
    let deep = "<a>".repeat(200);
    let malformed = "This file is not well-formed XML: ";
    for (text, reason) in [
        ("<definitions/>", "This is not a WSDL 1.1 document."),
        (
            newer,
            "This is a WSDL 2.0 document: Mimicway reads WSDL 1.1.",
        ),
        ("<a", malformed),
        (
            "<a>",
            "This file is not well-formed XML: an element is not closed",
        ),
        ("{}", malformed),
        ("", malformed),
        ("<a b='&unknown;'/>", malformed),
        (
            "<b:a/>",
            "This file is not well-formed XML: the prefix b is not declared",
        ),
        (&deep, "This is not a WSDL 1.1 document."),
    ] {
        let said = refusal(&[("a.wsdl", text)]);
        assert!(
            said.starts_with(reason) || (text == deep && said.starts_with(malformed)),
            "{text}: {said}"
        );
    }
    let said = refusal(&[("a.wsdl", PUBLIC), ("b.xsd", "<a>")]);
    assert_eq!(
        said,
        "b.xsd: This file is not well-formed XML: an element is not closed"
    );
    let empty = wsdl("", &[]);
    assert_eq!(
        refusal(&[("a.wsdl", &empty)]),
        "This document describes no operation that Mimicway can answer."
    );
    let many = vec![("a.wsdl", PUBLIC); LIMITS.files + 1];
    assert_eq!(refusal(&many), "An import holds 200 files at most.");
}

/// The value of a simple type, its facets given one restriction per slice.
fn value(builtin: &'static str, steps: &[Facets<'static>]) -> Option<String> {
    let simple = Simple {
        kind: Kind::Builtin(builtin),
        steps: steps.to_vec(),
    };
    let patterns = simple
        .patterns()
        .map(|pattern| (pattern, compile(pattern)))
        .collect();
    let looks = Looks::new(LIMITS.looks);
    let means = Means {
        patterns: &patterns,
        looks: &looks,
    };
    simple.value("v", means).map(|value| match value {
        Value::Text(text) | Value::Template(text) => text,
    })
}

#[test]
fn a_value_meets_every_facet_of_its_type() {
    let bound = |text, exclusive| Some(sample_bound(text, exclusive));
    let none = Facets::default;
    for (builtin, facets, expected) in [
        ("int", none(), Some("1")),
        ("negativeInteger", none(), Some("-1")),
        (
            "int",
            Facets {
                min: bound("5", true),
                ..none()
            },
            Some("6"),
        ),
        (
            "int",
            Facets {
                max: bound("-5", false),
                ..none()
            },
            Some("-5"),
        ),
        (
            "unsignedLong",
            Facets {
                min: bound("18446744073709551615", false),
                ..none()
            },
            Some("18446744073709551615"),
        ),
        (
            "byte",
            Facets {
                min: bound("127", true),
                ..none()
            },
            None,
        ),
        (
            "decimal",
            Facets {
                min: bound("0.25", true),
                max: bound("0.26", true),
                ..none()
            },
            Some("0.251"),
        ),
        (
            "decimal",
            Facets {
                min: bound("-91.875", false),
                max: bound("-88.875", false),
                fraction_digits: Some(1),
                ..none()
            },
            Some("-91"),
        ),
        (
            "decimal",
            Facets {
                min: bound("9.5", true),
                total_digits: Some(1),
                ..none()
            },
            None,
        ),
        (
            "double",
            Facets {
                min: bound("1.5E3", true),
                ..none()
            },
            Some("1501"),
        ),
        (
            "double",
            Facets {
                max: bound("INF", false),
                ..none()
            },
            Some("1"),
        ),
        (
            "string",
            Facets {
                max_length: Some(3),
                ..none()
            },
            Some("str"),
        ),
        (
            "string",
            Facets {
                min_length: Some(8),
                ..none()
            },
            Some("stringst"),
        ),
        (
            "string",
            Facets {
                min_length: Some(3),
                max_length: Some(2),
                ..none()
            },
            None,
        ),
        (
            "string",
            Facets {
                patterns: vec!["[A-Z]{2}-[0-9]{3}"],
                ..none()
            },
            Some("AA-000"),
        ),
        (
            "string",
            Facets {
                patterns: vec!["^[A-Z]{2}$"],
                ..none()
            },
            Some("AA"),
        ),
        (
            "string",
            Facets {
                patterns: vec!["(?i)a"],
                ..none()
            },
            None,
        ),
        (
            "string",
            Facets {
                patterns: vec!["[a-z-[aeiou]]"],
                ..none()
            },
            None,
        ),
        (
            "string",
            Facets {
                values: vec!["long", "ok"],
                max_length: Some(2),
                ..none()
            },
            Some("ok"),
        ),
        (
            "int",
            Facets {
                patterns: vec!["7\\d"],
                ..none()
            },
            Some("70"),
        ),
        (
            "NCName",
            Facets {
                patterns: vec!["\\i\\c*"],
                min_length: Some(9),
                ..none()
            },
            Some("stringstr"),
        ),
        (
            "hexBinary",
            Facets {
                min_length: Some(3),
                max_length: Some(3),
                ..none()
            },
            Some("000000"),
        ),
        (
            "base64Binary",
            Facets {
                min_length: Some(4),
                ..none()
            },
            Some("AAAAAA=="),
        ),
        (
            "base64Binary",
            Facets {
                max_length: Some(2),
                ..none()
            },
            Some("AAA="),
        ),
        (
            "date",
            Facets {
                min: bound("2030-02-03", false),
                ..none()
            },
            Some("2030-02-03"),
        ),
        (
            "date",
            Facets {
                min: bound("2030-02-03", true),
                ..none()
            },
            None,
        ),
        (
            "dateTime",
            Facets {
                patterns: vec!["[^Z]*"],
                ..none()
            },
            Some("2026-01-01T00:00:00"),
        ),
        (
            "boolean",
            Facets {
                patterns: vec!["[01]"],
                ..none()
            },
            Some("1"),
        ),
        (
            "QName",
            Facets {
                values: vec!["t:a"],
                ..none()
            },
            None,
        ),
        ("NOTATION", none(), None),
    ] {
        let said = format!("{builtin} {facets:?}");
        assert_eq!(value(builtin, &[facets]).as_deref(), expected, "{said}");
    }
    // Each restriction narrows the one before it.
    let low = Facets {
        min: bound("10", false),
        ..none()
    };
    let high = Facets {
        max: bound("12", true),
        patterns: vec!["\\d*1"],
        ..none()
    };
    assert_eq!(value("int", &[low, high]).as_deref(), Some("11"));
}

fn sample_bound(text: &'static str, exclusive: bool) -> simple::Bound<'static> {
    simple::Bound { text, exclusive }
}

/// Small files that ask for a large work each in its own way: read or refused, never paid in full.
#[test]
fn a_hostile_file_costs_no_more_than_its_bounds() {
    let answer = r#"<xs:element name="a"/><xs:element name="aAnswer" type="t:T0"/>"#;
    let types = |count: usize, inside: &dyn Fn(usize) -> String| {
        let made = (0..count).map(|n| {
            format!(
                r#"<xs:complexType name="T{n}">{}</xs:complexType>"#,
                inside(n)
            )
        });
        schema(&format!("{answer}{}", made.collect::<String>()))
    };
    let ended = |schema: String, n: usize| {
        let last = format!(r#"<xs:complexType name="T{n}"/></xs:schema>"#);
        schema.replace("</xs:schema>", &last)
    };
    let field =
        |n: usize, more: &str| format!(r#"<xs:element name="e" type="t:T{}" {more}/>"#, n + 1);
    let sequence = |inside: &str| format!("<xs:sequence>{inside}</xs:sequence>");
    let twice = types(30, &|n| {
        sequence(&[field(n, ""), field(n, "").replace("\"e\"", "\"f\"")].concat())
    });
    let twice = ended(twice, 30);
    let thousands = types(5, &|n| {
        sequence(&field(n, r#"minOccurs="1000" maxOccurs="1000""#))
    });
    let thousands = ended(thousands, 5);
    // The type at the end is declared nowhere: every way down is tried before the answer is given up.
    let choices = types(38, &|n| {
        format!("<xs:choice>{}{}</xs:choice>", field(n, ""), field(n, ""))
    });
    let circle = schema(&format!(
        r#"{answer}<xs:complexType name="T0"><xs:complexContent><xs:extension base="t:T0"/></xs:complexContent></xs:complexType>"#
    ));
    let groups = schema(&format!(
        r#"{answer}<xs:complexType name="T0"><xs:group ref="t:G"/></xs:complexType><xs:group name="G"><xs:sequence><xs:group ref="t:G"/><xs:group ref="t:G"/></xs:sequence></xs:group>"#
    ));
    let heads = schema(&format!(
        r#"{answer}<xs:complexType name="T0"><xs:sequence><xs:element ref="t:h"/></xs:sequence></xs:complexType><xs:element name="h" abstract="true" substitutionGroup="t:i"/><xs:element name="i" abstract="true" substitutionGroup="t:h"/>"#
    ));
    let large = "This document is too large once its references are followed.";
    for (what, schema, refused) in [
        ("twice", &twice, Some(large)),
        ("thousands", &thousands, Some(large)),
        ("choices", &choices, Some(large)),
        ("circle", &circle, None),
        ("groups", &groups, None),
        ("heads", &heads, None),
    ] {
        let read = read(&files(&[("a.wsdl", &wsdl(schema, &["a"]))]));
        assert_eq!(read.as_ref().err().map(String::as_str), refused, "{what}");
    }
    let prefixes: String = (0..199).map(|n| format!(" xmlns:p{n}='u{n}'")).collect();
    let nested = format!(
        "{}{}",
        format!("<definitions{prefixes}>").repeat(90),
        "</definitions>".repeat(90)
    );
    assert!(read(&files(&[("a.wsdl", &nested)])).is_err());
    let attributes: String = (0..201).map(|n| format!(" a{n}=''")).collect();
    assert_eq!(
        refusal(&[("a.wsdl", &format!("<a{attributes}/>"))]),
        "An element of this file has too many attributes."
    );
    let xsd = "http://www.w3.org/2001/XMLSchema";
    let deep = format!("<s xmlns='{xsd}'>{}", "<s>".repeat(100));
    assert_eq!(
        refusal(&[("a.wsdl", &deep)]),
        "The elements of this file are nested too deep."
    );
}

/// Files whose first readers paid nothing for what they went over again and again: a crash, minutes, gigabytes.
#[test]
fn what_is_read_again_is_paid_again() {
    let large = "This document is too large once its references are followed.";
    // A declaration that says it is a reference to itself names itself.
    let itself = schema(r#"<xs:element name="a"/><xs:element name="aAnswer" ref="t:aAnswer"/>"#);
    let itself = draft(&[("a.wsdl", &wsdl(&itself, &["a"]))]);
    assert!(body(&itself.service.rules[0]).contains("<tns:aAnswer/>"));

    // A long name, and many children that say nothing, are looked at for each element that has them.
    let name = "L".repeat(500_000);
    let lost = format!(
        r#"<xs:sequence minOccurs="1000" maxOccurs="1000"><xs:element name="e" minOccurs="0" type="t:{name}"/></xs:sequence>"#
    );
    let keys = format!(
        r#"<xs:sequence minOccurs="1000" maxOccurs="1000"><xs:element name="e">{}</xs:element></xs:sequence>"#,
        "<xs:key/>".repeat(40_000)
    );
    for inside in [lost, keys] {
        let schema = schema(&format!(
            r#"<xs:element name="a"/><xs:element name="aAnswer"><xs:complexType>{inside}</xs:complexType></xs:element>"#
        ));
        assert_eq!(refusal(&[("a.wsdl", &wsdl(&schema, &["a"]))]), large);
    }

    // One schema declared again in each of the namespaces that include it.
    let adopting = |namespaces: usize, declared: usize| {
        let each = |n: usize| {
            format!(
                r#"<xs:schema targetNamespace="n{n}"><xs:include schemaLocation="c.xsd"/></xs:schema>"#
            )
        };
        let including: String = (0..namespaces).map(each).collect();
        let group = |n: usize| format!(r#"<xs:group name="g{n}"/>"#);
        let common = format!(
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">{}</xs:schema>"#,
            (0..declared).map(group).collect::<String>()
        );
        let own = schema(r#"<xs:element name="a"/><xs:element name="aAnswer"/>"#);
        let wsdl = wsdl(&format!("{own}{including}"), &["a"]);
        read(&files(&[("a.wsdl", &wsdl), ("c.xsd", &common)])).map(|_| ())
    };
    assert_eq!(adopting(50, 100), Ok(()));
    assert_eq!(adopting(101, 1), Err(large.into()));
    assert_eq!(adopting(100, 2001), Err(large.into()));
}

#[test]
fn a_type_met_again_has_the_same_value_and_the_same_remarks() {
    let types = r#"<xs:simpleType name="Code"><xs:restriction base="xs:string"><xs:pattern value="(^[0-9]{3}$)"/></xs:restriction></xs:simpleType>
        <xs:simpleType name="Never"><xs:restriction base="xs:string"><xs:pattern value="a"/><xs:minLength value="3"/></xs:restriction></xs:simpleType>"#;
    let draft = answering(
        r#"<xs:complexType><xs:sequence><xs:element name="b" type="t:Code"/><xs:element name="c" type="t:Code"/>
        <xs:element name="d" type="t:Never" minOccurs="0"/><xs:element name="e" type="t:Never" minOccurs="0"/></xs:sequence></xs:complexType>"#,
        types,
    );
    assert_eq!(inside(&draft), "<tns:b>000</tns:b><tns:c>000</tns:c>");
    let said = reasons(&draft);
    let of_one = &said[..said.len() / 2];
    assert_eq!(
        of_one.iter().map(|(_, reason)| *reason).collect::<Vec<_>>(),
        [
            "The pattern (^[0-9]{3}$) uses ^ or $, which a schema reads as plain characters: the value follows what its author likely meant.",
            "No value could be made for d with all that its type asks.",
            "No value could be made for e with all that its type asks.",
        ]
    );
}

#[test]
fn a_value_is_looked_for_past_the_first_type_that_has_none() {
    for (inside_, others, expected) in [
        // The prefix of the schema is not one of the envelope.
        (
            r#"<xs:complexType><xs:attribute name="q" type="xs:QName" fixed="t:x"/></xs:complexType>"#,
            "",
            None,
        ),
        (
            r#"<xs:complexType><xs:sequence><xs:element name="b" type="xs:QName" default="xs:int"/></xs:sequence></xs:complexType>"#,
            "",
            Some("<tns:b>ns2:int</tns:b>"),
        ),
        (
            r#"<xs:complexType><xs:sequence><xs:element name="b" type="t:Base"/></xs:sequence></xs:complexType>"#,
            r#"<xs:complexType name="Base" abstract="true"/>
            <xs:complexType name="One"><xs:complexContent><xs:extension base="t:Base"><xs:sequence><xs:element name="n" type="xs:NOTATION"/></xs:sequence></xs:extension></xs:complexContent></xs:complexType>
            <xs:complexType name="Two"><xs:complexContent><xs:extension base="t:Base"><xs:sequence><xs:element name="n" type="xs:int"/></xs:sequence></xs:extension></xs:complexContent></xs:complexType>"#,
            Some(r#"<tns:b xsi:type="tns:Two"><tns:n>1</tns:n></tns:b>"#),
        ),
        (
            r#"<xs:simpleType><xs:union memberTypes="xs:NOTATION t:None xs:int"/></xs:simpleType>"#,
            "",
            Some("1"),
        ),
        // An `ID` is in an envelope once, whatever its type says of it.
        (
            r#"<xs:complexType><xs:sequence><xs:element name="b" type="t:Key"/><xs:element name="c" type="t:Key" minOccurs="0"/></xs:sequence></xs:complexType>"#,
            r#"<xs:simpleType name="Key"><xs:restriction base="xs:ID"><xs:pattern value="k1"/></xs:restriction></xs:simpleType>"#,
            Some("<tns:b>k1</tns:b>"),
        ),
    ] {
        let draft = answering(inside_, others);
        match expected {
            Some(expected) => assert_eq!(inside(&draft), expected, "{inside_}"),
            None => assert!(
                body(&draft.service.rules[0]).contains(r#"<tns:aAnswer q="tns:x"/>"#),
                "{}",
                body(&draft.service.rules[0])
            ),
        }
    }
    // What a required attribute refers to is named.
    let draft = answering(
        r#"<xs:complexType><xs:attribute ref="t:href" use="required"/></xs:complexType>"#,
        "",
    );
    assert!(reasons(&draft).contains(&("a", "t:href is declared in no file of this import.")));
}

#[test]
fn what_a_wsdl_loses_is_said() {
    let schema = schema(r#"<xs:element name="a"/><xs:element name="aAnswer"/>"#);
    let whole = wsdl(&schema, &["a", "a-2|urn:two"]);
    let nothing = "Nothing says how to know its requests: it has no rule.";
    let odd = "The part p of its message does not give what the style of the operation asks: an element for \"document\", a type for \"rpc\".";
    let header = "The header h of its answer is left out: no element could be made for it.";
    let with = |from: &str, to: &str| {
        assert!(whole.contains(from), "{from}");
        draft(&[("a.wsdl", &whole.replace(from, to))])
    };
    // What would answer every request is not made; an action is enough to know them.
    let by_type = with(
        r#"<part name="p" element="t:a"/>"#,
        r#"<part name="p" type="xs:string"/>"#,
    );
    let names: Vec<_> = by_type.service.rules.iter().map(|r| &r.name[..]).collect();
    assert_eq!(names, ["a-2 (SOAP 1.2)", "a-2"]);
    assert_eq!(
        reasons(&by_type)[..3],
        [("a", odd), ("a", nothing), ("a-2", odd)]
    );
    assert_eq!(answered(&by_type.service, &[], "<x/>"), None);
    let content = ("content-type", "application/soap+xml");
    assert_eq!(answered(&by_type.service, &[content], "<x/>"), None);
    let nowhere = with(r#"<input message="t:a"/>"#, r#"<input message="t:zz"/>"#);
    assert_eq!(
        reasons(&nowhere)[..2],
        [
            ("a", "t:zz is declared in no file of this import."),
            ("a", nothing)
        ]
    );
    let headers = with(
        r#"<output><s:body use="literal"/>"#,
        r#"<output><s:header message="t:a" part="h"/><s:body use="literal"/>"#,
    );
    assert_eq!(reasons(&headers)[..2], [("a", header), ("a-2", header)]);
    let unoffered = with(r#"<port name="p12" binding="t:b12"/>"#, "");
    assert_eq!(
        reasons(&unoffered),
        [("b12", "No service offers this binding: it has no rule.")]
    );
    // A service that only names what is not here says nothing of what is.
    let elsewhere = draft(&[(
        "a.wsdl",
        &whole.replace(r#"binding="t:b"#, r#"binding="t:c"#),
    )]);
    assert_eq!(elsewhere.service.rules.len(), 4);
    let missing = "This binding is in no file of this import.";
    assert_eq!(reasons(&elsewhere), [("c", missing), ("c12", missing)]);
    let unknown = with(r#"binding="t:b12""#, r#"binding="zz:b12""#);
    assert_eq!(
        reasons(&unknown)[0],
        ("p12", "zz:b12 is declared in no file of this import.")
    );
}

#[test]
fn elements_that_only_differ_by_their_namespace_are_told() {
    let schemas = format!(
        r#"{}<xs:schema targetNamespace="urn:other"><xs:element name="a"/></xs:schema>"#,
        schema(r#"<xs:element name="a"/><xs:element name="aAnswer"/>"#)
    );
    let wsdl = wsdl(&schemas, &["a", "a-2"]).replace(
        r#"<message name="a-2"><part name="p" element="t:a"/>"#,
        r#"<message name="a-2"><part name="p" xmlns:o="urn:other" element="o:a"/>"#,
    );
    let draft = draft(&[("a.wsdl", &wsdl)]);
    assert_eq!(draft.service.rules.len(), 2);
    let said = "Its requests start like those of another operation, but for the namespace, which a condition does not see: it has no rule.";
    assert_eq!(reasons(&draft), [("a-2 (SOAP 1.2)", said), ("a-2", said)]);
}

#[test]
fn a_file_is_known_by_its_address_as_the_wsdl_writes_it() {
    let xs = r#"xmlns:xs="http://www.w3.org/2001/XMLSchema""#;
    let types = format!(
        r#"<xs:schema {xs} targetNamespace="urn:t" elementFormDefault="qualified"><xs:element name="a"/><xs:element name="aAnswer"/></xs:schema>"#
    );
    for (location, file) in [
        ("My%20Types.xsd", "My Types.xsd"),
        ("http://h/x/My%20Types.xsd", "My%20Types.xsd"),
        ("http://h/Svc?xsd=2", "Svc_2.xsd"),
        ("100%.xsd", "100%.xsd"),
    ] {
        let schema = schema(&format!(r#"<xs:include schemaLocation="{location}"/>"#));
        let draft = draft(&[("a.wsdl", &wsdl(&schema, &["a"])), (file, &types)]);
        assert_eq!(reasons(&draft), [], "{location}");
    }
    // A schema of the same namespace does not stand for the WSDL that is asked for.
    let own = schema(r#"<xs:element name="a"/><xs:element name="aAnswer"/>"#);
    let asks = wsdl(&own, &["a"]).replace(
        "<types>",
        r#"<import namespace="urn:t" location="messages.wsdl"/><types>"#,
    );
    assert_eq!(
        reasons(&draft(&[("a.wsdl", &asks)])),
        [(
            "messages.wsdl",
            "This file is not in the import: choose it together with the one that asks for it."
        )]
    );
}

#[test]
fn a_dtd_that_is_needed_is_named() {
    let whole = wsdl(
        &schema(r#"<xs:element name="a"/><xs:element name="aAnswer"/>"#),
        &["a"],
    );
    let with_dtd = format!("<!DOCTYPE definitions [<!ENTITY u 'urn:t'>]>{whole}");
    assert_eq!(draft(&[("a.wsdl", &with_dtd)]).service.rules.len(), 2);
    let used = with_dtd.replace(r#"xmlns:t="urn:t""#, r#"xmlns:t="&u;""#);
    let said = refusal(&[("a.wsdl", &used)]);
    assert!(
        said.starts_with("This file has a DTD, which Mimicway does not read"),
        "{said}"
    );
}
