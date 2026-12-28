//! The personal values and the credentials that their own shape tells, under any name.
//!
//! `within` looks for them anywhere in a text, in one pass: each candidate reads a bounded number of signs around it.
//! `whole` says what a value is, taken alone: it also knows the shapes that a sentence or a list of numbers would show
//! by chance.
use super::Kind;
use crate::server::recording::secrets::is_secret_text;
use std::ops::Range;

/// Longest part of an e-mail address before its `@`, and longest domain (RFC 5321).
const MAX_LOCAL: usize = 64;
const MAX_DOMAIN: usize = 253;
/// Longest user and password of an address.
const MAX_USER: usize = 256;
/// Who opens the address of a repository (`git@github.com:owner/project.git`).
const REPOSITORIES: [&str; 3] = ["git", "hg", "svn"];
/// What follows the `@` in the names of fields that describe another one, in OData and in the services built on it
/// (`orders@odata.count`): no domain of an address, though it is written as one.
const ANNOTATIONS: [&str; 3] = ["odata.", "microsoft.dynamics.", "microsoft.graph."];
/// What ends the first line of a private key, after the words `PRIVATE KEY`.
const KEY_OPENS: &str = "-----";
/// The length of an IBAN by its country (SWIFT IBAN registry).
const IBAN_LENGTHS: &[(usize, &str)] = &[
    (15, "NO"),
    (16, "BE"),
    (18, "DK FI FO GL NL SD FK"),
    (19, "MK SI"),
    (20, "AT BA EE KZ LT LU MN XK"),
    (21, "CH HR LI LV"),
    (22, "BG BH CR DE GB GE IE ME RS VA"),
    (23, "AE GI IL IQ OM TL SO"),
    (24, "AD CZ ES MD PK RO SA SE SK TN VG"),
    (25, "LY PT ST"),
    (26, "IS TR"),
    (27, "BI DJ FR GR IT MC MR SM"),
    (28, "AL AZ BY CY DO GT HU LB NI PL SV"),
    (29, "BR EG PS QA UA"),
    (30, "JO KW MU YE"),
    (31, "MT SC"),
    (32, "LC"),
    (33, "RU"),
];

pub(super) fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// `text` without the spaces that group its signs.
pub(super) fn compact(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect()
}

/// The e-mail address around the `@` at `at`.
fn email(text: &str, at: usize) -> Option<Range<usize>> {
    let of_local = |c: char| c.is_alphanumeric() || "._%+-'".contains(c);
    let before = text[..at].char_indices().rev().take(MAX_LOCAL);
    let (start, _) = before.take_while(|(_, c)| of_local(*c)).last()?;
    // A quote or a point that opens the address is a sign of the text.
    let start =
        start + (text[start..at].len() - text[start..at].trim_start_matches(['\'', '.']).len());
    let of_domain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '.');
    let after = text[at + 1..].char_indices().take(MAX_DOMAIN);
    let (last, c) = after.take_while(|(_, c)| of_domain(*c)).last()?;
    let domain = text[at + 1..at + 1 + last + c.len_utf8()].trim_end_matches(['-', '.']);
    let (host, top) = domain.rsplit_once('.')?;
    let told = !host.is_empty()
        && !domain.contains("..")
        && top.chars().count() >= 2
        && top.chars().all(char::is_alphabetic)
        && !REPOSITORIES.contains(&&text[start..at])
        && !is_annotation(domain)
        && !is_density(host);
    (start < at && told).then(|| start..at + 1 + domain.len())
}

fn is_annotation(domain: &str) -> bool {
    ANNOTATIONS.iter().any(|start| {
        let opening = domain.get(..start.len());
        opening.is_some_and(|opening| opening.eq_ignore_ascii_case(start))
    })
}

/// `logo@2x.png`, `sprite@1.5x.json`: the name of a file for a dense screen.
fn is_density(host: &str) -> bool {
    host.strip_suffix('x').is_some_and(|scale| {
        !scale.is_empty() && scale.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    })
}

