// Each escaping judged by the reader of its format: quick-xml reads back the text of an element, the value of an
// attribute between either quote and a CDATA section, and serde_json writes every string as `json_string` does.
use super::*;
use proptest::prelude::*;

const ALL: [Escaping; 5] = [
    Escaping::XmlText,
    Escaping::XmlAttr,
    Escaping::Cdata,
    Escaping::JsonString,
    Escaping::JsonValue,
];

/// The text quick-xml reads in the first element of `xml`, its attribute `a` when it has one, entities resolved and
/// CDATA sections read as text; `None` when the document is not well formed.
fn read_back(xml: &str) -> Option<String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::reader::Reader::from_str(xml);
    let mut text = String::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) => {
                if let Some(a) = e.try_get_attribute("a").ok()? {
                    return Some(
                        a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .ok()?
                            .into_owned(),
                    );
                }
            }
            event @ (Event::Text(_) | Event::GeneralRef(_) | Event::CData(_)) => {
                text.push_str(&crate::engine::MatchEngine::xml_text(&event)?)
            }
            Event::Eof => return Some(text),
            _ => {}
        }
    }
}

/// XML 1.0, section 2.2, production `Char`, written here apart from the functions judged.
fn char_production(c: char) -> bool {
    let c = u32::from(c);
    c == 0x9
        || c == 0xA
        || c == 0xD
        || (0x20..=0xD7FF).contains(&c)
        || (0xE000..=0xFFFD).contains(&c)
        || c >= 0x10000
}

/// Whether every character of `xml`, and every character a reference `&#…;` stands for, is a `Char`.
fn only_xml_chars(xml: &str) -> bool {
    xml.chars().all(char_production)
        && xml.split("&#").skip(1).all(|r| {
            let number = r.split(';').next().unwrap_or_default();
            let code = match number.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => number.parse().ok(),
            };
            code.and_then(char::from_u32).is_some_and(char_production)
        })
}

fn arb_text() -> impl Strategy<Value = String> {
    prop_oneof![
        "\\PC{0,24}",
        "[<>&\"'\\]\\[!CDATA{}\\\\ a\u{0}-\u{1f}\u{7f}é\u{fffe}\u{ffff}\r\n\t]{0,24}",
    ]
}

/// Texts built from the pieces each escaping treats apart: the end of a CDATA section, the characters written
/// otherwise, and whole JSON literals and numbers.
fn arb_pieces() -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec![
        "]]>", "]]", "]", ">", "<", "&", "\"", "'", "\\", "\r", "\n", "\t", "\u{0}", "\u{1f}",
        "\u{fffe}", "a", "é", "🙂",
    ]);
    prop_oneof![
        prop::collection::vec(piece, 0..8).prop_map(|p| p.concat()),
        arb_number(),
        prop::sample::select(vec!["true", "false", "null"]).prop_map(str::to_string),
    ]
}

/// Texts shaped like a JSON number, valid or not: a sign, digits, a fraction, an exponent, each of them well or badly
/// written, and something after. Exponents keep at most two digits, so that serde_json, which refuses a number beyond
/// the range of `f64`, judges every one.
fn arb_number() -> impl Strategy<Value = String> {
    let select = |pieces: Vec<&'static str>| prop::sample::select(pieces);
    (
        select(vec!["", "", "-", "+"]),
        select(vec!["0", "7", "12", "305", "01", "00", ""]),
        select(vec!["", "", ".", ".5", ".25", ".0", ".125", "..5"]),
        select(vec![
            "", "", "e", "E", "e+", "e-", "e5", "E+10", "e-07", "e+2",
        ]),
        select(vec!["", "", "", "x", ".", "e1", "-"]),
    )
        .prop_map(|(sign, int, fraction, exponent, after)| {
            format!("{sign}{int}{fraction}{exponent}{after}")
        })
}

#[test]
fn every_character_each_escaping_writes_otherwise() {
    assert_eq!(
        Escaping::XmlText.apply("a&b<c>d\"e'f"),
        "a&amp;b&lt;c&gt;d\"e'f"
    );
    assert_eq!(
        Escaping::XmlAttr.apply("a&b<c>d\"e'f"),
        "a&amp;b&lt;c&gt;d&quot;e&apos;f"
    );
    assert_eq!(Escaping::XmlText.apply("a\tb\nc\rd"), "a\tb\nc&#13;d");
    assert_eq!(Escaping::XmlAttr.apply("a\tb\nc\rd"), "a&#9;b&#10;c&#13;d");
    for escaping in [Escaping::XmlText, Escaping::XmlAttr, Escaping::Cdata] {
        assert_eq!(
            escaping.apply("\u{0}\u{1}\u{8}\u{b}\u{c}\u{e}\u{1f}\u{fffe}\u{ffff}\u{fffd}\u{10000}"),
            "\u{fffd}".repeat(10) + "\u{10000}"
        );
    }
    assert_eq!(
        Escaping::JsonString.apply("\"\\\u{8}\u{c}\n\r\t\u{0}\u{1f}\u{7f}é/"),
        "\\\"\\\\\\b\\f\\n\\r\\t\\u0000\\u001f\u{7f}é/"
    );
    assert_eq!(Escaping::JsonString.apply("\u{1a}"), "\\u001a");
    assert_eq!(
        Escaping::Cdata.apply("a]]>b]]>"),
        "a]]]]><![CDATA[>b]]]]><![CDATA[>"
    );
    assert_eq!(Escaping::Cdata.apply("]]]>&<"), "]]]]]><![CDATA[>&<");
    for escaping in ALL {
        assert_eq!(Escaping::from_name(escaping.name()), Some(escaping));
        if escaping != Escaping::JsonValue {
            assert_eq!(escaping.apply("plain text"), "plain text");
        }
    }
    assert_eq!(Escaping::from_name("xml"), None);
}

