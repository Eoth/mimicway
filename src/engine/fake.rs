// The locale follows the request across awaits (including chaos delays), and is visible to the
// same synchronous generators in fragments, templates and Rhai. A Kafka reply scopes one render.
mod samples;
#[cfg(test)]
mod seeded_tests;
use super::TemplateRenderer;

tokio::task_local! {
    pub(crate) static LOCALE: Locale;
}

#[derive(Clone, Copy, Default)]
pub(crate) enum Locale {
    #[default]
    Fr,
    Us,
    Gb,
    De,
    Es,
    It,
}

/// One item of a list. The place is drawn as a `u64`: `fastrand` draws a `usize` differently on a 32-bit machine, where
/// a seed would then give another value.
pub(super) fn pick<T: Copy>(values: &[T]) -> T {
    values[fastrand::u64(..values.len() as u64) as usize]
}

impl Locale {
    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "fr-FR" => Some(Self::Fr),
            "en-US" => Some(Self::Us),
            "en-GB" => Some(Self::Gb),
            "de-DE" => Some(Self::De),
            "es-ES" => Some(Self::Es),
            "it-IT" => Some(Self::It),
            _ => None,
        }
    }

    pub fn of(code: Option<&str>) -> Self {
        code.and_then(Self::parse).unwrap_or_default()
    }

    pub fn current() -> Self {
        LOCALE.try_with(|locale| *locale).unwrap_or_default()
    }

    pub fn first(self) -> String {
        pick(self.samples().first).into()
    }

    pub fn last(self) -> String {
        pick(self.samples().last).into()
    }

    pub fn street(self) -> String {
        let streets = self.samples().streets;
        // The French generator draws the type first, then the name.
        if matches!(self, Self::Fr) {
            let kind = pick(&["Rue", "Avenue", "Boulevard", "Place", "Impasse", "Allee"]);
            format!("{kind} {}", pick(streets))
        } else {
            pick(streets).into()
        }
    }

    pub fn city(self) -> String {
        pick(self.samples().places).0.into()
    }

    pub fn postcode(self) -> String {
        pick(self.samples().places).1.into()
    }

    pub fn address(self) -> String {
        let n = fastrand::u16(1..200);
        let street = self.street();
        let (city, zip, region) = pick(self.samples().places);
        match self {
            Self::Fr => format!("{n} {street}, {zip} {city}"),
            Self::Us => format!("{n} {street}, {city} {region} {zip}"),
            Self::Gb => format!("{n} {street}, {city} {zip}"),
            Self::De | Self::Es => format!("{street} {n}, {zip} {city}"),
            Self::It => format!("{street} {n}, {zip} {city} {region}"),
        }
    }

    pub fn phone(self) -> String {
        let (prefix, digits) = match self {
            Self::Fr => ("019900", 4),   // Arcep 2018-0881, audiovisual works
            Self::Us => ("21255501", 2), // NANPA 555-0100 to 555-0199
            Self::Gb => ("02079460", 3), // Ofcom drama numbers, London
            Self::De => ("03023125", 3), // Bundesnetzagentur 148/2021, Berlin
            // Future expansion (CNMC https://www.cnmc.es/sites/default/files/6171181.pdf, p. 14).
            Self::Es => ("780000", 3),
            // Unassigned in the MIMIT register (https://www.chitichiama.com/prefisso/non-assegnati).
            Self::It => ("3100000", 3),
        };
        format!("{prefix}{}", TemplateRenderer::gen_n_digits(digits))
    }

    pub fn iban(self) -> String {
        let digits = TemplateRenderer::gen_n_digits;
        let (country, bban) = match self {
            // The US has no IBAN. Keep the existing French example there.
            Self::Fr | Self::Us => return TemplateRenderer::gen_iban_fr(),
            Self::Gb => ("GB", format!("NWBK{}", digits(14))),
            Self::De => ("DE", digits(18)),
            Self::Es => {
                let bank = digits(8);
                let account = digits(10);
                let (a, b) = (ccc(&bank), ccc(&account));
                ("ES", format!("{bank}{a}{b}{account}"))
            }
            Self::It => {
                let account = digits(22);
                ("IT", format!("{}{account}", cin(&account)))
            }
        };
        // ISO 13616: move the country and two zeros to the end, expanding A..Z to 10..35.
        let remainder = bban
            .bytes()
            .chain(country.bytes())
            .chain(*b"00")
            .fold(0u32, |r, b| {
                if b.is_ascii_digit() {
                    (r * 10 + u32::from(b - b'0')) % 97
                } else {
                    (r * 100 + u32::from(b - b'A' + 10)) % 97
                }
            });
        format!("{country}{:02}{bban}", 98 - remainder)
    }
}

// Spain's CCC checks the bank and branch (left-padded with two zeros), then the account.
fn ccc(part: &str) -> u32 {
    let weights = [1, 2, 4, 8, 5, 10, 9, 7, 3, 6];
    let sum: u32 = part
        .bytes()
        .zip(&weights[10 - part.len()..])
        .map(|(b, w)| u32::from(b - b'0') * w)
        .sum();
    match 11 - sum % 11 {
        11 => 0,
        10 => 1,
        n => n,
    }
}

// Italian CIN for a numeric ABI, CAB and account. Positions start at one.
fn cin(account: &str) -> char {
    let odd = [1, 0, 5, 7, 9, 13, 15, 17, 19, 21];
    let sum: usize = account
        .bytes()
        .enumerate()
        .map(|(i, b)| {
            let n = usize::from(b - b'0');
            if i % 2 == 0 { odd[n] } else { n }
        })
        .sum();
    char::from(b'A' + (sum % 26) as u8)
}
