//! The personal values and the credentials in what a recording writes, each replaced where it stands (decision 6). The
//! answers are the ones a backend sent: whatever they hold, reading them costs their length, and only the bytes of a
//! value recognised here change.
//!
//! | What a field holds                | Its shape alone tells it (`shapes`)         | The name of its field tells it            |
//! |-----------------------------------|---------------------------------------------|-------------------------------------------|
//! | an e-mail address                 | anywhere in a text                          |                                           |
//! | an IBAN                           | anywhere in a text, its check digits right  |                                           |
//! | a payment card                    | a whole value, its network and Luhn right   | (a credential, by `secrets`)              |
//! | a phone number                    | `+` and a country, or ten digits from a `0` | six digits or more                        |
//! | a national identifier             | a NIR, NINO, DNI, NIE, codice fiscale, or   | six digits or more                        |
//! |                                   | an SSN with its dashes, a whole value       |                                           |
//! | a first, last or full name        |                                             | letters, no digit; `name` alone needs     |
//! |                                   |                                             | something that says a person beside it    |
//! | a street line, a full address     |                                             | several words                             |
//! | a city, a postcode                |                                             | beside a street line or a person          |
//! | a birth date                      |                                             | a date, or a number                       |
//! | a credential (answers)            | a JWT, `Bearer …`, a private key, the       | the names of `secrets`, for one word with |
//! |                                   | password of an address                      | a digit                                   |
//!
//! The name of a field is its own, or that of what holds it when its own says nothing (`{"email": {"value": …}}`,
//! `"phones": […]`), or the one written beside it (`{"name": "lastName", "value": …}`, `<param name="lastName">`).
//!
//! What takes the place of a value (`Seeds`): a seeded placeholder where the fake data have its kind, the same for the
//! same value in the whole recording; otherwise a value of the same signs, drawn from the same keyed hash.
//!
//! What this does not see: a name in a sentence or in a path, one written otherwise as the name of a field (`dupontel=1`
//! for `Dupontel`), a field whose name is not in the lists below, an account
//! name, a text that is neither JSON, XML, HTML nor a form, where shapes alone are looked for.
use super::secrets;
use crate::engine::template::literal_template;
use crate::models::BodyFragment;
use read::{Decoded, Fields, Holder, Written};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

mod read;
mod shapes;

/// Documents written in the values of others that are read, one in another.
const MAX_DEPTH: usize = 3;
/// What a placeholder weighs in the configuration, its quotes escaped, at most.
const PLACEHOLDER_WEIGHT: usize = 64;
/// Holders looked at from a field up, for a name that says something.
const MAX_CLIMB: usize = 4;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Email,
    Phone,
    Iban,
    Card,
    National,
    FirstName,
    LastName,
    FullName,
    Street,
    Address,
    City,
    Postcode,
    BirthDate,
    Credential,
}

impl Kind {
    /// What the values of a kind look like, for the kinds that `shapes` tells: a condition asks for it instead of the
    /// value. No value has the pattern of two kinds, or the rule of one would answer the requests of the other.
    pub fn pattern(self) -> Option<&'static str> {
        Some(match self {
            Kind::Email => r"^[^@\s/:?#]+@[^@\s/:?#]+$",
            Kind::Phone => {
                r"^(?:\+(?:[ .()\x{a0}\x{202f}-]*[0-9]){8,15}|0(?:[ .()\x{a0}\x{202f}-]*[0-9]){9,10}|[1-9][0-9]{8,9})$"
            }
            Kind::Iban => r"^[A-Za-z]{2}[0-9]{2}(?:[ \x{a0}\x{202f}]?[0-9A-Za-z]){11,30}$",
            // Of fourteen, sixteen or nineteen digits, or of fifteen from a 34 or a 37 (American Express).
            Kind::Card => {
                r"^(?:[0-9](?:[ -]*[0-9]){13}|3[ -]*[47](?:[ -]*[0-9]){13}|[0-9](?:[ -]*[0-9]){15}|[0-9](?:[ -]*[0-9]){18})$"
            }
            // A NIR, a NINO, a DNI or a NIE, a codice fiscale, an SSN.
            Kind::National => concat!(
                r"^(?:[12478](?: *[0-9]){4} *[0-9] *[0-9A-Za-z](?: *[0-9]){8}",
                r"|[A-Za-z] *[A-Za-z](?: *[0-9]){6} *[A-Za-z]",
                r"|[0-9A-Za-z](?: *[0-9]){7} *[A-Za-z]",
                r"|[A-Za-z]{6}[0-9]{2}[A-Za-z][0-9]{2}[A-Za-z][0-9]{3}[A-Za-z]",
                r"|[0-9]{3}-[0-9]{2}-[0-9]{4})$",
            ),
            _ => return None,
        })
    }

    /// The name of a parameter of a path that holds one.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Email => "email",
            Kind::Phone => "phone",
            Kind::Iban => "iban",
            Kind::Card => "card",
            _ => "id",
        }
    }

    fn is_a_name(self) -> bool {
        matches!(self, Kind::FirstName | Kind::LastName | Kind::FullName)
    }

    /// Whether a condition on this kind would take a value.
    pub fn accepts(self, value: &str) -> bool {
        self.pattern()
            .and_then(crate::engine::regex_cache::text)
            .is_some_and(|pattern| pattern.is_match(value))
    }
}

/// What the name of a field says of its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    Kind(Kind),
    /// `name`: of a person, if something beside it says so.
    Name,
    Credential,
    /// The user chose what the fields of this name become, or to keep them.
    Chosen(Option<Kind>),
    /// A name as often given to a plain value as to a credential.
    MaybeCredential,
}

