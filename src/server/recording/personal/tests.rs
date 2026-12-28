// The replacement judged by those who read the answers: documents are drawn (people under every way to name their
// fields, beside ordinary values chosen to look like what is replaced), written in JSON, XML and form, replaced, rendered
// for each country, then read again by `serde_json`, `quick-xml` and `url`. Every ordinary value must be the same, every
// personal one another, and nothing of a personal value may be left in what is written.
//
// What this does not see: a name that is not in the lists of `personal`, and a personal value those lists would take
// for an ordinary one on purpose (a city alone).
use super::*;
use crate::engine::TemplateRenderer;
use crate::engine::fake::{LOCALE, Locale};
use crate::engine::template::TemplateContext;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use serde_json::{Value, json};

const COUNTRIES: [&str; 6] = ["fr-FR", "en-US", "en-GB", "de-DE", "es-ES", "it-IT"];
/// Every kind, the ways to name its field, and values that are recognised under each of them.
const PEOPLE: &[(Kind, &[&str], &[&str])] = &[
    (
        Kind::FirstName,
        &[
            "firstName",
            "first_name",
            "prenom",
            "Prénom",
            "billingFirstName",
            "GIVENNAME",
            "vorname",
        ],
        &["Zéphyrine", "Jean-Côme", "O'Brannagh", "Wolfgangus"],
    ),
    (
        Kind::LastName,
        &[
            "lastName",
            "last-name",
            "nomDeFamille",
            "customer_surname",
            "Nachname",
            "apellidos",
        ],
        &["DUPONTEL", "Van der Zwart", "Ibáñezco", "L'Hermitte"],
    ),
    (
        Kind::FullName,
        &[
            "fullName",
            "customerName",
            "nom_client",
            "cardholder_name",
            "contactName",
        ],
        &[
            "Zéphyrine Dupontel",
            "DUPONTEL Zéphyrine",
            "Dupontel, Zéphyrine",
            "Dr Ibáñezco",
        ],
    ),
    (
        Kind::Email,
        &["email", "e-mail", "login", "x"],
        &["zeph.dupontel@corp-mail.fr", "J_C+shop@sub.example.co.uk"],
    ),
    (
        Kind::Phone,
        &["phone", "phoneNumber", "tel", "mobile_phone", "x"],
        &[
            "+33 6 71 82 93 14",
            "0671829314",
            "06.71.82.93.14",
            "+4915771829314",
        ],
    ),
    (
        Kind::Phone,
        &["phone", "homePhone", "telefono"],
        &["(212) 718-2931", "671829"],
    ),
    (
        Kind::Iban,
        &["iban", "x", "accountNumber"],
        &[
            "FR7630006000011234567890189",
            "DE89 3704 0044 0532 0130 00",
            "GB82WEST12345698765432",
        ],
    ),
    (
        Kind::Card,
        &["cardNumber", "pan", "x"],
        &["4539578763621486", "5425 2334 3010 9903", "374245455400126"],
    ),
    (
        Kind::National,
        &["nir", "ssn", "x"],
        &[
            "185077505612323",
            "2 69 05 49 588 157 80",
            "219-09-9999",
            "AB123456C",
            "12345678Z",
            "RSSMRA85T10A562S",
        ],
    ),
    (
        Kind::National,
        &["steuerIdNr", "socialSecurityNumber"],
        &["86095742719", "219099999"],
    ),
    (
        Kind::Street,
        &["street", "addressLine1", "rue"],
        &["17 rue des Zinnias", "Zeppelinstraße 17 b"],
    ),
    (
        Kind::Address,
        &["address", "adresse_postale"],
        &["17 rue des Zinnias, 69110 Sainte-Foy"],
    ),
    (
        Kind::BirthDate,
        &["birthDate", "date_naissance", "dob"],
        &[
            "1985-07-14",
            "14/07/1985",
            "19850714",
            "1985-07-14T00:00:00Z",
        ],
    ),
    (
        Kind::Credential,
        &["accessToken", "session_id", "apiKey"],
        &["zk8Qw-77xTq_01", "a81bc81bdead4e5dabff90865d1e13b1"],
    ),
    (
        Kind::Credential,
        &["x", "jwt"],
        &["eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmN"],
    ),
];
const ORDINARY: &[(&str, &[&str])] = &[
    (
        "id",
        &[
            "42",
            "0000012345",
            "ORD-2024-000071",
            "550e8400-e29b-41d4-a716-446655440000",
        ],
    ),
    ("productName", &["Rose", "{{path.id}}", "Chaise {", "}} {{"]),
    ("fileName", &["report.pdf", "logo@2x.png"]),
    ("createdAt", &["2024-06-12T10:00:00+02:00", "2024-06-12"]),
    ("position", &["48.0612345678", "-1.0612345678"]),
    ("status", &["ACTIVE", "", "a\\b \"c\" <d> & 'e'\n\tf"]),
    (
        "url",
        &[
            "https://shop.test:8080/a?b=1&c=2",
            "ssh://git@forge.test/a.git",
        ],
    ),
    ("firstNameLabel", &["First name"]),
    ("tokenType", &["Bearer"]),
    ("total", &["12.50 €", "1 234,00"]),
    ("name", &["Chair"]),
];

#[derive(Debug, Clone)]
struct Field {
    name: String,
    value: String,
    kind: Option<Kind>,
}

fn personal_field() -> impl Strategy<Value = Field> {
    (
        0..PEOPLE.len(),
        any::<prop::sample::Index>(),
        any::<prop::sample::Index>(),
    )
        .prop_map(|(at, name, value)| {
            let (kind, names, values) = PEOPLE[at];
            Field {
                name: name.get(names).to_string(),
                value: value.get(values).to_string(),
                kind: Some(kind),
            }
        })
}

fn ordinary_field() -> impl Strategy<Value = Field> {
    (0..ORDINARY.len(), any::<prop::sample::Index>()).prop_map(|(at, value)| Field {
        name: ORDINARY[at].0.into(),
        value: value.get(ORDINARY[at].1).to_string(),
        kind: None,
    })
}

/// Records, each a list of fields of different names. A plain `name` never stands beside somebody.
fn records() -> impl Strategy<Value = Vec<Vec<Field>>> {
    let field = prop_oneof![personal_field(), ordinary_field()];
    let record = prop::collection::vec(field, 1..7).prop_map(|mut fields: Vec<Field>| {
        let mut names = std::collections::HashSet::new();
        fields.retain(|field| names.insert(field.name.to_lowercase()));
        if fields.iter().any(|field| field.kind.is_some()) {
            fields.retain(|field| field.name != "name");
        }
        fields
    });
    prop::collection::vec(record, 1..4)
}