/// What stands before the `@` at `at` in an address with a user (`https://user:password@host`): the place of its
/// password, if any.
fn user_of_address(text: &str, at: usize) -> Option<Option<Range<usize>>> {
    let part = |c: &char| !c.is_whitespace() && !"/?#\"'<>@".contains(*c);
    let before = text[..at].char_indices().rev().take(MAX_USER);
    let start = before.take_while(|(_, c)| part(c)).last()?.0;
    text[..start].ends_with("://").then(|| {
        let colon = text[start..at].find(':')?;
        let password = start + colon + 1..at;
        (!password.is_empty()).then_some(password)
    })
}

/// The IBAN that starts at `at`, its groups apart or not, its check digits right.
fn iban(text: &str, at: usize) -> Option<Range<usize>> {
    let digits = text.as_bytes().get(at + 2)?;
    if !digits.is_ascii_digit() {
        return None;
    }
    let country = text.get(at..at + 2)?.to_ascii_uppercase();
    let length = IBAN_LENGTHS
        .iter()
        .find(|(_, countries)| countries.split(' ').any(|c| c == country))?
        .0;
    let mut signs = Vec::with_capacity(length);
    let mut end = at;
    let mut spaced = false;
    for (i, c) in text[at..].char_indices() {
        if c.is_ascii_alphanumeric() {
            signs.push(c.to_ascii_uppercase() as u8);
            spaced = false;
            end = at + i + 1;
            if signs.len() == length {
                break;
            }
        } else if matches!(c, ' ' | '\u{a0}' | '\u{202f}') && !spaced {
            spaced = true;
        } else {
            return None;
        }
    }
    let ends = !text[end..].starts_with(|c: char| c.is_alphanumeric());
    let checked = signs.len() == length && signs[2..4].iter().all(u8::is_ascii_digit) && {
        let turned = signs[4..].iter().chain(&signs[..4]);
        turned.fold(0_u32, |rest, b| match b {
            b'0'..=b'9' => (rest * 10 + u32::from(b - b'0')) % 97,
            _ => (rest * 100 + u32::from(b - b'A') + 10) % 97,
        }) == 1
    };
    (ends && checked).then_some(at..end)
}

/// The phone number that starts at `at`: `+` and its country, or ten digits after a `0` (France, and the numbers of ten
/// digits of its neighbours). Ten digits in a row are a phone number only as a whole value, in a sentence they are any
/// number: in pairs, they are one anywhere.
fn phone(text: &str, at: usize) -> Option<Range<usize>> {
    let world = text[at..].starts_with('+');
    let first = text.as_bytes().get(at + 1)?;
    if !matches!(first, b'1'..=b'9') {
        return None;
    }
    let mut count = 0;
    let mut end = at;
    let mut separators = 0;
    let mut separator = None;
    let mut last = ' ';
    let mut alike = true;
    let mut between = false;
    let mut paired = true;
    for (i, c) in text[at..].char_indices().skip(usize::from(world)).take(32) {
        if c.is_ascii_digit() {
            count += 1;
            end = at + i + 1;
            // `01.02.24 10.15` is a date.
            if between {
                alike &= *separator.get_or_insert(last) == last;
            }
            between = false;
        } else if matches!(c, ' ' | '.' | '-' | '(' | ')' | '\u{a0}' | '\u{202f}') {
            separators += usize::from(!between);
            paired &= between || count % 2 == 0;
            // `06. 12`: the end of a sentence.
            if between && !world {
                break;
            }
            last = c;
            between = true;
        } else {
            break;
        }
    }
    // `0612345678.5` is a number, `0612345678-ab` a reference.
    let mut after = text[end..].chars();
    let goes_on = match after.next() {
        Some('.' | '-' | '_') => after.next().is_some_and(char::is_alphanumeric),
        Some(c) => c.is_alphanumeric(),
        None => false,
    };
    let ends = !goes_on;
    let told = match world {
        true => (8..=15).contains(&count),
        // The separator after the number, if any, is one more.
        false => {
            let alone = at == 0 && end == text.len();
            count == 10 && alike && (alone || (paired && (4..=5).contains(&separators)))
        }
    };
    (ends && told).then_some(at..end)
}