/// Names of a kind, in lower case, letters and digits only. A name also tells when its last words are one of these
/// (`billing_first_name`), or when it ends with one of eight letters or more.
const NAMES: &[(Kind, &[&str])] = &[
    (
        Kind::FirstName,
        &[
            "firstname",
            "forename",
            "forenames",
            "givenname",
            "givennames",
            "middlename",
            "nombrepila",
            "prenom",
            "prenoms",
            "prénom",
            "prénoms",
            "primernombre",
            "vorname",
        ],
    ),
    (
        Kind::LastName,
        &[
            "apellido",
            "apellidos",
            "birthname",
            "cognome",
            "familyname",
            "lastname",
            "maidenname",
            "nachname",
            "nomdefamille",
            "nomdenaissance",
            "nomdusage",
            "nomfamille",
            "nomnaissance",
            "nompatronymique",
            "nomusage",
            "surname",
        ],
    ),
    (
        Kind::FullName,
        &[
            "accountholder",
            "accountholdername",
            "cardholder",
            "cardholdername",
            "fullname",
            "holdername",
            "legalname",
            "nombrecompleto",
            "nomcomplet",
            "nomcompleto",
            "nomecompleto",
            "nometprenom",
            "nomprenom",
            "personname",
            "prenomnom",
            "raisonsocialeounom",
            "realname",
            "titulairecompte",
            "vollständigername",
        ],
    ),
    (
        Kind::Phone,
        &[
            "cellphone",
            "cellulare",
            "fax",
            "faxe",
            "gsm",
            "handy",
            "handynummer",
            "landline",
            "mobile",
            "mobilephone",
            "movil",
            "msisdn",
            "phone",
            "phoneno",
            "phonenumber",
            "portable",
            "tel",
            "telefon",
            "telefonnummer",
            "telefono",
            "teléfono",
            "telephone",
            "téléphone",
            "tél",
        ],
    ),
    (
        Kind::National,
        &[
            "bsn",
            "codicefiscale",
            "dni",
            "idnr",
            "nationalid",
            "nationalidentifier",
            "nationalinsurance",
            "nationalinsurancenumber",
            "nie",
            "nif",
            "nino",
            "nir",
            "nss",
            "numeroinsee",
            "numerosecu",
            "numerosecuritesociale",
            "numsecu",
            "passportno",
            "passportnumber",
            "personalausweis",
            "securitesociale",
            "socialsecurity",
            "socialsecuritynumber",
            "ssn",
            "steueridnr",
            "steueridentifikationsnummer",
            "taxid",
        ],
    ),
    (
        Kind::Street,
        &[
            "address1",
            "address2",
            "addressline",
            "adresse1",
            "adresse2",
            "adresseligne",
            "calle",
            "libellevoie",
            "ligneadresse",
            "nomvoie",
            "rue",
            "strasse",
            "straße",
            "street",
            "streetaddress",
            "streetline",
            "streetname",
        ],
    ),
    (
        Kind::Address,
        &[
            "address",
            "addresstext",
            "adresse",
            "adressecomplete",
            "adressepostale",
            "anschrift",
            "direccion",
            "dirección",
            "formattedaddress",
            "fulladdress",
            "indirizzo",
            "mailingaddress",
            "postaladdress",
        ],
    ),
    (
        Kind::City,
        &[
            "ciudad", "city", "citta", "città", "commune", "locality", "ort", "town", "ville",
            "wohnort",
        ],
    ),
    (
        Kind::Postcode,
        &[
            "cap",
            "codepostal",
            "codigopostal",
            "plz",
            "postalcode",
            "postcode",
            "postleitzahl",
            "zip",
            "zipcode",
        ],
    ),
    (
        Kind::BirthDate,
        &[
            "birthdate",
            "birthday",
            "dateofbirth",
            "datenaissance",
            "datedenaissance",
            "datanascita",
            "dob",
            "fechanacimiento",
            "geburtsdatum",
            "geburtstag",
        ],
    ),
];
/// Names of a name, of a person or not.
const PLAIN_NAMES: &[&str] = &[
    "denomination",
    "displayname",
    "name",
    "nom",
    "nombre",
    "nome",
];
/// Words that say a person, in the name of what holds a field or in its own (`customerName`).
const PEOPLE: &[&str] = &[
    "abonne",
    "adherent",
    "applicant",
    "assure",
    "auteur",
    "author",
    "beneficiaire",
    "beneficiary",
    "benutzer",
    "borrower",
    "buyer",
    "candidat",
    "candidate",
    "caller",
    "client",
    "cliente",
    "conducteur",
    "contact",
    "creditor",
    "customer",
    "debtor",
    "destinataire",
    "driver",
    "eleve",
    "employe",
    "employee",
    "expediteur",
    "guest",
    "holder",
    "insured",
    "kunde",
    "locataire",
    "member",
    "membre",
    "owner",
    "passager",
    "passenger",
    "patient",
    "payee",
    "payer",
    "person",
    "personne",
    "proprietaire",
    "recipient",
    "salarie",
    "sender",
    "signatory",
    "student",
    "subscriber",
    "teacher",
    "tenant",
    "titulaire",
    "traveler",
    "traveller",
    "usager",
    "user",
    "usuario",
    "utente",
    "utilisateur",
    "voyageur",
];
/// Those whose `userName` is an account, with which the next requests are made.
const ACCOUNTS: &[&str] = &["benutzer", "user", "usuario", "utente", "utilisateur"];
/// Words that are nobody's name, beside those of `PEOPLE`: the role or the state of an account.
const NOBODY: &[&str] = &[
    "admin",
    "administrateur",
    "administrator",
    "anonymous",
    "default",
    "demo",
    "none",
    "null",
    "root",
    "support",
    "system",
    "test",
    "undefined",
    "unknown",
];
/// Last words of the name of what holds a person, that say nothing more of them: `customerInfo`.
const OF_A_PERSON: &[&str] = &[
    "data", "detail", "details", "dto", "entity", "info", "infos", "item", "items", "list",
    "profile", "record", "records", "response", "result", "results",
];
/// Last words of what holds texts about fields, under the names of those fields (`{"errors": {"lastName": […]}}`).
const ABOUT_FIELDS: &[&str] = &[
    "erreur",
    "erreurs",
    "error",
    "errors",
    "labels",
    "messages",
    "placeholders",
    "translations",
    "violations",
];
/// The words of a date, in the languages of the names above: a birth date that holds another one is no date alone.
const OF_A_DATE: &[&str] = &[
    // English, then what stands beside a number.
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "jan",
    "feb",
    "mar",
    "apr",
    "jun",
    "jul",
    "aug",
    "sep",
    "sept",
    "oct",
    "nov",
    "dec",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "mon",
    "tue",
    "tues",
    "wed",
    "thu",
    "thur",
    "thurs",
    "fri",
    "sat",
    "sun",
    "st",
    "nd",
    "rd",
    "th",
    "of",
    "the",
    "date",
    // French.
    "janvier",
    "février",
    "fevrier",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "aout",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
    "decembre",
    "janv",
    "févr",
    "fevr",
    "fév",
    "avr",
    "juil",
    "déc",
    "lundi",
    "mardi",
    "mercredi",
    "jeudi",
    "vendredi",
    "samedi",
    "dimanche",
    "er",
    "le",
    // Spanish.
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
    "ene",
    "abr",
    "ago",
    "dic",
    "de",
    "del",
    "el",
    // German.
    "januar",
    "februar",
    "märz",
    "juni",
    "juli",
    "oktober",
    "dezember",
    "jän",
    "mär",
    "okt",
    "dez",
    // Italian.
    "gennaio",
    "febbraio",
    "aprile",
    "maggio",
    "giugno",
    "luglio",
    "settembre",
    "ottobre",
    "dicembre",
    "gen",
    "mag",
    "giu",
    "lug",
    "set",
    "ott",
    "il",
];
/// Last words of a name that holds the word of a credential, and says something of it (`passwordChangedAt`).
const OF_A_CREDENTIAL: &[&str] = &[
    "age",
    "algorithm",
    "at",
    "attempts",
    "changed",
    "count",
    "date",
    "days",
    "enabled",
    "expiration",
    "expired",
    "expires",
    "expiry",
    "length",
    "link",
    "on",
    "policy",
    "required",
    "size",
    "status",
    "strength",
    "time",
    "type",
    "updated",
    "uri",
    "url",
];
/// Numbers of things, some of which have ten digits after a zero (ISBN-10).
const OF_THINGS: &[&str] = &["ean", "gtin", "isbn", "issn", "sku", "upc"];
/// Words that say which one, before the name of a kind (`billing_first_name`).
const WHICH_ONE: &[&str] = &[
    "billing",
    "delivery",
    "emergency",
    "facturation",
    "home",
    "livraison",
    "main",
    "mother",
    "new",
    "old",
    "other",
    "primary",
    "secondary",
    "shipping",
    "spouse",
    "work",
];
/// Last words that say nothing more of a name: `phoneNumber`, `addressLine2`.
const LAST_WORDS: &[&str] = &[
    "1", "2", "3", "line1", "line2", "no", "num", "number", "numero",
];

/// What the name of a field says.
fn of_name(name: &str) -> Option<Named> {
    if name.len() > secrets::MAX_NAME || !name.contains(char::is_alphabetic) {
        return None;
    }
    let mut words = secrets::words(name);
    let whole = words.concat();
    let find = |name: &str, end: bool| {
        NAMES.iter().find_map(|(kind, names)| {
            let told = names
                .iter()
                .any(|n| *n == name || (end && n.len() >= 8 && name.ends_with(n)));
            told.then_some(*kind)
        })
    };
    if let Some(kind) = find(&whole, true) {
        return Some(Named::Kind(kind));
    }
    if secrets::is_credential_name(name) {
        let of_it = words.last().is_some_and(|w| is_in(OF_A_CREDENTIAL, w));
        return (!of_it).then_some(Named::Credential);
    }
    loop {
        for count in 1..=words.len().min(4) {
            let last = words[words.len() - count..].concat();
            let one = last.strip_suffix('s').unwrap_or(&last);
            if let Some(kind) = find(&last, false).or_else(|| find(one, false)) {
                return Some(Named::Kind(kind));
            }
        }
        let ends = words
            .last()
            .is_some_and(|w| LAST_WORDS.contains(&w.as_str()));
        if !ends || words.len() == 1 {
            break;
        }
        words.pop();
    }
    // `customerName`, `nom_client`: the name of somebody; `fileName` is not.
    let own = |word: &String| is_in(PLAIN_NAMES, word);
    if words.len() == 2 && words.iter().any(own) && words.iter().any(|w| is_in(ACCOUNTS, w)) {
        return None;
    }
    if words.len() > 1 && words.iter().any(own) && words.iter().any(|w| is_person(w)) {
        return Some(Named::Kind(Kind::FullName));
    }
    if PLAIN_NAMES.contains(&whole.as_str()) {
        return Some(Named::Name);
    }
    secrets::is_doubtful_name(name).then_some(Named::MaybeCredential)
}

/// Whether a text is the name of a field and nothing else: `customer_last_name`, but not `Zed Dupontel mobile`, which
/// names somebody beside.
fn is_only_a_name(text: &str) -> bool {
    if text.len() > secrets::MAX_NAME {
        return false;
    }
    let mut words = secrets::words(text);
    while words.len() > 1 && words.last().is_some_and(|w| is_in(LAST_WORDS, w)) {
        words.pop();
    }
    let told = |last: &str| {
        is_in(PLAIN_NAMES, last)
            || NAMES.iter().any(|(_, names)| is_in(names, last))
            || secrets::is_bare_credential_name(last)
    };
    let before = |words: &[String]| words.iter().all(|w| is_person(w) || is_in(WHICH_ONE, w));
    (0..words.len()).any(|at| told(&words[at..].concat()) && before(&words[..at]))
}

fn is_in(words: &[&str], word: &str) -> bool {
    words.contains(&word)
}

fn is_person(word: &str) -> bool {
    is_in(PEOPLE, word) || word.strip_suffix('s').is_some_and(|one| is_in(PEOPLE, one))
}