fn seeds() -> Seeds {
    Seeds(ring::hmac::Key::new(
        ring::hmac::HMAC_SHA256,
        b"a key of the tests",
    ))
}

fn render(template: &str, country: &str) -> String {
    let none = HashMap::new();
    let context = TemplateContext {
        row: None,
        state: crate::models::START,
        path_params: &none,
        query_params: &none,
        headers: &none,
        request_body: b"",
        request_path: "",
        seq_counter: 0,
        script_result: None,
    };
    let body = [BodyFragment::Template {
        template: template.to_string(),
    }];
    let locale = Locale::parse(country).unwrap();
    LOCALE.sync_scope(locale, || {
        TemplateRenderer::render_body(&body, &[], &context)
    })
}

/// `text` replaced, as a template; the text itself when it holds nothing.
fn replaced(text: &str, content_type: &str) -> String {
    let body = [BodyFragment::Literal {
        value: text.to_string(),
    }];
    replace_in_body(
        &body,
        Some(content_type),
        &seeds(),
        &Known::default(),
        &mut Replaced::default(),
    )
    .unwrap_or_else(|| literal_template(text))
}

/// Compares what is read of an answer and of its replay, and searches what is written for the personal values.
fn judge(records: &[Vec<Field>], text: &str, template: &str, read: impl Fn(&str) -> Vec<String>) {
    let fields: Vec<&Field> = records.iter().flatten().collect();
    let values: Vec<&str> = fields.iter().map(|f| f.value.as_str()).collect();
    assert_eq!(read(text), values, "the writer of this test: {text}");
    for field in fields.iter().filter(|f| f.kind.is_some()) {
        assert!(
            !template.contains(&field.value),
            "{field:?} left in {template}"
        );
        let as_json = serde_json::to_string(&field.value).unwrap();
        assert!(
            !template.contains(as_json.trim_matches('"')),
            "{field:?} left in {template}"
        );
    }
    for country in COUNTRIES {
        let rendered = render(template, country);
        let after = read(&rendered);
        assert_eq!(after.len(), values.len(), "{rendered}");
        for (field, after) in fields.iter().zip(after) {
            match field.kind {
                None => assert_eq!(field.value, after, "{} in {text}", field.name),
                Some(kind) => {
                    assert!(
                        !after.is_empty() && after != field.value,
                        "{field:?} in {text}"
                    );
                    // Told by its name alone, a value has not always the shape of its kind.
                    let shape = !kind.accepts(&field.value) || kind.accepts(&after);
                    assert!(shape, "{field:?} became {after} ({country})");
                }
            }
        }
    }
}

fn cases(seed: u64, mut check: impl FnMut(Vec<Vec<Field>>)) {
    let mut runner = proptest::test_runner::TestRunner::new(crate::test_seed::config(300, seed));
    for _ in 0..300 {
        check(records().new_tree(&mut runner).unwrap().current());
    }
}

fn json_values(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(members) => members.values().for_each(|v| json_values(v, out)),
        Value::Array(items) => items.iter().for_each(|v| json_values(v, out)),
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            Ok(inner @ (Value::Object(_) | Value::Array(_))) => json_values(&inner, out),
            _ => out.push(text.clone()),
        },
        other => out.push(other.to_string()),
    }
}

fn json_string(text: &str, escaped: bool) -> String {
    let text = serde_json::to_string(text).unwrap();
    if !escaped {
        return text;
    }
    text.chars()
        .map(|c| match c {
            'a'..='c' | '@' | '+' => format!("\\u{:04x}", c as u32),
            c if !c.is_ascii() => format!("\\u{:04X}", c as u32),
            '/' => "\\/".into(),
            c => c.to_string(),
        })
        .collect()
}

#[test]
fn a_json_answer_keeps_all_but_its_personal_values() {
    let mut turn = 0;
    cases(0x7065_7273_6f6e_0001, |mut records| {
        // In the order in which `serde_json` gives them back.
        for fields in &mut records {
            fields.sort_by(|a, b| a.name.cmp(&b.name));
        }
        turn += 1;
        let escaped = turn % 3 == 1;
        let space = [" ", "", "\n  "][turn % 3];
        let objects: Vec<String> = records
            .iter()
            .map(|fields| {
                let members: Vec<String> = fields
                    .iter()
                    .map(|f| {
                        format!(
                            "{}:{space}{}",
                            json_string(&f.name, escaped),
                            json_string(&f.value, escaped)
                        )
                    })
                    .collect();
                format!("{{{}}}", members.join(&format!(",{space}")))
            })
            .collect();
        let mut text = format!("[{}]", objects.join(","));
        // A document in the text of another one, twice.
        if turn % 4 == 0 {
            text = format!("{{\"data\":{}}}", json_string(&text, false));
        }
        if turn % 8 == 0 {
            text = format!("{{\"payload\":{}}}", json_string(&text, false));
        }
        let template = replaced(&text, "application/json");
        judge(&records, &text, &template, |text| {
            let mut values = Vec::new();
            let mut whole: Value =
                serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}: {text}"));
            for _ in 0..2 {
                let inner = ["data", "payload"]
                    .iter()
                    .find_map(|k| whole.get(k)?.as_str());
                if let Some(inner) = inner {
                    whole = serde_json::from_str(inner).unwrap();
                }
            }
            json_values(&whole, &mut values);
            values
        });
    });
}

fn xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// The attributes, then the texts, in the order of the document.
fn xml_values(text: &str) -> Vec<String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::reader::Reader::from_str(text);
    let mut values = Vec::new();
    let mut own: Option<String> = None;
    loop {
        match reader
            .read_event()
            .unwrap_or_else(|e| panic!("{e}: {text}"))
        {
            Event::Start(element) | Event::Empty(element) => {
                for attribute in element.attributes() {
                    let value = attribute.unwrap().value;
                    values.push(quick_xml::escape::unescape(&value).unwrap().into_owned());
                }
                own = (element.name().as_ref() != "row").then(String::new);
            }
            Event::Text(t) => {
                if let Some(own) = &mut own {
                    own.push_str(&t);
                }
            }
            Event::CData(t) => {
                if let Some(own) = &mut own {
                    own.push_str(&t);
                }
            }
            Event::GeneralRef(name) => {
                let entity = format!("&{};", &*name);
                if let Some(own) = &mut own {
                    own.push_str(&quick_xml::escape::unescape(&entity).unwrap());
                }
            }
            Event::End(_) => values.extend(own.take()),
            Event::Eof => return values,
            _ => {}
        }
    }
}

