// The fake data a seed gives: written down for every kind and locale (a value given today must be the same in a later
// version, on any machine), and the same through the three ways to ask for it. Changing one of these values changes
// the answers of the mocks that use a seed: it belongs in the changelog.
//
// What it does not see: whether the values look right (the judges of each kind do, on what is drawn without a seed).
use super::{LOCALE, Locale};
use crate::engine::TemplateRenderer;
use crate::engine::script::{ScriptContext, ScriptEngine};
use crate::engine::template::{TemplateContext, render_template, resolve_seeded_fake};
use crate::models::{BodyFragment, FakeKind};
use std::collections::{HashMap, HashSet};

const CATALOG: &str = include_str!("../../../frontend/src/lib/template-catalog.json");

/// What the seed `42` gives in the default locale.
const FRENCH: [(&str, &str); 23] = [
    ("FirstName", "Marie"),
    ("LastName", "Lefebvre"),
    ("Email", "ursule.roux211@test.fr"),
    ("PhoneNumber", "0199008356"),
    ("PhoneNumberFR", "0635370407"),
    ("CompanyName", "Sigma Ingenierie"),
    ("StreetName", "Impasse des Lilas"),
    ("City", "Strasbourg"),
    ("CityFR", "Strasbourg"),
    ("Postcode", "67000"),
    ("PostcodeFR", "73712"),
    ("Siren", "027431238"),
    ("Siret", "02743123869292"),
    ("FullAddress", "82 Allee du Marechal Foch, 30000 Nimes"),
    ("FullAddressFR", "23 Allee du Moulin, 68921 Angers"),
    ("DatePast", "2024-02-02"),
    ("DateFuture", "2050-05-08"),
    ("TimestampMs", "1686923126633"),
    ("BoolRandom", "false"),
    (
        "LoremSentence",
        "Lorem ipsum dolor sit amet, consectetur adipiscing elit.",
    ),
    ("CountryFR", "Monaco"),
    ("Iban", "FR7685480444575721217672152"),
    ("IbanFR", "FR7685480444575721217672152"),
];

/// The kinds that follow the locale, and what the same seed gives in the others.
const LOCAL: [&str; 8] = [
    "FirstName",
    "LastName",
    "PhoneNumber",
    "StreetName",
    "City",
    "Postcode",
    "FullAddress",
    "Iban",
];
const ELSEWHERE: [(&str, [&str; 8]); 5] = [
    (
        "en-US",
        [
            "Logan",
            "Thomas",
            "2125550183",
            "Lincoln Avenue",
            "San Diego",
            "92101",
            "82 Madison Avenue, Boston MA 02108",
            "FR7685480444575721217672152",
        ],
    ),
    (
        "en-GB",
        [
            "Arthur",
            "Wright",
            "02079460835",
            "The Lane",
            "Leeds",
            "LS1 1UR",
            "82 Abbey Way, York YO1 7HH",
            "GB73NWBK01216919679207",
        ],
    ),
    (
        "de-DE",
        [
            "Maximilian",
            "Schäfer",
            "03023125835",
            "Schillerstraße",
            "Leipzig",
            "04109",
            "Wiesenweg 82, 30159 Hannover",
            "DE89012169196792072685",
        ],
    ),
    (
        "es-ES",
        [
            "Daniel",
            "Jiménez",
            "780000835",
            "Calle de San Juan",
            "Palma",
            "07001",
            "Plaza del Mercado 82, 36201 Vigo",
            "ES4901216919786792072685",
        ],
    ),
    (
        "it-IT",
        [
            "Martina",
            "Bruno",
            "3100000835",
            "Piazza della Libertà",
            "Firenze",
            "50122",
            "Via del Corso 82, 98122 Messina ME",
            "IT93B0121691967920726857799",
        ],
    ),
];

fn in_locale<T>(code: &str, ask: impl FnOnce() -> T) -> T {
    LOCALE.sync_scope(Locale::of(Some(code)), ask)
}

fn with_context<T>(id: &str, ask: impl FnOnce(&TemplateContext) -> T) -> T {
    let path: HashMap<String, String> = [("id".to_string(), id.to_string())].into();
    let none = HashMap::new();
    ask(&TemplateContext {
        row: None,
        state: crate::models::START,
        path_params: &path,
        query_params: &none,
        headers: &none,
        request_body: b"",
        request_path: "",
        seq_counter: 0,
        script_result: None,
    })
}

fn run(script: &str) -> String {
    ScriptEngine::new()
        .execute(
            script,
            &ScriptContext {
                body: String::new(),
                headers: HashMap::new(),
                query_params: HashMap::new(),
                path_params: HashMap::new(),
            },
        )
        .expect("the script runs")
        .value
}

#[test]
fn a_seed_gives_the_values_written_here_in_every_locale() {
    let catalog: serde_json::Value = serde_json::from_str(CATALOG).unwrap();
    let offered: Vec<_> = catalog["fake"].as_array().unwrap().iter().collect();
    assert_eq!(offered, FRENCH.map(|(kind, _)| kind), "a kind has no value");
    for (kind, value) in FRENCH {
        assert_eq!(resolve_seeded_fake(kind, "42"), value, "{kind}");
        in_locale("fr-FR", || {
            assert_eq!(resolve_seeded_fake(kind, "42"), value, "{kind}")
        });
    }
    for (code, values) in ELSEWHERE {
        in_locale(code, || {
            for (kind, french) in FRENCH {
                let expected = LOCAL
                    .iter()
                    .position(|local| *local == kind)
                    .map_or(french, |i| values[i]);
                assert_eq!(resolve_seeded_fake(kind, "42"), expected, "{code} {kind}");
            }
        });
    }
}