/// Whether what has this name is a person, or a list of them: `customers`, `orderCustomer`, `customerInfo`, but not
/// `userRoles`.
fn says_a_person(name: &str) -> bool {
    if name.len() > secrets::MAX_NAME {
        return false;
    }
    let mut words = secrets::words(name);
    while words.len() > 1 && words.last().is_some_and(|w| is_in(OF_A_PERSON, w)) {
        words.pop();
    }
    words.last().is_some_and(|word| is_person(word))
}

/// Whether the last word of a name is one of `words`.
fn ends_with(name: &str, words: &[&str]) -> bool {
    name.len() <= secrets::MAX_NAME
        && secrets::words(name)
            .last()
            .is_some_and(|word| is_in(words, word))
}

/// Whether a name is made of words that name nobody: `Admin`, `Test User`.
fn is_nobody(value: &str) -> bool {
    value.len() <= secrets::MAX_NAME && {
        let words = secrets::words(value);
        words.iter().all(|w| is_person(w) || is_in(NOBODY, w))
    }
}

/// A value recognised in a text.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Found {
    /// Its place in the text.
    pub range: Range<usize>,
    pub kind: Kind,
    /// The name of the field that holds it, empty in a text without one, or when the name is itself personal. Shared:
    /// a list of a thousand values is under one name.
    pub field: Arc<str>,
    /// Its field is kept as it is: only its place counts, where no shape is looked for.
    kept: bool,
    /// It is a credential, whatever the user chose for its field.
    credential: bool,
    /// What it says.
    pub value: String,
    /// The city and the postcode it goes with, which take one seed.
    place: Option<String>,
    written: Written,
}

/// Whether a value may be what the name of its field says.
fn fits(kind: Kind, value: &str, written: Written) -> bool {
    let figures = value.bytes().filter(u8::is_ascii_digit).count();
    let letters = || value.contains(char::is_alphabetic);
    // The label of a field in a form or in a catalogue of texts (`"firstName": "First name"`).
    let label = || of_name(value).is_some() || is_nobody(value);
    if written == Written::Number {
        let whole = value.bytes().all(|b| b.is_ascii_digit());
        return whole && figures >= 6 && !matches!(kind, Kind::City | Kind::Street | Kind::Address)
            || (whole && kind == Kind::Postcode && figures >= 4);
    }
    match kind {
        Kind::Phone => {
            let of_phone =
                |c: char| c.is_ascii_digit() || c.is_whitespace() || "+().-/".contains(c);
            (6..=20).contains(&figures) && value.chars().all(of_phone)
        }
        Kind::National => {
            figures >= 5
                && value.len() <= 30
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || " .-/".contains(c))
        }
        Kind::FirstName | Kind::LastName | Kind::FullName => {
            value.len() <= 120
                && figures == 0
                && letters()
                && !value.contains(['@', '{', '<', '/', '_'])
                && value.split_whitespace().count() <= 8
                && !label()
        }
        Kind::Street | Kind::Address => {
            value.len() <= 300
                && letters()
                && value.trim().contains(char::is_whitespace)
                && !value.contains("://")
                && !label()
        }
        Kind::City => value.len() <= 80 && figures == 0 && letters() && !label(),
        Kind::Postcode => {
            (3..=12).contains(&value.trim().len())
                && figures >= 2
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || " -".contains(c))
        }
        Kind::BirthDate => {
            let date = without_zone(value);
            let letters = date.chars().filter(|c| c.is_alphabetic()).count();
            (6..=40).contains(&date.len()) && value.len() <= 80 && figures >= 4 && letters <= 12
        }
        Kind::Credential => {
            secrets::is_secret_text(value)
                || (value.len() >= 3 && figures > 0 && !value.contains(char::is_whitespace))
        }
        Kind::Email | Kind::Iban | Kind::Card => false,
    }
}

/// A date without the zone and the calendar written after it (RFC 9557): `[Europe/Paris][u-ca=iso8601]`. Brackets around
/// the date, or around a part of it, are no zone.
fn without_zone(date: &str) -> &str {
    let mut date = date.trim_end();
    while let Some((before, zone)) = date.strip_suffix(']').and_then(|d| d.rsplit_once('[')) {
        let named = zone
            .trim_start_matches('!')
            .starts_with(char::is_alphabetic);
        if !named || !before.contains(|c: char| c.is_ascii_digit()) {
            break;
        }
        date = before;
    }
    date
}

/// What is known of what holds fields, once they are all read.
#[derive(Default, Clone)]
struct Around {
    /// Something in it says a person.
    person: bool,
    /// It has a street line.
    street: bool,
    /// One of its fields is the name of another one, whose value is beside it.
    named: Option<(Named, usize)>,
    city: Option<usize>,
    postcode: Option<usize>,
}

/// The names of a text, each looked up once: a list repeats the same few.
struct Names<'k> {
    seen: HashMap<String, Option<Named>>,
    /// Whether a longer name that the user chose ends with this one.
    ends: HashMap<String, bool>,
    /// For each holder, the nearest one with a name, itself or above; 0 for none. Empty when the user chose nothing.
    named: Vec<usize>,
    choices: &'k Choices,
}

/// The names of fields as they are shown, each written once.
#[derive(Default)]
struct Shown(RefCell<HashMap<String, Arc<str>>>);

impl Shown {
    fn of(&self, name: &str) -> Arc<str> {
        if name.len() > MAX_FIELD {
            return Arc::default();
        }
        let mut shown = self.0.borrow_mut();
        if let Some(known) = shown.get(name) {
            return Arc::clone(known);
        }
        let one: Arc<str> = match names_nobody(name) {
            true => Arc::from(name),
            false => Arc::default(),
        };
        if shown.len() < 4096 {
            shown.insert(name.to_string(), Arc::clone(&one));
        }
        one
    }
}

impl Names<'_> {
    /// What the user chose for a field by its own name, though it says nothing by itself (`text`).
    fn chosen(&self, name: &str) -> Option<Named> {
        // A field may have the name that stands for the paths, or none.
        if matches!(name, "" | IN_A_PATH) {
            return None;
        }
        self.choices.of(name).map(Named::Chosen)
    }

    /// What the user chose for a field by its name after those of what holds it, as the rules show it (`user.pseudo`),
    /// and that name: the longest one chosen.
    fn chosen_within(
        &mut self,
        holders: &[Holder],
        name: &str,
        parent: usize,
    ) -> Option<(Named, String)> {
        if self.choices.0.is_empty() {
            return None;
        }
        let mut above = self.named[parent];
        // An item of a list, the text of an element.
        let mut name = name;
        if name.is_empty() && above != 0 {
            name = &holders[above].name;
            above = self.named[holders[above].parent];
        }
        if name.len() > MAX_FIELD {
            return None;
        }
        let mut goes_on = match self.ends.get(name) {
            Some(known) => *known,
            None => {
                let ends = field_key(name).is_some_and(|own| self.choices.has_longer_than(&own));
                if self.ends.len() < 4096 {
                    self.ends.insert(name.to_string(), ends);
                }
                ends
            }
        };
        let mut whole = name.to_string();
        let mut key = String::new();
        let mut chosen = None;
        // As far as a name chosen says more: its length bounds the climb.
        while goes_on && above != 0 {
            let holder = &holders[above];
            if holder.name.len() > MAX_FIELD {
                break;
            }
            if key.is_empty() {
                key = field_key(name).unwrap_or_default();
            }
            key.insert_str(0, &field_key(&holder.name).unwrap_or_default());
            whole = format!("{}.{whole}", holder.name);
            if let Some(choice) = self.choices.0.get(&key) {
                chosen = Some((Named::Chosen(*choice), whole.clone()));
            }
            goes_on = self.choices.has_longer_than(&key);
            above = self.named[holder.parent];
        }
        chosen
    }

    fn of(&mut self, name: &str) -> Option<Named> {
        // The user may choose a field by a longer name than those that say something by themselves.
        if name.len() > MAX_FIELD {
            return None;
        }
        if let Some(known) = self.seen.get(name) {
            return *known;
        }
        let said = self.chosen(name).or_else(|| of_name(name));
        // The names of an object may all differ, as those of a dictionary do.
        if self.seen.len() < 4096 {
            self.seen.insert(name.to_string(), said);
        }
        said
    }
}

/// The name that tells what a field holds: its own, or that of what holds it when its own says nothing.
fn telling<'f>(holders: &'f [Holder], name: &'f str, mut parent: usize) -> &'f str {
    let mut name = name;
    for _ in 0..MAX_CLIMB {
        if !secrets::says_nothing(name) || parent == 0 {
            break;
        }
        name = &holders[parent].name;
        parent = holders[parent].parent;
    }
    name
}

/// What a field says by itself.
struct ByItself<'f> {
    /// By its name.
    own: Option<Named>,
    /// By its value.
    shape: Option<Kind>,
    /// The name the user chose it by, when it is its own.
    chosen_as: Option<Cow<'f, str>>,
}

