// Judge the rendered text, including national check digits, without consulting the generator's tables.
use super::resolve_fake_public as draw;
use crate::engine::fake::{LOCALE, Locale};
use regex::Regex;
use std::collections::{HashMap, HashSet};

fn check_iban(iban: &str) {
    // All the expanded numbers in these countries fit in u128.
    let mut expanded = String::new();
    for c in iban[4..].chars().chain(iban[..4].chars()) {
        expanded.push_str(&c.to_digit(36).unwrap().to_string());
    }
    assert_eq!(expanded.parse::<u128>().unwrap() % 97, 1, "{iban}");
    let bban = &iban[4..];
    match &iban[..2] {
        "FR" => assert_eq!(bban.parse::<u128>().unwrap() % 97, 0),
        "ES" => {
            for (part, key) in [(&bban[..8], 8), (&bban[10..], 9)] {
                let sum: u32 = part
                    .chars()
                    .rev()
                    .zip([6, 3, 7, 9, 10, 5, 8, 4, 2, 1])
                    .map(|(c, weight)| c.to_digit(10).unwrap() * weight)
                    .sum();
                assert_eq!(
                    bban.as_bytes()[key],
                    b"01987654321"[sum as usize % 11],
                    "{iban}"
                );
            }
        }
        "IT" => {
            let sum: usize = bban.as_bytes()[1..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| {
                    let odd = b"BAFHJNPRTV"[usize::from(pair[0] - b'0')] - b'A';
                    usize::from(odd + (pair[1] - b'0'))
                })
                .sum();
            assert_eq!(bban.as_bytes()[0], b'A' + (sum % 26) as u8, "{iban}");
        }
        "DE" | "GB" => {}
        _ => panic!("{iban}"),
    }
}

#[test]
fn local_formats() {
    crate::test_seed::draw_from(0x10ca1e);

    let name = r"\p{Lu}[\p{L}' -]+";
    for (code, first, last, street, city, zip, phone, iban, address, capital) in [
        (
            "fr-FR",
            "François",
            "Dubois",
            r"(?:Rue|Avenue|Boulevard|Place|Impasse|Allee) .+",
            name,
            r"\d{5}",
            r"019900\d{4}",
            r"FR76\d{23}",
            "N S, @ C",
            ("Paris", "75001"),
        ),
        (
            "en-US",
            "James",
            "Smith",
            r".+ (?:Street|Avenue|Road|Lane|Drive)",
            r"[A-Z][a-zA-Z ]+",
            r"\d{5}",
            r"21255501\d{2}",
            r"FR76\d{23}",
            r"N S, C [A-Z]{2} @",
            ("Washington", "20001"),
        ),
        (
            "en-GB",
            "Oliver",
            "Jones",
            r".+ (?:Street|Road|Lane|Close|Way)",
            r"[A-Z][a-zA-Z ]+",
            r"[A-Z]{1,2}\d[A-Z\d]? \d[A-Z]{2}",
            r"02079460\d{3}",
            r"GB\d{2}[A-Z]{4}\d{14}",
            "N S, C @",
            ("London", "SW1A 1AA"),
        ),
        (
            "de-DE",
            "Lukas",
            "Müller",
            r".+(?:straße|weg|platz)",
            name,
            r"\d{5}",
            r"03023125\d{3}",
            r"DE\d{20}",
            "S N, @ C",
            ("Berlin", "10115"),
        ),
        (
            "es-ES",
            "José",
            "García",
            r"(?:Calle|Avenida|Plaza|Paseo) .+",
            name,
            r"\d{5}",
            r"780000\d{3}",
            r"ES\d{22}",
            "S N, @ C",
            ("Madrid", "28001"),
        ),
        (
            "it-IT",
            "Giulia",
            "Rossi",
            r"(?:Via|Piazza|Corso|Viale) .+",
            name,
            r"\d{5}",
            r"3100000\d{3}",
            r"IT\d{2}[A-Z]\d{22}",
            r"S N, @ C [A-Z]{2}",
            ("Roma", "00184"),
        ),
    ] {
        let locale = Locale::parse(code).unwrap();
        LOCALE.sync_scope(locale, || {
            let address = address
                .replace('N', r"[1-9]\d{0,2}")
                .replace('@', &format!("(?<zip>{zip})"))
                .replace('C', &format!("(?<city>{city})"))
                .replace('S', street);
            let mut pairs = HashMap::new();
            for (kind, form) in [
                ("FirstName", name),
                ("LastName", name),
                ("StreetName", street),
                ("City", city),
                ("Postcode", zip),
                ("PhoneNumber", phone),
                ("Iban", iban),
                ("FullAddress", &address),
            ] {
                let pattern = Regex::new(&format!("^{form}$")).unwrap();
                let mut seen = HashSet::new();
                for _ in 0..512 {
                    let value = draw(kind);
                    let found = pattern
                        .captures(&value)
                        .unwrap_or_else(|| panic!("{code} {kind}: {value:?}"));
                    if kind == "Iban" {
                        check_iban(&value);
                    }
                    if kind == "FullAddress" {
                        let zip = pairs
                            .entry(found["city"].to_owned())
                            .or_insert_with(|| found["zip"].to_owned());
                        assert_eq!(zip, &found["zip"], "{value}");
                    }
                    seen.insert(value);
                }
                assert!(seen.len() >= 16, "{code} {kind}");
                match kind {
                    "FirstName" => assert!(seen.contains(first), "{code}"),
                    "LastName" => assert!(seen.contains(last), "{code}"),
                    "City" => assert!(seen.contains(capital.0), "{code}"),
                    "Postcode" => assert!(seen.contains(capital.1), "{code}"),
                    _ => {}
                }
            }
            assert_eq!(pairs[capital.0], capital.1);
        });
    }
}

#[test]
fn explicit_french_kinds_ignore_the_service_locale() {
    let series = || {
        crate::test_seed::draw_from(0xf12);
        (0..512)
            .map(|_| {
                [
                    "PhoneNumberFR",
                    "CityFR",
                    "PostcodeFR",
                    "FullAddressFR",
                    "CountryFR",
                    "IbanFR",
                    "Siren",
                    "Siret",
                ]
                .map(draw)
            })
            .collect::<Vec<_>>()
    };
    let french = series();
    for locale in [
        Locale::Fr,
        Locale::Us,
        Locale::Gb,
        Locale::De,
        Locale::Es,
        Locale::It,
    ] {
        assert_eq!(LOCALE.sync_scope(locale, series), french);
    }
}