#[test]
fn a_template_a_fragment_and_a_script_give_the_same_value() {
    for (code, city) in [("fr-FR", "Strasbourg"), ("de-DE", "Leipzig")] {
        in_locale(code, || {
            with_context("42", |ctx| {
                for template in [
                    "{{path.id | fake(City)}}",
                    "{{\"42\" | fake(\"City\")}}",
                    "{{path.id | trim | fake('City')}}",
                    "{{path.id | fake ( \"City\" )}}",
                ] {
                    assert_eq!(render_template(template, ctx), city, "{template}");
                }
                let fragment = BodyFragment::FakeData {
                    kind: FakeKind::City,
                    seed: Some("42".into()),
                };
                assert_eq!(TemplateRenderer::render_body(&[fragment], &[], ctx), city);
            });
            assert_eq!(run("fake(\"City\", \"42\")"), city);
            assert_eq!(run("fake(\"City\", 42)"), city);
        });
    }
}

#[test]
fn an_unknown_kind_gives_an_empty_text_with_a_seed_too() {
    with_context("42", |ctx| {
        assert_eq!(render_template("{{path.id | fake(Town)}}", ctx), "")
    });
    assert_eq!(run("fake(\"Town\", 42)"), "");
}

#[test]
fn an_integer_fragment_with_a_seed_stays_in_its_bounds_and_does_not_move() {
    let draw = |seed| {
        TemplateRenderer::seeded_fake_data(&FakeKind::Integer { min: 10, max: 20 }, seed)
            .parse::<i64>()
            .unwrap()
    };
    for seed in ["", "1", "2", "client"] {
        assert!((10..=20).contains(&draw(seed)), "{seed}");
        assert_eq!(draw(seed), draw(seed), "{seed}");
    }
}

#[test]
fn a_seeded_value_leaves_the_other_draws_as_they_were() {
    crate::test_seed::draw_from(47);
    let start = fastrand::get_seed();
    let expected: Vec<u64> = (0..4).map(|_| fastrand::u64(..)).collect();
    fastrand::seed(start);
    let mut drawn = Vec::new();
    for (kind, _) in FRENCH.iter().take(4) {
        resolve_seeded_fake(kind, "42");
        drawn.push(fastrand::u64(..));
    }
    assert_eq!(drawn, expected);
}

#[test]
fn neighbouring_seeds_spread_over_the_whole_list_and_the_kinds_do_not_follow_each_other() {
    let names: Vec<(String, String)> = (0..1000)
        .map(|n: u32| {
            let seed = n.to_string();
            (
                resolve_seeded_fake("FirstName", &seed),
                resolve_seeded_fake("LastName", &seed),
            )
        })
        .collect();
    let samples = Locale::Fr.samples();
    let firsts: HashSet<_> = names.iter().map(|(first, _)| first.as_str()).collect();
    assert_eq!(firsts, samples.first.iter().copied().collect());
    let pairs: HashSet<_> = names.iter().collect();
    assert!(
        pairs.len() > samples.first.len() * samples.last.len() / 2,
        "{} different people",
        pairs.len()
    );
}

#[test]
fn a_city_and_its_postcode_a_company_and_its_establishment_go_together() {
    for n in 0..200 {
        let seed = n.to_string();
        for code in ["fr-FR", "en-US", "en-GB", "de-DE", "es-ES", "it-IT"] {
            in_locale(code, || {
                let city = resolve_seeded_fake("City", &seed);
                let postcode = resolve_seeded_fake("Postcode", &seed);
                let places = Locale::current().samples().places;
                assert!(
                    places.iter().any(|(c, p, _)| *c == city && *p == postcode),
                    "{code} {seed}: {city} {postcode}"
                );
            });
        }
        let siret = resolve_seeded_fake("Siret", &seed);
        assert!(siret.starts_with(&resolve_seeded_fake("Siren", &seed)));
    }
}

#[test]
fn a_seed_written_as_a_number_is_its_text_and_none_stays_none() {
    let read = |yaml: &str| yaml_serde::from_str::<BodyFragment>(yaml).unwrap();
    let fragment = |seed: Option<&str>| BodyFragment::FakeData {
        kind: FakeKind::City,
        seed: seed.map(String::from),
    };
    let start = "type: FakeData\nkind: { type: City }\n";
    assert_eq!(read(&format!("{start}seed: 42")), fragment(Some("42")));
    assert_eq!(
        read(&format!("{start}seed: \"042\"")),
        fragment(Some("042"))
    );
    assert_eq!(read(&format!("{start}seed: null")), fragment(None));
    assert_eq!(read(start), fragment(None));
    let json = r#"{"type":"FakeData","kind":{"type":"City"},"seed":-7}"#;
    assert_eq!(
        serde_json::from_str::<BodyFragment>(json).unwrap(),
        fragment(Some("-7"))
    );
}