/// The credentials and the personal values within a text, in their order, none over another.
pub(super) fn within(text: &str) -> Vec<(Range<usize>, Kind)> {
    let mut found: Vec<(Range<usize>, Kind)> = Vec::new();
    // Most texts are words: every shape holds a digit or an `@`, but for a password alone in base 64.
    let may = |b: u8| b.is_ascii_digit() || b == b'@';
    if text.len() < 256 && !text.bytes().any(may) && !text.contains("asic ") {
        return found;
    }
    let of_token = |c: char| c.is_ascii_alphanumeric() || "-._~+/=".contains(c);
    let mut before = None;
    let mut done = 0;
    // Where the last word of the signs of a token ended.
    let mut word_end = 0;
    for (at, c) in text.char_indices() {
        let starts = !before.is_some_and(char::is_alphanumeric);
        let opens = before.is_none_or(|b| b.is_whitespace() || "\"'>(:,;=[/".contains(b));
        before = Some(c);
        if at < done {
            continue;
        }
        let mut take = |range: Range<usize>, kind| {
            done = range.end;
            // An address read from its `@` may start in what was taken for something else.
            if found.last().is_none_or(|(last, _)| last.end <= range.start) {
                found.push((range, kind));
            }
        };
        if c == '@' {
            match user_of_address(text, at) {
                Some(Some(password)) => take(password, Kind::Credential),
                Some(None) => {}
                None => {
                    if let Some(range) = email(text, at) {
                        take(range, Kind::Email);
                    }
                }
            }
            continue;
        }
        if c == '-' && text[at..].starts_with(KEY_OPENS) && before_key(text, at) {
            let start = at + KEY_OPENS.len();
            let length = text[start..].find("-----");
            let end = length.map_or(text.len(), |length| start + length);
            let key = text[start..end].trim();
            let start = end - text[start..end].trim_start().len();
            let end = start + key.len();
            if end > start {
                take(start..end, Kind::Credential);
                continue;
            }
        }
        if at >= word_end && of_token(c) {
            let length = text[at..].find(|c| !of_token(c));
            word_end = length.map_or(text.len(), |length| at + length);
            let word = &text[at..word_end];
            let scheme = text[..at]
                .len()
                .checked_sub(7)
                .and_then(|s| text.get(s..at));
            let after_scheme = scheme.is_some_and(|s| {
                s.eq_ignore_ascii_case("bearer ")
                    || s.get(1..).is_some_and(|s| s.eq_ignore_ascii_case("basic "))
            });
            let secret = match after_scheme {
                true => is_secret_text(&text[at.saturating_sub(7)..word_end]),
                false => word.starts_with("eyJ") && is_secret_text(word),
            };
            if secret {
                take(at..word_end, Kind::Credential);
                continue;
            }
        }
        if opens && matches!(c, '+' | '0') {
            if let Some(range) = phone(text, at) {
                take(range, Kind::Phone);
            }
        } else if starts
            && c.is_ascii_alphabetic()
            && let Some(range) = iban(text, at)
        {
            take(range, Kind::Iban);
        }
    }
    found
}

fn luhn(digits: &str) -> bool {
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| match (u32::from(b - b'0'), i % 2) {
            (d, 0) => d,
            (d, _) if d > 4 => 2 * d - 9,
            (d, _) => 2 * d,
        })
        .sum();
    sum.is_multiple_of(10)
}

/// Whether digits are those of a payment card: the prefix and the length of a network, and the Luhn digit.
pub(super) fn is_card(digits: &str) -> bool {
    let prefix = |length: usize| {
        digits
            .get(..length)
            .and_then(|p| p.parse().ok())
            .unwrap_or(0_u32)
    };
    let network = match digits.len() {
        14 => matches!(prefix(2), 30 | 36 | 38 | 39),
        15 => matches!(prefix(2), 34 | 37),
        16 => {
            matches!(prefix(1), 4)
                || matches!(prefix(2), 35 | 51..=55 | 62 | 65)
                || matches!(prefix(4), 2221..=2720 | 6011)
        }
        19 => matches!(prefix(1), 4) || matches!(prefix(2), 62 | 65) || prefix(4) == 6011,
        _ => false,
    };
    network && luhn(digits)
}