/// The values recognised in the fields of a text, by the field.
fn recognise(fields: &Fields, depth: usize, known: &Known) -> Vec<Vec<Found>> {
    let Fields {
        holders, leaves, ..
    } = fields;
    let mut named = Vec::new();
    if !known.choices.0.is_empty() {
        named.push(0);
        for (at, holder) in holders.iter().enumerate().skip(1) {
            // A name without a letter nor a digit (`_`) says nothing more of the field, and would make the climb as
            // long as they are many: each step then adds a sign to a name no longer than those chosen.
            let nearest = match holder.name.chars().any(char::is_alphanumeric) {
                true => at,
                false => named[holder.parent],
            };
            named.push(nearest);
        }
    }
    let mut names = Names {
        named,
        seen: HashMap::new(),
        ends: HashMap::new(),
        choices: &known.choices,
    };
    let mut around = vec![Around::default(); holders.len()];
    let is_thing = |name: &str, value: &str| is_whole_number(value) && ends_with(name, OF_THINGS);
    // What holds texts about the fields it names, however far below: a holder comes after its own.
    let mut about = vec![false; holders.len()];
    for (at, holder) in holders.iter().enumerate().skip(1) {
        about[at] = about[holder.parent] || ends_with(&holder.name, ABOUT_FIELDS);
    }
    let shown = Shown::default();
    // What each field says by itself, then what its neighbours need to know of it.
    let mut said: Vec<ByItself> = Vec::with_capacity(leaves.len());
    for (at, leaf) in leaves.iter().enumerate() {
        let value = leaf.value.text.as_ref();
        let name = telling(holders, &leaf.name, leaf.parent);
        let chosen: Option<(Named, Cow<str>)> = match leaf.is_name {
            true => None,
            false => names
                .chosen_within(holders, &leaf.name, leaf.parent)
                .map(|(named, whole)| (named, Cow::Owned(whole)))
                .or_else(|| {
                    let named = names.chosen(&leaf.name)?;
                    Some((named, Cow::Borrowed(leaf.name.as_ref())))
                }),
        };
        let own = chosen.as_ref().map(|(named, _)| *named);
        let own = own.or_else(|| (!leaf.is_name).then(|| names.of(name)).flatten());
        let own = own.filter(|own| !about[leaf.parent] || matches!(own, Named::Chosen(_)));
        let shape = shapes::whole(value);
        let shape = shape.filter(|kind| *kind != Kind::Phone || !is_thing(name, value));
        let beside = &mut around[leaf.parent];
        if !leaf.is_name && secrets::is_naming(&leaf.name) && value.len() <= 40 {
            beside.named = beside.named.or(names.of(value).map(|named| (named, at)));
        }
        let kind = match own {
            Some(Named::Kind(kind)) if fits(kind, value, leaf.written) => Some(kind),
            Some(Named::Chosen(kind)) => kind,
            _ => None,
        };
        if let Some(kind) = kind {
            match kind {
                Kind::FirstName
                | Kind::LastName
                | Kind::FullName
                | Kind::Phone
                | Kind::National
                | Kind::BirthDate => beside.person = true,
                Kind::Street | Kind::Address => beside.street = true,
                Kind::City => beside.city = beside.city.or(Some(at)),
                Kind::Postcode => beside.postcode = beside.postcode.or(Some(at)),
                _ => {}
            }
        }
        beside.person |= matches!(shape, Some(Kind::Email | Kind::Phone | Kind::National));
        said.push(ByItself {
            own,
            shape,
            chosen_as: chosen.map(|(_, name)| name),
        });
    }
    // What holds the ways to reach somebody says it of them.
    for at in (1..holders.len()).rev() {
        let Holder { parent, name } = &holders[at];
        if around[at].person
            && name.len() <= secrets::MAX_NAME
            && secrets::words(name).first().is_some_and(|w| w == "contact")
        {
            around[*parent].person = true;
        }
    }
    let person =
        |holder: usize| around[holder].person || says_a_person(telling(holders, "", holder));
    leaves
        .iter()
        .zip(said)
        .map(|(leaf, by_itself)| {
            let ByItself {
                own,
                shape,
                chosen_as,
            } = by_itself;
            let value = leaf.value.text.as_ref();
            let named = match leaf.element.and_then(|element| around[element].named) {
                _ if chosen_as.is_some() => None,
                Some(named) => Some(named),
                None if !leaf.is_name && secrets::says_nothing(&leaf.name) => {
                    around[leaf.parent].named
                }
                None => None,
            };
            // `{"errors": [{"field": "lastName", "value": …}]}`: what was refused, or why.
            let named = named.filter(|(named, _)| {
                !about[leaf.parent] || matches!(named, Named::Chosen(_)) || known.has(value)
            });
            let (named, field) = match named {
                None if let Some(name) = &chosen_as => (own, name.as_ref()),
                // The name written beside may say more than a name.
                Some((named, at)) => match leaves[at].value.text.as_ref() {
                    name if matches!(named, Named::Chosen(_)) || is_only_a_name(name) => {
                        (Some(named), name)
                    }
                    _ => (Some(named), leaf.name.as_ref()),
                },
                None if leaf.is_name => (None, ""),
                None => (own, telling(holders, &leaf.name, leaf.parent)),
            };
            // By its name or its form, whatever the user chose and whatever else it is.
            let is_credential = || {
                let of_field = match named {
                    Some(Named::Chosen(_)) => of_name(&leaf.name).or_else(|| of_name(field)),
                    named => named,
                };
                let by_name = match of_field {
                    Some(Named::Credential) => fits(Kind::Credential, value, leaf.written),
                    Some(Named::MaybeCredential) => secrets::looks_drawn(value),
                    _ => false,
                };
                by_name || shape == Some(Kind::Credential) || known.has_credential(value)
            };
            let one = |kind: Kind, place: Option<String>, kept: bool| {
                let start = value.len() - value.trim_start().len();
                let range = start..start + value.trim().len();
                vec![Found {
                    field: shown.of(field),
                    kept,
                    credential: kind == Kind::Credential || is_credential(),
                    value: value[range.clone()].to_string(),
                    range: leaf.value.place(range),
                    kind,
                    place,
                    written: leaf.written,
                }]
            };
            let whole = |kind: Kind, place: Option<String>| one(kind, place, false);
            if let Some(Named::Chosen(choice)) = named {
                if value.trim().is_empty() {
                    return Vec::new();
                }
                let mut found = one(choice.unwrap_or(Kind::Credential), None, choice.is_none());
                // What it holds may be one too: an address, a list.
                let holds_one = || {
                    let within = find_in(value, "", depth + 1, known);
                    within.iter().any(|one| one.credential)
                };
                found[0].credential = is_credential() || holds_one();
                return found;
            }
            let by_name = match named {
                Some(Named::Kind(kind @ (Kind::City | Kind::Postcode))) => {
                    let beside = &around[leaf.parent];
                    (beside.street || person(leaf.parent)).then_some(kind)
                }
                Some(Named::Kind(kind)) => Some(kind),
                Some(Named::Name) => person(leaf.parent).then_some(Kind::FullName),
                Some(Named::Credential) => Some(Kind::Credential),
                Some(Named::MaybeCredential) => {
                    secrets::looks_drawn(value).then_some(Kind::Credential)
                }
                Some(Named::Chosen(_)) | None => None,
            };
            if let Some(kind) = shape {
                return whole(kind, None);
            }
            if let Some(kind) = by_name.filter(|kind| fits(*kind, value, leaf.written)) {
                let beside = &around[leaf.parent];
                let place = match (kind, beside.city, beside.postcode) {
                    (Kind::City | Kind::Postcode, Some(city), Some(postcode)) => Some(format!(
                        "{} {}",
                        leaves[city].value.text, leaves[postcode].value.text
                    )),
                    _ => None,
                };
                return whole(kind, place);
            }
            let short = leaf.written == Written::Number && value.len() < 6;
            let from = Place::Field {
                asked: fields.asked,
                named: matches!(named, Some(Named::Kind(_))),
            };
            if let Some(kind) = known.kind(value, from).filter(|_| !short) {
                return whole(kind, None);
            }
            // A credential elsewhere, which the user keeps in the answers: no condition writes it.
            let elsewhere = known.has_credential(value);
            let kept = || match elsewhere {
                true => one(Kind::Credential, None, true),
                false => Vec::new(),
            };
            if leaf.written == Written::Number || is_thing(&leaf.name, value) {
                return kept();
            }
            let place = |mut found: Found| {
                found.range = leaf.value.place(found.range);
                if leaf.written == Written::Form && found.written == Written::Text {
                    found.written = Written::Form;
                }
                if found.field.is_empty() {
                    found.field = shown.of(field);
                }
                found.credential |= elsewhere;
                found
            };
            let within = find_in(value, "", depth + 1, known);
            match within.is_empty() {
                true => kept(),
                false => within.into_iter().map(place).collect(),
            }
        })
        .collect()
}