#[test]
fn an_xml_answer_keeps_all_but_its_personal_values() {
    let mut turn = 0;
    cases(0x7065_7273_6f6e_0002, |records| {
        turn += 1;
        let element = |f: &Field| match turn % 3 {
            0 => format!("<c:{0}>{1}</c:{0}>", f.name, xml_text(&f.value)),
            1 => format!(
                "<{0} >{1}</{0}>\n",
                f.name,
                xml_text(&f.value)
                    .replace('@', "&#64;")
                    .replace('+', "&#x2B;")
            ),
            _ => format!("<{0}><![CDATA[{1}]]></{0}>", f.name, f.value),
        };
        let row = |fields: &Vec<Field>| match turn % 4 {
            0 => {
                let one = |f: &Field| {
                    format!(
                        " {}=\"{}\"",
                        f.name,
                        xml_text(&f.value).replace(['\n', '\t'], " ")
                    )
                };
                format!("<row{}/>", fields.iter().map(one).collect::<String>())
            }
            _ => format!(
                "<row>{}</row>",
                fields.iter().map(element).collect::<String>()
            ),
        };
        // An attribute has no end of line.
        let mut records = records;
        if turn % 4 == 0 {
            for field in records.iter_mut().flatten() {
                field.value = field.value.replace(['\n', '\t'], " ");
            }
        }
        let rows: String = records.iter().map(row).collect();
        let text =
            format!("<?xml version=\"1.0\"?><!-- <a> --><row xmlns:c=\"urn:x\">{rows}</row>");
        let template = replaced(&text, "text/xml");
        // The namespace of the root is an attribute for the reader of this test.
        judge(&records, &text, &template, |text| {
            xml_values(text)[1..].to_vec()
        });
    });
}

#[test]
fn a_form_keeps_all_but_its_personal_values() {
    cases(0x7065_7273_6f6e_0003, |mut records| {
        records.truncate(1);
        let pairs = records[0].iter().map(|f| (&f.name, &f.value));
        let text = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(pairs)
            .finish();
        let template = replaced(&text, "application/x-www-form-urlencoded");
        judge(&records, &text, &template, |text| {
            let pairs = url::form_urlencoded::parse(text.as_bytes());
            pairs.map(|(_, value)| value.into_owned()).collect()
        });
    });
}

fn json_replaced(text: &str) -> Value {
    let rendered = render(&replaced(text, "application/json"), "en-US");
    serde_json::from_str(&rendered).unwrap_or_else(|e| panic!("{e}: {rendered}"))
}

#[test]
fn the_same_person_is_the_same_everywhere() {
    let list = json_replaced(
        r#"[{"firstName":"Zoé","lastName":"DUPONTEL","tel":"+33 6 71 82 93 14","city":"Sète","zip":"34200"}]"#,
    );
    let one = json_replaced(
        r#"{"customer":{"name":"Zoé Dupontel","mobile":"0671829314","address":{"zip":"34200","city":"Sète","street":"1 rue X"}}}"#,
    );
    let (list, one) = (&list[0], &one["customer"]);
    let full = format!(
        "{} {}",
        list["firstName"].as_str().unwrap(),
        list["lastName"].as_str().unwrap()
    );
    assert_eq!(one["name"], full);
    assert_eq!(one["mobile"], list["tel"]);
    // A city and its postcode are those of one place, and of the same one.
    assert_eq!(
        (&one["address"]["city"], &one["address"]["zip"]),
        (&list["city"], &list["zip"])
    );
}