#[test]
fn json_value_writes_a_json_number_as_it_is_and_any_other_text_as_a_string() {
    for number in [
        "0",
        "-0",
        "7",
        "-12",
        "1.0",
        "0.5",
        "1e999",
        "1E+2",
        "2e-3",
        "-0.0e0",
        "123456789012345678901234567890",
        "true",
        "false",
        "null",
    ] {
        assert_eq!(Escaping::JsonValue.apply(number), number);
    }
    for text in [
        "+1", "01", "-01", ".5", "1.", "1.e2", "NaN", "Infinity", "-", "1e", "1e+", "0x1", " 1",
        "1 ", "", "True", "nul", " null", "a\"b",
    ] {
        let written = Escaping::JsonValue.apply(text);
        assert_eq!(
            serde_json::from_str::<String>(&written).unwrap(),
            text,
            "{written}"
        );
    }
}

proptest! {
    #![proptest_config(crate::test_seed::config(512, 0x6573_6361_7065_2131))]

    #[test]
    fn json_string_writes_what_serde_json_writes(text in arb_text()) {
        let quoted = serde_json::to_string(&text).unwrap();
        prop_assert_eq!(Escaping::JsonString.apply(&text), &quoted[1..quoted.len() - 1]);
    }

    #[test]
    fn each_xml_escaping_reads_back_its_text(text in arb_text()) {
        // What a reader must read back: the text, each character XML 1.0 refuses replaced by U+FFFD; inside a CDATA
        // section, where references are not read, a carriage return read as a line feed, as every reader does.
        let allowed: String = text.chars().map(|c| if char_production(c) { c } else { '\u{fffd}' }).collect();
        let element = format!("<r>{}</r>", Escaping::XmlText.apply(&text));
        prop_assert!(only_xml_chars(&element), "{:?}", element);
        prop_assert_eq!(read_back(&element), Some(allowed.clone()), "{}", element);
        let cdata = format!("<r><![CDATA[{}]]></r>", Escaping::Cdata.apply(&text));
        prop_assert!(only_xml_chars(&cdata), "{:?}", cdata);
        let lines = allowed.replace("\r\n", "\n").replace('\r', "\n");
        prop_assert_eq!(read_back(&cdata), Some(lines), "{}", cdata);
        for quote in ['"', '\''] {
            let xml = format!("<r a={quote}{}{quote}/>", Escaping::XmlAttr.apply(&text));
            prop_assert!(only_xml_chars(&xml), "{:?}", xml);
            prop_assert_eq!(read_back(&xml), Some(allowed.clone()), "{}", xml);
        }
    }

    #[test]
    fn json_value_is_a_value_serde_json_reads_the_same_number_or_the_text(
        text in prop_oneof![
            arb_text(),
            "-?(0|[1-9][0-9]{0,3})(\\.[0-9]{1,3})?([eE][+-]?[0-9]{1,3})?",
            "[-+.eE0-9]{0,6}",
            "(true|false|null|True|nul)",
        ]
    ) {
        let written = Escaping::JsonValue.apply(&text);
        match serde_json::from_str::<serde_json::Value>(&written) {
            // A number out of the range of a float (`1e999`) is still a JSON number: serde_json refuses to build it.
            Err(_) => prop_assert!(written == text && is_json_number(&text), "{}", written),
            Ok(serde_json::Value::String(read)) => prop_assert_eq!(read, text),
            Ok(serde_json::Value::Number(_) | serde_json::Value::Bool(_) | serde_json::Value::Null) => {
                prop_assert_eq!(&written, &text)
            }
            Ok(other) => prop_assert!(false, "{} read as {:?}", written, other),
        }
    }

    #[test]
    fn a_json_number_is_what_serde_json_reads_as_a_number(text in arb_number()) {
        let read = serde_json::from_str::<serde_json::Value>(&text);
        prop_assert_eq!(is_json_number(&text), read.is_ok_and(|v| v.is_number()), "{:?}", text);
    }

    #[test]
    fn the_length_is_said_before_the_text_is_built(text in prop_oneof![arb_text(), arb_pieces()]) {
        for escaping in ALL {
            prop_assert_eq!(escaping.escaped_len(&text), escaping.apply(&text).len());
        }
    }
}