/// The fields of a text, by its content type then by its first sign; `None` for a text without any.
fn fields_of<'a>(text: &'a str, content_type: &str) -> Option<Fields<'a>> {
    // A mark of the order of the bytes may open it.
    let first = text
        .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .as_bytes()
        .first()?;
    let is = |word: &str| content_type.contains(word);
    match first {
        b'{' | b'[' => Some(read::json(text)),
        b'<' => Some(read::xml(text)),
        _ if is("json") || is("event-stream") => Some(read::json(text)),
        _ if is("xml") || is("html") => Some(read::xml(text)),
        _ if is("urlencoded") => Some(read::form(text, 0..text.len())),
        b'/' | b'?' => None,
        _ if text.contains('&')
            && text.contains('=')
            && !text.contains([' ', '\n', '<'])
            && !text.contains("://") =>
        {
            Some(read::form(text, 0..text.len()))
        }
        _ => None,
    }
}

fn find_in(text: &str, content_type: &str, depth: usize, known: &Known) -> Vec<Found> {
    if depth > MAX_DEPTH {
        return with_shapes(text, Vec::new());
    }
    let found = match fields_of(text, content_type) {
        Some(fields) => recognise(&fields, depth, known)
            .into_iter()
            .flatten()
            .collect(),
        None => in_addresses(text, depth, known),
    };
    with_shapes(text, found)
}

/// Whether a text is an address and nothing else, whose segments may hold the signs that end one in a sentence
/// (`/users/O'Connell`).
fn is_an_address(text: &str) -> bool {
    let absolute = text.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty() && scheme.bytes().all(|b| b.is_ascii_alphanumeric())
    });
    (text.starts_with('/') || absolute)
        && !text.contains(|c: char| c.is_whitespace() || "<>\"\\".contains(c))
}

/// What ends an address in a sentence.
fn ends_an_address(c: char) -> bool {
    c.is_whitespace() || "<>\"',;()\\".contains(c)
}

/// The values in the addresses of a text: a whole segment of a path, by its shape or because it is known, and the fields
/// of a query or of a fragment. What stands between two spaces, quotes, brackets or commas is an address when it has a
/// `/` or a `?`.
fn in_addresses(text: &str, depth: usize, known: &Known) -> Vec<Found> {
    let mut found = Vec::new();
    let alone = is_an_address(text);
    let apart = |c: char| !alone && ends_an_address(c);
    let paths_kept = known.choices.of(IN_A_PATH) == Some(None);
    let in_segment = |range: Range<usize>| {
        let read = read::segment(text, range);
        let value = read.text.as_ref();
        let shape = shapes::whole(value);
        let kind = shape.or_else(|| known.kind(value, Place::Path));
        let kind = kind.filter(|_| !paths_kept);
        // What the user keeps is written in no condition when it is a credential; `with_shapes` finds those of a shape.
        let credential = shape != Some(Kind::Credential) && known.has_credential(value);
        let kept = kind.is_none();
        let kind = kind.or_else(|| credential.then_some(Kind::Credential))?;
        Some(Found {
            field: Arc::from(IN_A_PATH),
            kept,
            credential: credential || kind == Kind::Credential,
            range: read.place(0..value.len()),
            kind,
            value: value.to_string(),
            place: None,
            written: Written::Address,
        })
    };
    let mut end = 0;
    for word in text.split(apart) {
        // The place of the word: `split` gives them in their order, one sign apart.
        let start = end;
        end = start + word.len();
        end += text[end..].chars().next().map_or(0, char::len_utf8);
        if !word.contains(['/', '?']) {
            continue;
        }
        let authority = word.find("://").map_or(0, |scheme| scheme + 3);
        let path = match authority {
            0 => 0,
            _ => {
                authority
                    + word[authority..]
                        .find(['/', '?', '#'])
                        .unwrap_or(word.len() - authority)
            }
        };
        let asked = word[path..]
            .find(['?', '#'])
            .map_or(word.len(), |n| path + n);
        let mut at = start + path;
        for segment in word[path..asked].split('/') {
            let range = at..at + segment.len();
            at = range.end + 1;
            if segment.is_empty() {
                continue;
            }
            if let Some(one) = in_segment(range.clone()) {
                found.push(one);
            } else if segment.contains(ends_an_address) {
                let mut at = range.start;
                for piece in segment.split(ends_an_address) {
                    found.extend(in_segment(at..at + piece.len()).filter(|_| !piece.is_empty()));
                    // Each of these signs is one byte.
                    at += piece.len() + 1;
                }
            }
        }
        let mut at = start + asked;
        for fields in word[asked..].split_inclusive(['?', '#']) {
            let range = at..at + fields.trim_end_matches(['?', '#']).len();
            at += fields.len();
            if !text[range.clone()].contains('=') {
                continue;
            }
            for mut one in recognise(&read::form(text, range), depth + 1, known)
                .into_iter()
                .flatten()
            {
                one.written = Written::Address;
                found.push(one);
            }
        }
    }
    found
}

/// `found`, with the shapes in what no field says: a comment, a sentence, a script.
fn with_shapes(text: &str, found: Vec<Found>) -> Vec<Found> {
    let mut all: Vec<Found> = Vec::with_capacity(found.len());
    let mut fields = found.into_iter().peekable();
    for (range, kind) in shapes::within(text) {
        while let Some(field) = fields.next_if(|field| field.range.start < range.end) {
            all.push(field);
        }
        if all.last().is_none_or(|last| last.range.end <= range.start) {
            all.push(Found {
                field: Arc::default(),
                kept: false,
                credential: kind == Kind::Credential,
                value: text[range.clone()].to_string(),
                range,
                kind,
                place: None,
                written: Written::Text,
            });
        }
    }
    all.extend(fields);
    all
}

/// The values recognised in a body, in their order, none over another, those the user keeps among them.
fn find_all(text: &str, content_type: Option<&str>, known: &Known) -> Vec<Found> {
    let content_type = content_type.unwrap_or_default().to_ascii_lowercase();
    find_in(text, &content_type, 0, known)
}

/// The values to replace in a body.
pub(super) fn find(text: &str, content_type: Option<&str>, known: &Known) -> Vec<Found> {
    changed(find_all(text, content_type, known), known)
}

/// Whether the body of a request holds what no condition may write: a personal value the user does not keep, or a
/// credential.
pub(super) fn may_not_be_asked(text: &str, content_type: Option<&str>, known: &Known) -> bool {
    let found = find_all(text, content_type, known);
    found.iter().any(|one| one.credential) || !changed(found, known).is_empty()
}

/// `found` without what the user keeps.
fn changed(mut found: Vec<Found>, known: &Known) -> Vec<Found> {
    if !known.choices.0.is_empty() {
        found.retain(|one| !is_kept(one, known));
    }
    found
}

fn is_kept(one: &Found, known: &Known) -> bool {
    one.kept || known.choices.of(&one.field) == Some(None)
}

fn is_whole_number(value: &str) -> bool {
    value.bytes().all(|b| b.is_ascii_digit())
}

/// What the user chose for the fields of a recording, by the letters and digits of their name: the kind of what takes
/// their place, or nothing for those kept as they are.
#[derive(Debug, Clone, Default)]
pub struct Choices(BTreeMap<String, Option<Kind>>);

/// Fields one recording takes a choice for, and the longest name of one.
const MAX_CHOICES: usize = 200;
const MAX_FIELD: usize = 200;

/// The place of a segment of a path among the names of fields.
pub(super) const IN_A_PATH: &str = "/";

/// The letters and digits of a name, `None` for one without any.
fn field_key(field: &str) -> Option<String> {
    if matches!(field, "" | IN_A_PATH) {
        return Some(field.to_string());
    }
    let signs = field.chars().filter(|c| c.is_alphanumeric());
    let key: String = signs.flat_map(char::to_lowercase).collect();
    (!key.is_empty()).then_some(key)
}

impl Choices {
    fn of(&self, field: &str) -> Option<Option<Kind>> {
        // No choice has a longer name, and a backend may write one of any length above each value.
        if self.0.is_empty() || field.len() > MAX_FIELD {
            return None;
        }
        self.0.get(&field_key(field)?).copied()
    }

    /// Whether a name chosen ends with `own` and says more.
    fn has_longer_than(&self, own: &str) -> bool {
        let mut names = self.0.keys();
        names.any(|name| name.len() > own.len() && name.ends_with(own))
    }

    /// Takes a choice, or forgets it (`None`): the recognition decides again. `false` when there are too many, or when
    /// the name is too long or has no letter nor digit.
    pub fn set(&mut self, field: &str, choice: Option<Option<Kind>>) -> bool {
        let Some(key) = field_key(field) else {
            return false;
        };
        match choice {
            None => {
                self.0.remove(&key);
            }
            Some(_) if field.len() > MAX_FIELD => return false,
            Some(_) if self.0.len() >= MAX_CHOICES && !self.0.contains_key(&key) => return false,
            Some(choice) => {
                self.0.insert(key, choice);
            }
        }
        true
    }