/// Whether a value without its spaces is a French NIR with its key.
fn is_nir(id: &str) -> bool {
    if id.len() != 15 || !matches!(id.as_bytes()[0], b'1'..=b'4' | b'7' | b'8') {
        return false;
    }
    // Corsica counts as 19 and 18 (INSEE).
    let number = match id.get(5..7) {
        Some("2A") => id.replacen("2A", "19", 1),
        Some("2B") => id.replacen("2B", "18", 1),
        _ => id.to_string(),
    };
    let month = number.get(3..5).and_then(|m| m.parse::<u32>().ok());
    let read = |part: Option<&str>| part.and_then(|p| p.parse::<u64>().ok());
    match (read(number.get(..13)), read(number.get(13..))) {
        (Some(body), Some(key)) => month.is_some_and(|m| m > 0) && 97 - body % 97 == key,
        _ => false,
    }
}

/// Whether a value follows a form: `9` stands for a digit, `A` for a letter, any other sign for itself.
fn follows(id: &str, form: &str) -> bool {
    id.len() == form.len()
        && id.bytes().zip(form.bytes()).all(|(b, f)| match f {
            b'9' => b.is_ascii_digit(),
            b'A' => b.is_ascii_uppercase(),
            _ => b == f,
        })
}

/// A Spanish DNI (`12345678Z`) or NIE (`X1234567L`), its letter right.
fn is_dni(id: &str) -> bool {
    let number = match id.as_bytes().first() {
        Some(b @ b'X'..=b'Z') if follows(id, &format!("{}9999999A", char::from(*b))) => {
            format!("{}{}", b - b'X', &id[1..8])
        }
        _ if follows(id, "99999999A") => id[..8].to_string(),
        _ => return false,
    };
    let letters = b"TRWAGMYFPDXBNJZSQVHLCKE";
    number
        .parse::<usize>()
        .is_ok_and(|n| letters[n % 23] == id.as_bytes()[8])
}

/// A British national insurance number: `QQ123456C`, its two letters among those given.
fn is_nino(id: &str) -> bool {
    follows(id, "AA999999A")
        && !id[..1].contains(['D', 'F', 'I', 'Q', 'U', 'V'])
        && !id[1..2].contains(['D', 'F', 'I', 'O', 'Q', 'U', 'V'])
        && matches!(id.as_bytes()[8], b'A'..=b'D')
}

fn is_ssn(id: &str) -> bool {
    follows(id, "999-99-9999") && !matches!(&id[..3], "000" | "666") && !id.starts_with('9')
}

/// Whether a value is a national identifier that its own shape tells.
pub(super) fn is_national(value: &str) -> bool {
    let figures = value.bytes().filter(u8::is_ascii_digit).count();
    if !(9..=24).contains(&value.len()) || figures < 6 || !value.is_ascii() {
        return false;
    }
    let id = compact(value);
    is_nir(&id) || is_nino(&id) || is_dni(&id) || follows(&id, "AAAAAA99A99A999A") || is_ssn(&id)
}

fn before_key(text: &str, at: usize) -> bool {
    text[..at].ends_with("PRIVATE KEY")
}

/// What a value is, by its whole shape.
pub(super) fn whole(value: &str) -> Option<Kind> {
    let trimmed = value.trim();
    if trimmed.len() < 7 || trimmed.len() > 1024 {
        return None;
    }
    let grouped = |b: u8| b.is_ascii_digit() || matches!(b, b' ' | b'-');
    if trimmed.len() <= 24 && trimmed.bytes().all(grouped) && is_card(&digits(trimmed)) {
        return Some(Kind::Card);
    }
    if is_national(trimmed) {
        return Some(Kind::National);
    }
    match within(trimmed).as_slice() {
        [(range, kind)] if range.len() == trimmed.len() => Some(*kind),
        _ => None,
    }
}