#[test]
fn a_number_stays_one_and_a_date_a_date() {
    for n in 0..200 {
        let phone = 612_340_000 + n;
        let text =
            format!(r#"{{"phone":{phone},"ssn":{phone},"birthDate":"1985-07-14T00:00:00Z"}}"#);
        let read = json_replaced(&text);
        assert_eq!(read["phone"].to_string().len(), 9);
        let date = read["birthDate"].as_str().unwrap();
        assert!(
            is_date(&date[..10]) && date.ends_with("T00:00:00Z"),
            "{date}"
        );
    }
}

/// Read by the engine as a date.
fn is_date(date: &str) -> bool {
    let read = render(&format!("{{{{\"{date}\" | epoch_ms}}}}"), "fr-FR");
    read.parse::<i64>().is_ok()
}

#[test]
fn what_says_nobody_is_kept_as_it_is() {
    for text in [
        r#"{"name":"Mimicway","author":{"url":"https://a.test"},"city":"Paris","zip":"75001"}"#,
        r#"{"firstName":"First name","lastName":"Nom","email":"E-mail","phone":"Phone","password":"Mot de passe"}"#,
        r#"{"passwordMinLength":8,"token_type":"Bearer","expires_in":3600,"code":"FR","state":"open"}"#,
        r#"[{"id":1766890000000,"at":1.0612345678,"address":"10.0.0.1","rows":0612}]"#,
        "<html><img src=\"logo@2x.png\"><p>Call 12 34</p></html>",
        "not a document at all: {{x}} & <",
        "{\"a\":\"\\",
        "{\"a\":\"\\u00",
        "<a b=\"",
        "<![CDATA[",
        "",
    ] {
        let body = [BodyFragment::Literal { value: text.into() }];
        for media in [
            "application/json",
            "text/html",
            "text/plain",
            "application/x-www-form-urlencoded",
        ] {
            let read = replace_in_body(
                &body,
                Some(media),
                &seeds(),
                &Known::default(),
                &mut Replaced::default(),
            );
            assert_eq!(read, None, "{text} as {media}");
        }
    }
}

#[test]
fn a_shape_is_replaced_in_any_text() {
    for (text, value) in [
        ("Write to {zed@corp.fr}, please", "zed@corp.fr"),
        ("{{{zed@corp.fr", "zed@corp.fr"),
        ("id,mail\n1,zed@corp.fr\n", "zed@corp.fr"),
        ("Call 06 71 82 93 14.", "06 71 82 93 14"),
        (
            "IBAN FR76 3000 6000 0112 3456 7890 189 merci",
            "FR76 3000 6000 0112 3456 7890 189",
        ),
        ("https://zed:hidden9@host.test/a", "hidden9"),
        (
            "-----BEGIN PRIVATE KEY-----\nMIIabc09\n-----END PRIVATE KEY-----",
            "MIIabc09",
        ),
        (
            "Authorization: Bearer abcdefgh12345678xyz",
            "abcdefgh12345678xyz",
        ),
        (r#"{"zed@corp.fr":{"role":"admin"}}"#, "zed@corp.fr"),
        ("<!-- zed@corp.fr --><a/>", "zed@corp.fr"),
        ("<input type=email value='zed@corp.fr'>", "zed@corp.fr"),
        ("<input name=lastName value=Dupontel>", "Dupontel"),
        ("<param name=\"lastName\">Dupontel</param>", "Dupontel"),
        (r#"{"name":"lastName","value":"Dupontel"}"#, "Dupontel"),
        (r#"{"lastNames":["Dupontel"]}"#, "Dupontel"),
        ("access_token=zq81xx7&scope=a", "zq81xx7"),
    ] {
        let template = replaced(text, "text/plain");
        assert!(!template.contains(value), "{template}");
        let (before, after) = text.split_once(value).unwrap();
        let rendered = render(&template, "fr-FR");
        let kept = rendered.starts_with(before) && rendered.ends_with(after);
        assert!(
            kept && rendered.len() > before.len() + after.len(),
            "{rendered}"
        );
    }
}

/// Every fake value may stand in a JSON text and in an XML one without being escaped.
#[test]
fn no_fake_value_needs_to_be_escaped() {
    let kinds = [
        "Email",
        "PhoneNumber",
        "Iban",
        "FirstName",
        "LastName",
        "StreetName",
        "FullAddress",
        "City",
        "Postcode",
    ];
    for (kind, country) in kinds.iter().flat_map(|k| COUNTRIES.map(|c| (k, c))) {
        for seed in 0..400 {
            let value = render(&format!("{{{{\"{seed}\" | fake({kind})}}}}"), country);
            assert!(
                !value.is_empty() && !value.contains(['"', '\\', '<', '>', '&', '\'', '%', '+']),
                "{value}"
            );
        }
    }
}

#[test]
fn a_header_is_read_by_shape_and_by_the_parameters_of_its_address() {
    let known = Known::default();
    for (value, gone, kept) in [
        (
            "https://a.test/cb?code=1&email=zed%40corp.fr&lastName=Dupontel%20X#top",
            vec!["zed%40corp.fr", "Dupontel"],
            "#top",
        ),
        (
            "attachment; filename=\"zed@corp.fr.pdf\"",
            vec!["zed@corp"],
            "\"",
        ),
        ("zed@corp.fr", vec!["zed@corp.fr"], ""),
    ] {
        let template =
            replace_in_header(value, &seeds(), &known, &mut Replaced::default()).unwrap();
        for country in COUNTRIES {
            let rendered = render(&template, country);
            assert!(
                rendered.ends_with(kept) && rendered.is_ascii(),
                "{rendered}"
            );
            assert!(
                gone.iter().all(|gone| !rendered.contains(gone)),
                "{rendered}"
            );
        }
    }
    assert_eq!(
        replace_in_header(
            "https://a.test/?page=2&q=red%20chair",
            &seeds(),
            &known,
            &mut Replaced::default()
        ),
        None
    );
}

/// Texts made of the signs the readers look for, in any order: a backend may send them.
#[test]
fn any_text_is_read_and_only_what_is_found_changes() {
    let pieces = prop::sample::select(vec![
        "{",
        "}",
        "[",
        "]",
        "\"",
        "\\",
        "\\u00",
        "\\u0040",
        "\\ud83d",
        "\\ude00",
        ":",
        ",",
        "<",
        ">",
        "</",
        "/>",
        "<a ",
        "<![CDATA[",
        "]]>",
        "<!--",
        "&",
        "&#64;",
        "&#x",
        "&lt;",
        ";",
        "=",
        "%",
        "%40",
        "%C3",
        "%A9",
        "+",
        "+33",
        " ",
        "\n",
        "é",
        "\u{a0}",
        "\u{e000}",
        "@",
        ".",
        "a",
        "zed@x.fr",
        "06 71 82 93 14",
        "0671829314",
        "FR7630006000011234567890189",
        "4539578763621486",
        "Bearer ",
        "eyJa.b1.c",
        "://",
        "u:p1@",
        "PRIVATE KEY-----",
        "name",
        "value",
        "\"lastName\":",
        "\"token\":",
        "<nom>",
        "</nom>",
        "Zoé",
        "{{",
        "}}",
        "a1b2",
    ]);
    let text = prop::collection::vec(pieces, 0..24).prop_map(|pieces| pieces.concat());
    let mut runner = proptest::test_runner::TestRunner::new(crate::test_seed::config(
        6_000,
        0x7065_7273_6f6e_0004,
    ));
    let changed = std::cell::Cell::new(0);
    let result = runner.run(&text, |text| {
        for media in [
            "application/json",
            "text/plain",
            "application/x-www-form-urlencoded",
        ] {
            let found = find(&text, Some(media), &Known::default());
            let template = replaced(&text, media);
            // Around the values found, the text, byte for byte.
            let rendered = render(&template, "de-DE");
            let mut rest = rendered.as_str();
            let mut copied = 0;
            for one in &found {
                prop_assert!(copied <= one.range.start && one.range.start < one.range.end);
                let kept = rest.strip_prefix(&text[copied..one.range.start]);
                prop_assert!(kept.is_some(), "{text:?} -> {rendered:?}");
                let given = render(&seeds().replacement(one, false), "de-DE");
                let after = kept.unwrap().strip_prefix(given.as_str());
                prop_assert!(after.is_some(), "{text:?} -> {rendered:?}, {given:?}");
                rest = after.unwrap();
                copied = one.range.end;
            }
            prop_assert_eq!(rest, &text[copied..]);
            changed.set(changed.get() + usize::from(!found.is_empty()));
            let _ = replace_in_header(
                &literal_template(&text),
                &seeds(),
                &Known::default(),
                &mut Replaced::default(),
            );
            let names = vec![(secrets::names(&text), text.as_str())];
            let _ = held(&names, &Known::default(), &mut Replaced::default());
        }
        Ok(())
    });
    result.unwrap();
    assert!(changed.get() > 1_000, "{} texts changed", changed.get());
}

/// `answers` replaced as those of one recording: what one of them tells is known in the others.
fn replaced_together(answers: &[&str]) -> Vec<String> {
    let mut known = Known::default();
    for answer in answers {
        known.learn(&find(answer, None, &Known::default()));
    }
    let one = |answer: &&str| {
        let body = [BodyFragment::Literal {
            value: answer.to_string(),
        }];
        let template = replace_in_body(&body, None, &seeds(), &known, &mut Replaced::default());
        render(
            &template.unwrap_or_else(|| literal_template(answer)),
            "fr-FR",
        )
    };
    answers.iter().map(one).collect()
}

/// An address is read by its parts, decoded: each segment of its path, its query and its fragment.
#[test]
fn a_value_in_an_address_is_replaced() {
    let token = r#"{"token":"zk8Qw77xTq01"}"#;
    for (text, value) in [
        (
            r#"{"href":"https://api.test/users/zed%40corp.fr"}"#,
            "zed%40corp.fr",
        ),
        (
            r#"{"next":"https://api.test/users?email=zed%40corp.fr"}"#,
            "zed%40corp.fr",
        ),
        (
            r#"{"next":"/users?email=zed%40corp.fr#top"}"#,
            "zed%40corp.fr",
        ),
        (
            r#"{"resetUrl":"https://shop.test/reset?token=a81bc81bdead4e5d"}"#,
            "a81bc81bdead4e5d",
        ),
        (
            r#"{"self":"https://api.test/sessions/zk8Qw77xTq01"}"#,
            "zk8Qw77xTq01",
        ),
        (
            r#"{"self":"https:\/\/api.test\/sessions\/zk8Qw77xTq01"}"#,
            "zk8Qw77xTq01",
        ),
        (
            "<a href=\"/pay/4539578763621486?x=1\">pay</a>",
            "4539578763621486",
        ),
        (
            "See https://api.test/reset?a=1&token=a81bc81bdead4e5d, thanks",
            "a81bc81bdead4e5d",
        ),
        (
            r#"{"u":"/go?to=https%3A%2F%2Fa.test%2Fx%3Ftoken%3Da81bc81bdead4e5d"}"#,
            "a81bc81bdead4e5d",
        ),
    ] {
        let after = &replaced_together(&[token, text])[1];
        let (start, end) = text.split_once(value).unwrap();
        assert!(!after.contains(value), "{after}");
        assert!(after.starts_with(start) && after.ends_with(end), "{after}");
    }
    let mut known = Known::default();
    known.learn(&find(token, None, &Known::default()));
    for (value, gone, kept) in [
        ("/users/zed%40corp.fr", &["zed%40"][..], "/users/"),
        ("/sessions/zk8Qw77xTq01", &["zk8Qw77xTq01"], "/sessions/"),
        (
            "<https://a.test/x?access_token=zq81xx7a&page=2>; rel=\"next\", <https://a.test/x?access_token=zq81xx7a&page=9>; rel=\"last\"",
            &["zq81xx7a"],
            "&page=9>; rel=\"last\"",
        ),
        (
            "https://app.test/cb?lang=fr#access_token=2YotnFZFEjr1zCsicMWpAA",
            &["2Yotn"],
            "?lang=fr#access_token=",
        ),
    ] {
        let template =
            replace_in_header(value, &seeds(), &known, &mut Replaced::default()).unwrap();
        let rendered = render(&template, "de-DE");
        assert!(
            gone.iter().all(|gone| !rendered.contains(gone)),
            "{rendered}"
        );
        assert!(rendered.contains(kept) && rendered.is_ascii(), "{rendered}");
    }
    // The same token leads to the same place.
    let both = replaced_together(&[token, r#"{"self":"/sessions/zk8Qw77xTq01"}"#]);
    let drawn = serde_json::from_str::<Value>(&both[0]).unwrap()["token"].clone();
    assert_eq!(
        both[1],
        format!("{{\"self\":\"/sessions/{}\"}}", drawn.as_str().unwrap())
    );
}

/// Words that a name has, or that stand beside a name, and that say nobody.
#[test]
fn an_ordinary_word_is_no_name() {
    let kept = [
        r#"{"userRoles":[{"name":"Admin"}],"customerGroups":[{"name":"Wholesale"}]}"#,
        r#"{"role":"ADMIN","type":"user","color":"Ambre","city":"Paris"}"#,
        r#"{"customerName":"Customer","userName":"User","user":{"name":"Administrator"}}"#,
        r#"{"errors":{"last_name":["can't be blank"],"address":["Address is required"]}}"#,
        r#"{"username":"jdoe","userName":"jdoe","user_name":"jdoe","nom_utilisateur":"jdoe"}"#,
        r#"{"ssh_url":"git@github.com:octocat/Hello-World.git","map":"sprite@2x.json"}"#,
        r#"{"passwordChangedAt":"2024-06-12T10:00:00Z","passwordExpiresAt":1766890000}"#,
        r#"{"password_reset_url":"https://shop.test:8080/reset","isbn":"0140449132"}"#,
        r#"{"nom":"Lyon","code_insee":"69123","code_postal":"69001"}"#,
        r#"{"at":"01.02.24 10.15"}"#,
    ];
    let person = r#"{"firstName":"Ambre","lastName":"Paris"}"#;
    let mut answers = vec![person];
    answers.extend(kept);
    let after = replaced_together(&answers);
    assert!(
        !after[0].contains("Ambre") && !after[0].contains("Paris"),
        "{}",
        after[0]
    );
    assert_eq!(after[1..], kept);
}

#[test]
fn a_mark_before_a_document_hides_nothing() {
    let xml = "\u{feff}<?xml version=\"1.0\"?><customer><lastName>Dupontel</lastName><birthDate>1985-07-14</birthDate></customer>";
    let json = "\u{feff}{\"lastName\":\"Dupontel\",\"birthDate\":\"1985-07-14\"}";
    for text in [xml, json] {
        for media in ["text/xml", "application/json", "text/plain"] {
            let after = replaced(text, media);
            assert!(
                !after.contains("Dupontel") && !after.contains("1985"),
                "{after}"
            );
        }
    }
}

#[test]
fn a_date_written_with_words_stays_one() {
    for (date, kept) in [
        ("14 OCT 1985", &[" OCT "][..]),
        (
            "Tue, 14 Jul 1987 00:00:00 GMT",
            &["Tue, ", " Jul ", " 00:00:00 GMT"],
        ),
        ("/Date(489974400000)/", &["/Date(", ")/"]),
        ("1985-07-14T10:30:00Z", &["T10:30:00Z"]),
    ] {
        let after = replaced(&json!({"birthDate": date}).to_string(), "application/json");
        assert!(kept.iter().all(|k| after.contains(k)), "{after}");
        assert!(
            !after.contains(date) && !after.contains("1985") && !after.contains("1987"),
            "{after}"
        );
        assert_eq!(
            after.len(),
            date.len() + r#"{"birthDate":""}"#.len(),
            "{after}"
        );
    }
}

/// A condition on one kind never takes the value of another, nor what is written in its place.
#[test]
fn the_patterns_of_the_kinds_have_no_value_in_common() {
    let values = [
        (Kind::Email, "zed@corp.fr"),
        (Kind::Phone, "0612345678"),
        (Kind::Phone, "06 12 34 56 78"),
        (Kind::Phone, "+33 6 12 34 56 78"),
        (Kind::Phone, "+1 (212) 555-0123"),
        (Kind::Iban, "FR7630006000011234567890189"),
        (Kind::Iban, "NO9386011117947"),
        (Kind::Card, "4539578763621486"),
        (Kind::Card, "4539 5787 6362 1486"),
        (Kind::Card, "378282246310005"),
        (Kind::Card, "30569309025904"),
        (Kind::National, "255081416802538"),
        (Kind::National, "1 85 07 75 056 123 23"),
        (Kind::National, "12345678Z"),
        (Kind::National, "X1234567L"),
        (Kind::National, "AB123456C"),
        (Kind::National, "078-05-1120"),
        (Kind::National, "RSSMRA85T10A562S"),
    ];
    let kinds = [
        Kind::Email,
        Kind::Phone,
        Kind::Iban,
        Kind::Card,
        Kind::National,
    ];
    let judge = |kind: Kind, value: &str| {
        let takers: Vec<Kind> = kinds.into_iter().filter(|k| k.accepts(value)).collect();
        assert_eq!(takers, [kind], "{value}");
    };
    for (kind, value) in values {
        judge(kind, value);
        let as_json = json!({ "x": value }).to_string();
        for seed in 0..200_u32 {
            let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &seed.to_le_bytes());
            let body = [BodyFragment::Literal {
                value: as_json.clone(),
            }];
            let known = Known::default();
            let after = replace_in_body(&body, None, &Seeds(key), &known, &mut Replaced::default());
            let Some(after) = after else {
                panic!("{value} is not recognised");
            };
            let after: Value =
                serde_json::from_str(&render(&after, COUNTRIES[seed as usize % 6])).unwrap();
            judge(kind, after["x"].as_str().unwrap());
        }
    }
    assert!(!Kind::Email.accepts("mailto:zed@corp.fr"));
    // Spaces are no signs of an IBAN: too rare in what the patterns draw below.
    judge(Kind::National, "AB12  34  56  C");
}

/// The names under which the values of a text are listed.
fn names_of(text: &str, choices: &Choices) -> Vec<String> {
    let found = find(text, None, &Known::with(choices));
    found.iter().map(|one| one.field.to_string()).collect()
}

/// The panel lists names of fields, never a value of the traffic: the one written beside a value may say more than a name.
#[test]
fn a_name_written_beside_a_value_is_shown_when_it_is_only_a_name() {
    let none = Choices::default();
    for (label, shown) in [
        ("lastName", "lastName"),
        ("customer_last_name", "customer_last_name"),
        ("billing.phone-number", "billing.phone-number"),
        ("Zed Dupontel mobile", "value"),
        ("Dupontel_phone", "value"),
    ] {
        let value = if label.contains("ast") {
            "Moreau"
        } else {
            "0612345678"
        };
        let text = json!([{"name": label, "value": value}]).to_string();
        assert_eq!(names_of(&text, &none), [shown], "{label}");
    }
    let text = r#"{"label":"Dupontel's password","value":"hunter2x"}"#;
    assert_eq!(names_of(text, &none), ["value"]);
    let text = r#"<form><f name="Zed Dupontel phone">0612345678</f></form>"#;
    assert_eq!(names_of(text, &none), ["f"]);
    // Kept, or replaced, by the name it is listed under.
    let mut choices = Choices::default();
    assert!(choices.set("value", Some(None)));
    assert!(names_of(r#"[{"name":"Zed mobile","value":"0612345678"}]"#, &choices).is_empty());
    // A key that names somebody is not shown, nor told apart from the texts without a field.
    let text = r#"{"zed@corp.fr":"0612345678"}"#;
    assert_eq!(names_of(text, &none), ["", ""]);
    let mut choices = Choices::default();
    assert!(choices.set("", Some(None)));
    assert!(names_of(text, &choices).is_empty());
}

/// A name of a field is written once, however many values are under it.
#[test]
fn many_values_under_one_name_share_it() {
    let name = "x".repeat(150);
    for value in ["zed@corp.fr", "To zed@corp.fr", "/u/zed@corp.fr"] {
        let text = json!({ name.as_str(): vec![value; 1000] }).to_string();
        let found = find(&text, None, &Known::default());
        assert_eq!(found.len(), 1000);
        if value.starts_with('/') {
            assert!(found.iter().all(|one| &*one.field == "/"));
            continue;
        }
        assert_eq!(*found[0].field, *name);
        assert!(
            found
                .iter()
                .all(|one| Arc::ptr_eq(&one.field, &found[0].field))
        );
    }
    let name = "x".repeat(5000);
    let text = json!({ name.as_str(): ["To zed@corp.fr"] }).to_string();
    assert_eq!(names_of(&text, &Choices::default()), [""]);
}

/// The time after a birth date stays, and nothing else after it.
#[test]
fn what_follows_a_birth_date_is_no_way_out() {
    let seeds = Seeds(ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"dates"));
    for (value, kept) in [
        ("14/07/1985T10:00", "T10:00"),
        ("1985-07-14T10:00:00.000+02:00", "T10:00:00.000+02:00"),
        ("14/07/1985 10:30 PM", " 10:30 PM"),
        ("14/07/1985T10:00\"Zed", ""),
        ("14/07/1985T10:00{{now}}", ""),
        ("14/07/1985T10:00 Zed", ""),
    ] {
        let body = [BodyFragment::Literal {
            value: json!({ "birthDate": value }).to_string(),
        }];
        let mut replaced = Replaced::default();
        let after = replace_in_body(&body, None, &seeds, &Known::default(), &mut replaced);
        let after = render(&after.expect(value), "fr-FR");
        let after: Value = serde_json::from_str(&after).unwrap_or_else(|e| panic!("{e}: {after}"));
        let date = after["birthDate"].as_str().unwrap();
        assert!(!date.contains("Zed") && date != value, "{date}");
        assert!(date.ends_with(kept), "{date}");
    }
}

/// A text about a field is not its value; what was refused is.
#[test]
fn a_message_about_a_field_named_beside_it_stays() {
    let mut known = Known::default();
    known.learn_body(r#"{"firstName":"Zed"}"#, None, &Known::default());
    let of = |value: &str| {
        let text = json!({"errors": [{"field": "firstName", "value": value}]}).to_string();
        find(&text, None, &known).len()
    };
    assert_eq!((of("is required"), of("Zed")), (0, 1));
}

/// The signs that end an address in a sentence may be in one that stands alone.
#[test]
fn a_known_name_is_found_in_a_segment_with_a_quote() {
    let mut known = Known::default();
    known.learn_body(r#"{"lastName":"O'Connell"}"#, None, &Known::default());
    for address in [
        "/users/O'Connell",
        "https://api.test/users/O%27Connell?x=1",
        "see /users/O%27Connell, then",
    ] {
        let mut replaced = Replaced::default();
        let after = replace_in_header(address, &Seeds::drawn(), &known, &mut replaced);
        let after = after.unwrap_or_else(|| panic!("{address} is not read"));
        assert!(!after.contains("Connell"), "{after}");
        assert!(after.contains("/users/"), "{after}");
    }
}

const PATTERNED: [Kind; 5] = [
    Kind::Email,
    Kind::Phone,
    Kind::Iban,
    Kind::Card,
    Kind::National,
];

fn of_one_pattern() -> impl Strategy<Value = (Kind, String)> {
    prop::sample::select(PATTERNED.to_vec()).prop_flat_map(|kind| {
        let pattern = kind.pattern().unwrap();
        let pattern = pattern.trim_start_matches('^').trim_end_matches('$');
        let values = proptest::string::string_regex(pattern).unwrap();
        values.prop_map(move |value| (kind, value))
    })
}

proptest! {
    #![proptest_config(crate::test_seed::config(2_000, 0x0AF4_71E5))]

    /// The whole of each pattern, with every way to space its groups: no value has two kinds.
    #[test]
    fn a_value_drawn_from_a_pattern_has_one_kind((kind, value) in of_one_pattern()) {
        let takers: Vec<Kind> = PATTERNED.into_iter().filter(|k| k.accepts(&value)).collect();
        prop_assert_eq!(takers, [kind], "{}", value);
    }
}

/// `text` with its values replaced, as the mock sends it.
fn sent(text: &str, media: &str, known: &Known) -> String {
    let body = [BodyFragment::Literal { value: text.into() }];
    match replace_in_body(
        &body,
        Some(media),
        &seeds(),
        known,
        &mut Replaced::default(),
    ) {
        Some(template) => render(&template, "fr-FR"),
        None => text.into(),
    }
}

/// A birth date is replaced as one when it is nothing else, however its time is written.
#[test]
fn a_birth_date_is_one_with_its_time_and_with_nothing_else() {
    let known = Known::default();
    for time in [
        "T10:30:00z",
        "t10:30:00z",
        "T10:30:00.000Z",
        "T10:30:00.000000000Z",
        " 10:30:00,5",
        " 10:30",
        " 1:30 PM",
        "T10:30+02:00",
        " 10:30:00 +0200",
        "T103000Z",
        "T10:30:00 UTC",
        "T00:00:00Z[UTC]",
        "T10:30:00.123456789+01:00[Europe/Paris]",
        "",
    ] {
        let read = sent(
            &json!({"birthDate": format!("1985-07-14{time}")}).to_string(),
            "application/json",
            &known,
        );
        let read: Value = serde_json::from_str(&read).unwrap();
        let date = read["birthDate"].as_str().unwrap();
        assert!(
            is_date(&date[..10]) && !date.starts_with("1985-07-14"),
            "{date}"
        );
        // The parts of a second are zeros.
        let kept = time.replace(",5", ",0").replace("123456789", "000000000");
        assert_eq!(&date[10..], kept);
    }
    let nanoseconds = json!({"birthDate": "1985-07-14T10:30:00.123456789Z"}).to_string();
    let after = sent(&nanoseconds, "application/json", &known);
    assert!(after.ends_with("T10:30:00.000000000Z\"}"), "{after}");
    for beside in [
        "T10:30:00Z +33612345678",
        "T10:00 0612345678",
        " 0612345678",
        "T10:30:00.612345678",
        ", Dupontel",
        " Marchand",
        " 10:30 Rose",
        "T10:30:00Z 0612",
    ] {
        let value = format!("1985-07-14{beside}");
        let after = sent(
            &json!({"birthDate": value}).to_string(),
            "application/json",
            &known,
        );
        let beside = beside.trim_matches(|c: char| !c.is_alphanumeric());
        let last = beside.rsplit([' ', '+', '.']).next().unwrap();
        assert!(!after.contains(last), "{value}: {after}");
    }
}

/// Whatever signs surround a birth date, or stand within it, it is not written; a zone after it is no sign of it.
#[test]
fn a_birth_date_is_found_between_any_signs() {
    let known = Known::default();
    let signs = [
        "", "[", "]", "(", ")", "[[", "]]", "[]", "[a]", "<", "\"", " ", ",",
    ];
    let after_it = [
        " TO 1985-07-20]",
        "[UTC]",
        "[!Europe/Paris][u-ca=iso8601]",
        "[07]",
        " [39 years old, verified]",
        "[1 rue des Lilas, Quimper]",
        "[America/New_York][+02:00]",
        "[America/New_York] [u-ca=iso8601]",
        "[America/New_York];",
        // A field of a fixed width.
        "                                                                      ",
        "[America/New_York",
        "[ America/New_York ]",
        "[America/New_York]/1990-01-02[America/New_York]",
    ];
    for date in [
        "1985-07-14",
        "14/07/1985",
        "19850714",
        "1985[07]14",
        "14[07]1985",
        "1985,7,14",
    ] {
        for before in signs {
            for after in signs.iter().chain(&after_it) {
                let value = format!("{before}{date}{after}");
                let read = sent(
                    &json!({"birthDate": value}).to_string(),
                    "application/json",
                    &known,
                );
                let read: Value = serde_json::from_str(&read).unwrap();
                let read = read["birthDate"].as_str().unwrap();
                assert!(!read.contains(date), "{value}: {read}");
            }
        }
    }
}

/// A credential that is the name of a field hides nothing of it; one that only looks like it is no name.
#[test]
fn only_a_credential_written_as_a_name_is_one() {
    for (credential, is_a_name) in [
        ("password", true),
        ("api_key", true),
        ("Client-Assertion", true),
        ("Password!", false),
        ("Password.", false),
        ("Secret__", false),
        ("TOKEN----", false),
        ("hunter2Zed", false),
    ] {
        let mut known = Known::default();
        known.learn_credential(credential);
        assert_eq!(
            known.is_name_of_somebody(credential),
            !is_a_name,
            "{credential}"
        );
    }
}

/// A date in an address or in a form is read there as the date it is.
#[test]
fn a_birth_date_stays_encoded_where_it_was() {
    let known = Known::default();
    let read = |query: &str| -> String {
        let mut pairs = url::form_urlencoded::parse(query.as_bytes());
        pairs
            .find(|(name, _)| name == "birthDate")
            .unwrap()
            .1
            .into_owned()
    };
    for (query, time) in [
        ("birthDate=1985-07-14+10%3A30&x=1", " 10:30"),
        ("birthDate=1985-07-14T10%3A00%2B02%3A00&x=1", "T10:00+02:00"),
        ("birthDate=1985-07-14%2010:30&x=1", " 10:30"),
    ] {
        let form = sent(query, "application/x-www-form-urlencoded", &known);
        let link = sent(
            &json!({"link": format!("/go?{query}")}).to_string(),
            "application/json",
            &known,
        );
        let link: Value = serde_json::from_str(&link).unwrap();
        let header = replace_in_header(
            &format!("/go?{query}"),
            &seeds(),
            &known,
            &mut Replaced::default(),
        );
        for address in [
            form.as_str(),
            link["link"].as_str().unwrap(),
            &header.unwrap(),
        ] {
            let date = read(address.trim_start_matches("/go?"));
            assert!(
                is_date(&date[..10]) && !date.starts_with("1985-07-14"),
                "{address}"
            );
            assert_eq!(&date[10..], time, "{address}");
            assert!(!address.contains(' '), "{address}");
        }
    }
}

/// A number replaced is one that a reader takes, however great.
#[test]
fn a_number_replaced_is_never_out_of_range() {
    let mut choices = Choices::default();
    choices.set("rate", Some(Some(Kind::Phone)));
    let known = Known::with(&choices);
    let long = format!("1{}", "0".repeat(308));
    let decimals: Vec<String> = (0..32)
        .map(|n| format!("{long}.{}", "0".repeat(n + 1)))
        .chain((1..32).map(|n| format!("{long}{}.5e-{n}", "0".repeat(n))))
        .collect();
    for number in [
        "1.7e308", "-1.0e308", "17e307", "0.17e309", "1.0E+308", "1.5e-320", &long, "12.50", "-3",
    ]
    .into_iter()
    .chain(decimals.iter().map(String::as_str))
    {
        let after = sent(
            &format!("{{\"rate\":{number}}}"),
            "application/json",
            &known,
        );
        let read: Value = serde_json::from_str(&after).unwrap_or_else(|e| panic!("{e}: {after}"));
        assert_ne!(read["rate"].as_f64(), number.parse().ok(), "{after}");
    }
}

/// The annotations of an OData answer are names of its format, though each looks like an address.
#[test]
fn an_annotation_of_a_field_is_no_address() {
    for name in [
        "orders@odata.count",
        "orders@odata.nextLink",
        "customer@odata.bind",
        "total@OData.Community.Display.V1.FormattedValue",
        "_owner_value@Microsoft.Dynamics.CRM.lookuplogicalname",
        "value@microsoft.graph.downloadUrl",
    ] {
        assert!(names_nobody(name), "{name}");
        let text = json!({ name: 2 }).to_string();
        assert_eq!(sent(&text, "application/json", &Known::default()), text);
    }
    assert!(!names_nobody("zed@odatalis.fr"));
}

/// A field chosen by the name the rules show for it, wherever an answer writes it.
#[test]
fn a_choice_by_the_whole_name_counts_in_the_answers() {
    const FORM: &str = "application/x-www-form-urlencoded";
    let json = "application/json";
    let mut choices = Choices::default();
    choices.set("user.pseudo", Some(Some(Kind::FirstName)));
    choices.set("pseudo", Some(None));
    let known = Known::with(&choices);
    for (text, media) in [
        (r#"{"user":{"pseudo":"Celestine"}}"#, json),
        (r#"{"data":[{"user":[{"pseudo":"Celestine"}]}]}"#, json),
        (r#"{"url":"/x?user.pseudo=Celestine"}"#, json),
        (r#"{"user":{"pseudo":["Celestine"]}}"#, json),
        ("user.pseudo=Celestine", FORM),
        ("user%5Bpseudo%5D=Celestine", FORM),
        ("<user><pseudo>Celestine</pseudo></user>", "text/xml"),
    ] {
        let after = sent(text, media, &known);
        assert!(!after.contains("Celestine"), "{after}");
    }
    // However many objects and lists hold it, and however far.
    let mut choices = Choices::default();
    let names: Vec<String> = (0..30).map(|n| format!("a{n}")).collect();
    choices.set(&names.join("."), Some(Some(Kind::FirstName)));
    let deep = names.iter().rev().fold(
        json!("Celestine"),
        |held, name| json!({ name.as_str(): [[[[[held]]]]] }),
    );
    let after = sent(&deep.to_string(), json, &Known::with(&choices));
    assert!(!after.contains("Celestine"), "{after}");
    let other = r#"{"team":{"pseudo":"Celestine"}}"#;
    assert_eq!(sent(other, json, &known), other);
}

/// What a segment of a path holds, whatever stands first in it.
#[test]
fn a_credential_is_seen_anywhere_in_a_segment() {
    let mut known = Known::default();
    known.learn_credential("AlbatrosBleu");
    for segment in [
        "a@corp.fr,eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ6ZWQifQ.c2lnbmF0dXJlMTIz",
        "a@corp.fr,AlbatrosBleu",
        "albatrosbleu",
    ] {
        let read = in_segment(segment, &known);
        assert_eq!(read, Some((Held::Value, Kind::Credential)), "{segment}");
    }
}