    /// The fields chosen, with the kind of what takes the place of their values, `None` for those kept, but those that
    /// `listed` names already.
    pub fn beside<'c>(
        &'c self,
        listed: impl Iterator<Item = &'c str>,
    ) -> impl Iterator<Item = (&'c str, Option<Kind>)> {
        let listed: HashSet<String> = listed.filter_map(field_key).collect();
        let chosen = self
            .0
            .iter()
            .filter(move |(field, _)| !listed.contains(*field));
        chosen.map(|(field, choice)| (field.as_str(), *choice))
    }

    pub fn is_chosen(&self, field: &str) -> bool {
        self.of(field).is_some()
    }
}

/// The fields replaced in what a recording writes, each with the kind given to its values and how many there are.
#[derive(Debug, Default)]
pub struct Replaced(pub BTreeMap<(String, Kind), usize>);

impl Replaced {
    pub(super) fn count(&mut self, found: &[Found]) {
        for Found { field, kind, .. } in found {
            *self.0.entry((field.to_string(), *kind)).or_default() += 1;
        }
    }
}

/// Whether a name holds no personal value itself.
pub(crate) fn names_nobody(name: &str) -> bool {
    shapes::within(name).is_empty() && shapes::whole(name).is_none()
}

/// What a field of a request holds, for the condition that asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// Nothing personal: its value may be written.
    Nothing,
    /// A value whose shape a condition may ask for.
    Shape(Kind),
    /// A value to ask for by its presence.
    Value,
    /// A personal value in its very name, which no condition may write.
    Name,
}

/// The fields of a request, by the names they are under, with their values.
pub(super) type Asked<'a> = [(secrets::Names<'a>, &'a str)];

/// The values recognised in each field of a request, those the user keeps among them.
fn find_all_asked(asked: &Asked, known: &Known) -> Vec<Vec<Found>> {
    let mut fields = Fields::new();
    fields.asked = true;
    let mut holders: HashMap<(usize, &str), usize> = HashMap::new();
    for (names, value) in asked {
        let (own, around) = names
            .split_last()
            .map_or(("", &names[..]), |(o, h)| (*o, h));
        let mut parent = 0;
        for name in around {
            let next = holders.entry((parent, *name));
            parent = *next.or_insert_with(|| fields.hold(parent, Cow::Borrowed(*name)));
        }
        fields.leaves.push(read::Leaf {
            parent,
            name: Cow::Borrowed(own),
            value: Decoded::plain(value, 0..value.len()),
            written: Written::Text,
            element: None,
            is_name: false,
        });
    }
    recognise(&fields, 0, known)
}

/// What each field of a request holds, counted in `replaced`. A credential is written in no condition, though its field be
/// kept: the user keeps what the answers say.
pub(super) fn held(asked: &Asked, known: &Known, replaced: &mut Replaced) -> Vec<Held> {
    let one = |((names, value), all): (&(secrets::Names, &str), Vec<Found>)| {
        let credential = all.iter().any(|one| one.credential);
        let found = changed(all, known);
        replaced.count(&found);
        match found.as_slice() {
            _ if names.iter().any(|name| !names_nobody(name)) => Held::Name,
            _ if credential => Held::Value,
            [] => Held::Nothing,
            [one] if one.range == (0..value.len()) && one.kind.accepts(value) => {
                Held::Shape(one.kind)
            }
            _ => Held::Value,
        }
    };
    let found = find_all_asked(asked, known);
    asked.iter().zip(found).map(one).collect()
}

/// What stands for the values of one recording: the same value always gives the same thing, and nobody without the key,
/// which is never written, can tell which value it was.
#[derive(Clone)]
pub struct Seeds(ring::hmac::Key);

impl std::fmt::Debug for Seeds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Seeds")
    }
}

impl Seeds {
    pub fn drawn() -> Self {
        let mut key = [0; 32];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut key)
            .expect("the system gives random numbers");
        Self(ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &key))
    }

    /// The seed of a value: fifty bits of its keyed hash, in letters and digits.
    fn seed(&self, value: &str) -> String {
        const SIGNS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
        let hash = ring::hmac::sign(&self.0, value.as_bytes());
        let signs = hash.as_ref().iter().take(10);
        signs
            .map(|b| char::from(SIGNS[usize::from(b % 32)]))
            .collect()
    }

    /// Numbers drawn for a value, as many as asked for.
    fn draw(&self, value: &str, again: u8) -> impl FnMut(u32) -> u32 {
        // The value is read once, however many signs are drawn for it.
        let key = self.0.clone();
        let mut context = ring::hmac::Context::with_key(&key);
        context.update(&[0, again]);
        context.update(value.as_bytes());
        let of_value = context.sign();
        let mut block = 0_u32;
        let mut left: Vec<u8> = Vec::new();
        move |below| {
            if left.is_empty() {
                let mut context = ring::hmac::Context::with_key(&key);
                context.update(&[1]);
                context.update(&block.to_le_bytes());
                context.update(of_value.as_ref());
                left = context.sign().as_ref().to_vec();
                block += 1;
            }
            // Four values more likely than the others by one in 64 at most: nothing is guessed from it.
            u32::from(left.pop().unwrap_or_default()) % below
        }
    }

    /// `value` with each of its letters and digits drawn, never the value itself; a sign that a format would read
    /// otherwise becomes `-`.
    fn signs(&self, value: &str, written: Written) -> String {
        let mut drawn = String::new();
        // A short value may be drawn as it was.
        for again in 0..8 {
            drawn = self.signs_once(value, written, again);
            if drawn != value {
                break;
            }
        }
        drawn
    }

    /// A JSON number, whatever its sign and its decimals: its digits drawn, but those of an exponent, the first one never
    /// a zero. One too great for a reader loses its exponent, or a digit.
    fn figures(&self, value: &str, again: u8) -> String {
        let mut draw = self.draw(value, again);
        let first = value.find(|c: char| c.is_ascii_digit());
        let end = value.find(['e', 'E']).unwrap_or(value.len());
        let digit = |(at, c): (usize, char)| match c {
            '0'..='9' if Some(at) == first => from(b'1', draw(9)),
            '0'..='9' => from(b'0', draw(10)),
            _ => c,
        };
        let drawn: String = value[..end].char_indices().map(digit).collect();
        let is_read = |number: &str| number.parse::<f64>().is_ok_and(f64::is_finite);
        let whole = format!("{drawn}{}", &value[end..]);
        if is_read(&whole) || !is_read(value) {
            return whole;
        }
        if is_read(&drawn) {
            return drawn;
        }
        // Of more than 308 digits before its point: those in excess go, after the first one.
        let second = first.map_or(0, |first| first + 1);
        let digits = |c: &u8| c.is_ascii_digit();
        let whole = drawn.bytes().skip(second).take_while(|c| digits(c)).count() + 1;
        drawn[..second].to_string() + &drawn[second + whole.saturating_sub(308)..]
    }

    fn signs_once(&self, value: &str, written: Written, again: u8) -> String {
        if written == Written::Number {
            return self.figures(value, again);
        }
        let mut draw = self.draw(value, again);
        let hexadecimal = value.len() >= 16
            && value.contains(|c: char| c.is_ascii_alphabetic())
            && value.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
        let letters = if hexadecimal { 6 } else { 26 };
        let sign = |c: char| match c {
            '0'..='9' => from(b'0', draw(10)),
            _ if c.is_uppercase() => from(b'A', draw(letters)),
            _ if c.is_alphabetic() => from(b'a', draw(letters)),
            ' ' if written == Written::Form => '+',
            ' ' | '+' if matches!(written, Written::Form | Written::Address) => '-',
            ' ' | '+' | '_' | '.' | '~' | '/' | '=' | ':' | ',' | '(' | ')' => c,
            _ => '-',
        };
        value.chars().map(sign).collect()
    }

    /// A payment card or a national identifier, its signs drawn but what the pattern of its kind reads of a number of
    /// fifteen digits: the network of the card, and the first digit of a NIR, 1 or 2.
    fn number(&self, value: &str, found: &Found) -> String {
        let mut drawn = self.signs(value, found.written);
        let figures = value.bytes().filter(u8::is_ascii_digit).count();
        let mut keep = |nth: usize, digit: char| {
            let place = drawn
                .char_indices()
                .filter(|(_, c)| c.is_ascii_digit())
                .nth(nth);
            if let Some((at, _)) = place {
                drawn.replace_range(at..at + 1, digit.encode_utf8(&mut [0; 4]));
            }
        };
        match found.kind {
            Kind::Card if figures == 15 => {
                for (nth, digit) in value
                    .chars()
                    .filter(char::is_ascii_digit)
                    .take(2)
                    .enumerate()
                {
                    keep(nth, digit);
                }
            }
            Kind::National if figures >= 14 => keep(0, from(b'1', self.draw(value, 0)(2))),
            _ => {}
        }
        drawn
    }

    /// A date written as `value` is: its year between 1930 and 1999, its day and its month at most 12, so that it is
    /// one in whatever order they are written. The time after it is kept, without its parts of a second. `None` when
    /// `value` says anything else, which would be kept with it: a name, a phone number.
    fn date(&self, value: &str) -> Option<String> {
        const TIME: &str = concat!(
            r"[Tt ] *[0-9]{1,2}(?::?[0-9]{2}){0,2}(?:[.,]([0-9]+))?",
            r"(?: ?[AaPp][Mm])?(?: ?(?:[Zz]|UTC|GMT))?(?: ?[+-][0-9]{2}(?::?[0-9]{2})?)?",
            // The zone Java writes after them.
            r"(?:\[(?:Z|UTC|GMT|(?:Africa|America|Antarctica|Arctic|Asia|Atlantic|Australia|Etc|Europe|Indian|Pacific)",
            r"(?:/[A-Za-z_+-]{1,20}[0-9]{0,2}){1,2})\])?$",
        );
        // The hour of `14/07/1985 10:30` stands after a space, as a year does in `14 07 1985`.
        let has_time = |at: usize| {
            let rest = &value[at..];
            match rest.starts_with(' ') {
                true => rest.contains(':'),
                // Not the `T` of `14OCT1985`.
                false => value[..at].ends_with(|c: char| c.is_ascii_digit()),
            }
        };
        let time = crate::engine::regex_cache::text(TIME)?;
        let end = match time.find(value) {
            Some(found) if has_time(found.start()) => found.start(),
            _ => value.len(),
        };
        let mut words = value[..end].split(|c: char| !c.is_alphabetic());
        if !words.all(|word| word.is_empty() || is_in(OF_A_DATE, &word.to_lowercase())) {
            return None;
        }
        let mut draw = self.draw(value, 0);
        let mut out = String::with_capacity(value.len());
        let mut rest = &value[..end];
        while let Some(c) = rest.chars().next() {
            let length = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            match length {
                0 if c.is_alphanumeric() || " /.,-()".contains(c) => out.push(c),
                0 => out.push('-'),
                1 => out.push(from(b'1', draw(9))),
                2 => out.push_str(&format!("{:02}", 1 + draw(12))),
                4 => out.push_str(&(1930 + draw(70)).to_string()),
                8 => {
                    let year_first = matches!(&rest[..2], "18" | "19" | "20");
                    let (year, month, day) = (1930 + draw(70), 1 + draw(12), 1 + draw(12));
                    out.push_str(&match year_first {
                        true => format!("{year}{month:02}{day:02}"),
                        false => format!("{day:02}{month:02}{year}"),
                    });
                }
                _ => out.extend((0..length).map(|_| from(b'1', draw(9)))),
            }
            rest = &rest[length.max(c.len_utf8() * usize::from(length == 0))..];
        }
        // Digits enough for a phone number, in a time.
        let parts = time.captures(&value[end..]).and_then(|found| found.get(1));
        match parts {
            Some(parts) => {
                out.push_str(&value[end..end + parts.start()]);
                out.extend(std::iter::repeat_n('0', parts.len()));
                out.push_str(&value[end + parts.end()..]);
            }
            None => out.push_str(&value[end..]),
        }
        Some(out)
    }

    /// What takes the place of a value, as a template; `address` for one in the address of a header, which takes ASCII
    /// alone and no space.
    fn replacement(&self, found: &Found, address: bool) -> String {
        let value = found.value.as_str();
        if matches!(found.kind, Kind::Card | Kind::National) {
            return self.number(value, found);
        }
        if found.written == Written::Number {
            return self.signs(value, found.written);
        }
        let address = address || found.written == Written::Address;
        let fake = |value: &str, kind: &str| {
            let spaces = match found.written {
                Written::Form => r#" | replace(" ", "+")"#,
                _ => "",
            };
            format!(r#"{{{{"{}" | fake({kind}){spaces}}}}}"#, self.seed(value))
        };
        let told = value.to_lowercase();
        match found.kind {
            Kind::Email => fake(&told, "Email"),
            Kind::Phone => fake(&same_phone(value), "PhoneNumber"),
            Kind::BirthDate => match self.date(value).filter(|date| date != value) {
                None => self.signs(value, found.written),
                Some(date) => match found.written {
                    Written::Form | Written::Address => encoded(&date),
                    Written::Text | Written::Number => date,
                },
            },
            Kind::Card | Kind::National | Kind::Credential => self.signs(value, found.written),
            _ if address => self.signs(value, Written::Address),
            Kind::Iban => fake(&shapes::compact(value), "Iban"),
            Kind::FirstName => fake(&told, "FirstName"),
            Kind::LastName => fake(&told, "LastName"),
            Kind::Street => fake(&told, "StreetName"),
            Kind::Address => fake(&told, "FullAddress"),
            Kind::City => fake(found.place.as_ref().unwrap_or(&told), "City"),
            Kind::Postcode => fake(found.place.as_ref().unwrap_or(&told), "Postcode"),
            Kind::FullName => {
                let space = if found.written == Written::Form {
                    "+"
                } else {
                    " "
                };
                let (first, last, comma) = first_and_last(value);
                let last = fake(&last.to_lowercase(), "LastName");
                match (first, comma) {
                    (None, _) => last,
                    (Some(first), true) => {
                        format!("{last},{space}{}", fake(&first.to_lowercase(), "FirstName"))
                    }
                    (Some(first), false) => {
                        format!("{}{space}{last}", fake(&first.to_lowercase(), "FirstName"))
                    }
                }
            }
        }
    }
}

/// A date as a value of a form or a part of an address, where a `+` and a space say something else.
fn encoded(date: &str) -> String {
    let mut out = String::with_capacity(date.len());
    for c in date.chars() {
        match c.is_ascii_alphanumeric() || "-./:,()".contains(c) {
            true => out.push(c),
            false => {
                let mut bytes = [0; 4];
                let bytes = c.encode_utf8(&mut bytes).bytes();
                out.extend(bytes.map(|b| format!("%{b:02X}")));
            }
        }
    }
    out
}

fn from(first: u8, count: u32) -> char {
    char::from(first + count as u8)
}

/// The digits that two ways to write a phone number share: `+33 6 12 34 56 78` and `0612345678`.
fn same_phone(value: &str) -> String {
    let digits = shapes::digits(value);
    digits[digits.len().saturating_sub(9)..].to_string()
}

/// The first and the last name of a full name, and whether the last one is written first, before a comma. A word in
/// capitals beside another one that is not is a last name.
fn first_and_last(name: &str) -> (Option<&str>, &str, bool) {
    if let Some((last, first)) = name.split_once(',') {
        return (Some(first.trim()), last.trim(), true);
    }
    let Some((start, end)) = name.split_once(char::is_whitespace) else {
        return (None, name, false);
    };
    let capitals = |word: &str| word.chars().count() > 1 && word.to_uppercase() == word;
    match capitals(start) && !capitals(end) {
        true => (Some(end.trim()), start, false),
        false => (Some(start), end.trim(), false),
    }
}

/// The values recognised somewhere in a recording, looked for everywhere in it: a token read in an answer comes back in
/// a path, a name in the box of a search.
#[derive(Debug, Default)]
pub(super) struct Known {
    values: HashMap<String, Kind>,
    /// The names among them, as they were written: `page` is a field, whoever Mr Page is.
    names: HashSet<String>,
    /// The credentials, whatever the user chose for the fields that hold them: no condition writes one.
    credentials: HashSet<String>,
    choices: Choices,
}

/// Words of letters and digits, one sign between two of them: `X-Api-Key`, `access_token`.
fn is_written_as_a_name(name: &str) -> bool {
    let mut words = name.split(['-', '_', '.']);
    words.all(|word| !word.is_empty() && word.chars().all(char::is_alphanumeric))
}

impl Known {
    pub fn with(choices: &Choices) -> Self {
        Self {
            choices: choices.clone(),
            ..Self::default()
        }
    }

    /// Whether a value was recognised somewhere, whatever its place here.
    fn has(&self, value: &str) -> bool {
        !self.values.is_empty() && self.values.contains_key(&value.trim().to_lowercase())
    }

    fn has_credential(&self, value: &str) -> bool {
        !self.credentials.is_empty() && self.credentials.contains(&value.trim().to_lowercase())
    }

    /// Whether the name of a field, or a part of it, is a value recognised somewhere; the name of somebody, as it was
    /// written there.
    pub fn is_name_of_somebody(&self, name: &str) -> bool {
        // The password `password` tells nothing where a field has that name; `Password!` is nobody's field.
        !(secrets::is_bare_credential_name(name) && is_written_as_a_name(name))
            && (self.has_credential(name)
                || self
                    .kind(name, Place::answer())
                    .is_some_and(|kind| !kind.is_a_name() || self.names.contains(name.trim())))
    }

    /// A credential of a request, by the judge of its conditions (`secrets::Fields`): a password may be one plain word,
    /// which is no reason to change that word in the answers.
    pub fn learn_credential(&mut self, value: &str) {
        let value = value.trim();
        if value.len() >= 8 {
            self.credentials.insert(value.to_lowercase());
        }
    }

    /// The values of a body, read with what the user chose alone (`nothing`), so that no order of the bodies counts.
    pub fn learn_body(&mut self, text: &str, content_type: Option<&str>, nothing: &Known) {
        self.learn(&find_all(text, content_type, nothing));
    }

    /// The values of the fields of a request.
    pub fn learn_asked(&mut self, asked: &Asked, nothing: &Known) {
        for found in find_all_asked(asked, nothing) {
            self.learn(&found);
        }
    }

    /// The values of a header of an answer.
    pub fn learn_header(&mut self, value: &str, nothing: &Known) {
        self.learn(&with_shapes(value, in_addresses(value, 1, nothing)));
    }

    fn learn(&mut self, found: &[Found]) {
        for one in found {
            if one.credential {
                self.learn_credential(&one.value);
            }
            if is_kept(one, self) {
                continue;
            }
            let Found { value, kind, .. } = one;
            let telling = match kind {
                // A city alone says nobody, and is the subject of many a request.
                Kind::City | Kind::Postcode => false,
                // `cvv: "123"` is no reason to change every `123`.
                Kind::Credential => value.len() >= 8,
                Kind::FirstName | Kind::LastName | Kind::FullName => {
                    value.chars().count() >= 3 && !is_nobody(value)
                }
                _ => value.chars().count() >= 3,
            };
            if telling {
                if kind.is_a_name() {
                    self.names.insert(value.clone());
                }
                self.values.entry(value.to_lowercase()).or_insert(*kind);
            }
        }
    }

    /// What a value found at `place` is known to be. A name of one word is one of many other things (`Rose`, `Martin`):
    /// it counts in the field of a request, where a search is written; a last name counts elsewhere too, but where the
    /// name of the field says something else (`{"city": "Paris"}`).
    fn kind(&self, value: &str, place: Place) -> Option<Kind> {
        if self.values.is_empty() {
            return None;
        }
        let value = value.trim();
        let kind = self.values.get(&value.to_lowercase()).copied()?;
        let is_name = kind.is_a_name();
        let taken = match place {
            _ if !is_name => true,
            Place::Field { named: true, .. } => false,
            _ if value.contains(char::is_whitespace) => true,
            Place::Field { asked: true, .. } => true,
            Place::Field { .. } | Place::Path => kind == Kind::LastName,
        };
        taken.then_some(kind)
    }
}

/// Where a known value is looked for.
#[derive(Clone, Copy)]
enum Place {
    /// A whole field, of a request (`asked`) or of an answer, whose name says what it holds or not (`named`).
    Field { asked: bool, named: bool },
    /// A whole segment of a path.
    Path,
}

impl Place {
    fn answer() -> Self {
        Place::Field {
            asked: false,
            named: false,
        }
    }
}

/// `text` as a template, up to a placeholder or to its end: a `{` just before one would open it too early.
fn push_text(out: &mut String, text: &str, before_placeholder: bool) {
    match text.strip_suffix('{').filter(|_| before_placeholder) {
        Some(text) => {
            // `{{{`: the two first are one sign for the renderer.
            let text = literal_template(&format!("{text}{{"));
            match text.strip_suffix('{') {
                Some(text) => {
                    out.push_str(text);
                    out.push_str(r#"{{"{"}}"#);
                }
                None => out.push_str(&text),
            }
        }
        None => out.push_str(&literal_template(text)),
    }
}

/// The body of an answer with its values replaced, `None` when it holds none. `body` is the answer in literal text, the
/// addresses that lead to a service of Mimicway already written as templates.
pub(super) fn replace_in_body(
    body: &[BodyFragment],
    content_type: Option<&str>,
    seeds: &Seeds,
    known: &Known,
    replaced: &mut Replaced,
) -> Option<String> {
    // One text, or a value would be read in two halves: a sign that the answer does not have stands for each template.
    let has = |sign: char| {
        let holds =
            |f: &BodyFragment| matches!(f, BodyFragment::Literal { value } if value.contains(sign));
        body.iter().any(holds)
    };
    let mark = ('\u{e000}'..='\u{f8ff}').find(|sign| !has(*sign))?;
    let mut text = String::new();
    let mut templates = Vec::new();
    for fragment in body {
        match fragment {
            BodyFragment::Literal { value } => text.push_str(value),
            BodyFragment::Template { template } => {
                text.push(mark);
                templates.push(template.as_str());
            }
            _ => return None,
        }
    }
    let found = find(&text, content_type, known);
    if found.is_empty() {
        return None;
    }
    replaced.count(&found);
    let mut templates = templates.into_iter();
    let mut out = String::with_capacity(text.len() + 48 * found.len());
    let mut literal = |out: &mut String, text: &str, more: bool| {
        let mut pieces = text.split(mark).peekable();
        while let Some(piece) = pieces.next() {
            let last = pieces.peek().is_none();
            push_text(out, piece, more || !last);
            if !last {
                out.push_str(templates.next().unwrap_or_default());
            }
        }
    };
    let mut copied = 0;
    for found in &found {
        literal(&mut out, &text[copied..found.range.start], true);
        // The templates within what is replaced go with it.
        let within = text[found.range.clone()].matches(mark).count();
        if within > 0 {
            literal(&mut String::new(), &text[found.range.clone()], true);
        }
        out.push_str(&seeds.replacement(found, false));
        copied = found.range.end;
    }
    literal(&mut out, &text[copied..], false);
    Some(out)
}

/// The value of a header of an answer, a template already, with its values replaced: by their shape, and by the names of
/// the parameters of an address.
pub(super) fn replace_in_header(
    value: &str,
    seeds: &Seeds,
    known: &Known,
    replaced: &mut Replaced,
) -> Option<String> {
    let mut found = with_shapes(value, in_addresses(value, 1, known));
    if found.is_empty()
        && let Some(kind) = known.kind(value, Place::answer())
    {
        found.push(Found {
            field: Arc::default(),
            kept: false,
            credential: kind == Kind::Credential,
            range: 0..value.len(),
            kind,
            value: value.to_string(),
            place: None,
            written: Written::Text,
        });
    }
    let found = changed(found, known);
    if found.is_empty() {
        return None;
    }
    replaced.count(&found);
    let mut out = String::with_capacity(value.len());
    let mut copied = 0;
    for found in &found {
        // Written as a template already: only a `{` that would join the placeholder is one more.
        match value[copied..found.range.start].strip_suffix('{') {
            Some(text) => {
                out.push_str(text);
                out.push_str(r#"{{"{"}}"#);
            }
            None => out.push_str(&value[copied..found.range.start]),
        }
        out.push_str(&seeds.replacement(found, true));
        copied = found.range.end;
    }
    out.push_str(&value[copied..]);
    Some(out)
}

/// What a segment of a path holds, decoded, and of which kind. A credential is written in no path, though the user keeps
/// what the paths hold.
pub(super) fn in_segment(segment: &str, known: &Known) -> Option<(Held, Kind)> {
    let shape = shapes::whole(segment);
    let within = shapes::within(segment);
    let is_credential = shape == Some(Kind::Credential)
        || within.iter().any(|(_, kind)| *kind == Kind::Credential)
        || known.has_credential(segment)
        || segment
            .split(ends_an_address)
            .any(|piece| known.has_credential(piece));
    if is_credential {
        return Some((Held::Value, Kind::Credential));
    }
    if known.choices.of(IN_A_PATH) == Some(None) {
        return None;
    }
    if let Some(kind) = shape {
        let held = match kind.accepts(segment) {
            true => Held::Shape(kind),
            false => Held::Value,
        };
        return Some((held, kind));
    }
    known
        .kind(segment, Place::Path)
        .or_else(|| within.first().map(|(_, kind)| *kind))
        .map(|kind| (Held::Value, kind))
}

/// How much longer an answer is in the configuration once its values are replaced.
pub(super) fn weight(text: &str, content_type: Option<&str>) -> usize {
    let one = |found: &Found| match found.kind {
        Kind::Card | Kind::National | Kind::Credential | Kind::BirthDate => 0,
        Kind::FullName => 2 * PLACEHOLDER_WEIGHT,
        _ => PLACEHOLDER_WEIGHT,
    };
    find(text, content_type, &Known::default())
        .iter()
        .map(one)
        .sum()
}

#[cfg(test)]
mod tests;
