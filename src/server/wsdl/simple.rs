//! A value for a simple type of XML Schema: a value of its list, else one made for its base, checked against each of
//! its facets before it is written.
//!
//! What it does not see: `ENTITY` and `NOTATION` have no value here; the facets of dates and durations are met by
//! trying the bounds themselves, without comparing two dates.
use super::xml::Element;
use crate::server::openapi::document::Looks;
use crate::server::openapi::pattern;
use crate::server::openapi::sample::{of_name, sets_flags};
use regex::Regex;
use std::collections::HashMap;

const MAX_PATTERN: usize = 1000;
const PATTERN_SIZE: usize = 1 << 18;
const MAX_TEXT: usize = 10_000;

/// A simple type, from its base to what narrows it.
#[derive(Debug, Clone)]
pub(super) struct Simple<'a> {
    pub(super) kind: Kind<'a>,
    /// One per restriction, the base's first.
    pub(super) steps: Vec<Facets<'a>>,
}

#[derive(Debug, Clone)]
pub(super) enum Kind<'a> {
    /// A type of XML Schema itself, by its name.
    Builtin(&'a str),
    List(Box<Simple<'a>>),
}

#[derive(Debug, Clone, Default)]
pub(super) struct Facets<'a> {
    /// The restriction they are written in, with its schema: it says the whole type, down to its base.
    pub(super) from: Option<(usize, *const Element)>,
    pub(super) values: Vec<&'a str>,
    /// Those of one restriction are alternatives.
    pub(super) patterns: Vec<&'a str>,
    pub(super) min: Option<Bound<'a>>,
    pub(super) max: Option<Bound<'a>>,
    pub(super) min_length: Option<usize>,
    pub(super) max_length: Option<usize>,
    pub(super) total_digits: Option<usize>,
    pub(super) fraction_digits: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Bound<'a> {
    pub(super) text: &'a str,
    pub(super) exclusive: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    /// Written as it is.
    Text(String),
    /// Fake data, or the time of the answer.
    Template(String),
}

/// The patterns compiled so far; none for one that cannot be.
pub(super) type Patterns<'a> = HashMap<&'a str, Option<Pattern>>;

pub(super) struct Pattern {
    /// As this engine reads it.
    read: String,
    regex: Regex,
    weight: usize,
}

/// What making a value reads and pays.
#[derive(Clone, Copy)]
pub(super) struct Means<'a, 'b> {
    pub(super) patterns: &'b Patterns<'a>,
    pub(super) looks: &'b Looks,
}

/// How the texts of a builtin type are made and measured.
#[derive(Clone, Copy, PartialEq)]
enum Family {
    Text,
    /// Without a space: `NCName` and its like.
    Word,
    Integer(i128, i128),
    Decimal,
    Float,
    Hex,
    Base64,
    /// One of a few texts: dates, booleans, durations.
    Fixed(&'static [&'static str]),
}

fn family(builtin: &str) -> Option<Family> {
    const MOST: i128 = 10_i128.pow(30);
    Some(match builtin {
        "string" | "normalizedString" | "token" | "anySimpleType" | "anyAtomicType" => Family::Text,
        "Name" | "NCName" | "NMTOKEN" | "NMTOKENS" | "ID" | "anyURI" => Family::Word,
        "language" => Family::Fixed(&["en", "fr"]),
        "integer" => Family::Integer(-MOST, MOST),
        "long" => Family::Integer(i64::MIN as i128, i64::MAX as i128),
        "int" => Family::Integer(i32::MIN as i128, i32::MAX as i128),
        "short" => Family::Integer(i16::MIN as i128, i16::MAX as i128),
        "byte" => Family::Integer(i8::MIN as i128, i8::MAX as i128),
        "nonNegativeInteger" => Family::Integer(0, MOST),
        "positiveInteger" => Family::Integer(1, MOST),
        "nonPositiveInteger" => Family::Integer(-MOST, 0),
        "negativeInteger" => Family::Integer(-MOST, -1),
        "unsignedLong" => Family::Integer(0, u64::MAX as i128),
        "unsignedInt" => Family::Integer(0, u32::MAX as i128),
        "unsignedShort" => Family::Integer(0, u16::MAX as i128),
        "unsignedByte" => Family::Integer(0, u8::MAX as i128),
        "decimal" => Family::Decimal,
        "float" | "double" => Family::Float,
        "hexBinary" => Family::Hex,
        "base64Binary" => Family::Base64,
        "boolean" => Family::Fixed(&["true", "false", "1", "0"]),
        "date" => Family::Fixed(&["2026-01-01", "2026-01-01Z", "2026-01-01+01:00"]),
        "dateTime" | "dateTimeStamp" => Family::Fixed(&[
            "2026-01-01T00:00:00Z",
            "2026-01-01T00:00:00",
            "2026-01-01T00:00:00.000Z",
            "2026-01-01T00:00:00.000",
            "2026-01-01T00:00:00+01:00",
            "2026-01-01T00:00:00.000+01:00",
        ]),
        "time" => Family::Fixed(&["12:00:00", "12:00:00Z", "12:00:00.000", "12:00:00.000Z"]),
        "duration" | "dayTimeDuration" => Family::Fixed(&["P1D", "PT1H"]),
        "yearMonthDuration" => Family::Fixed(&["P1M"]),
        "gYear" => Family::Fixed(&["2026"]),
        "gYearMonth" => Family::Fixed(&["2026-01"]),
        "gMonth" => Family::Fixed(&["--01"]),
        "gDay" => Family::Fixed(&["---01"]),
        "gMonthDay" => Family::Fixed(&["--01-01"]),
        // `soap` is declared on every envelope.
        "QName" => Family::Fixed(&["soap:Envelope"]),
        _ => return None,
    })
}

pub(super) fn is_builtin(name: &str) -> bool {
    family(name).is_some()
        || matches!(
            name,
            "IDREF" | "IDREFS" | "ENTITY" | "ENTITIES" | "NOTATION"
        )
}

/// Whether a value can be made for a type of XML Schema.
pub(super) fn has_values(name: &str) -> bool {
    family(name).is_some()
}

impl<'a> Simple<'a> {
    pub(super) fn builtin(name: &'a str) -> Self {
        Self {
            kind: Kind::Builtin(name),
            steps: Vec::new(),
        }
    }

    /// Whether it is `builtin`, narrowed or not.
    pub(super) fn comes_from(&self, builtin: &str) -> bool {
        matches!(self.kind, Kind::Builtin(name) if name == builtin)
    }

    pub(super) fn patterns(&self) -> impl Iterator<Item = &'a str> {
        let inside: Box<dyn Iterator<Item = &'a str>> = match &self.kind {
            Kind::List(item) => Box::new(item.patterns()),
            Kind::Builtin(_) => Box::new(std::iter::empty()),
        };
        self.steps
            .iter()
            .flat_map(|step| step.patterns.iter().copied())
            .chain(inside)
            .collect::<Vec<_>>()
            .into_iter()
    }

    /// A value, for the element or the attribute `name`; none when no text could be made for all that is asked.
    pub(super) fn value(&self, name: &str, means: Means<'a, '_>) -> Option<Value> {
        let family = match &self.kind {
            Kind::List(item) => return self.list(item, means),
            Kind::Builtin(builtin) => family(builtin)?,
        };
        if self.is_free()
            && let Kind::Builtin(builtin) = self.kind
        {
            match builtin {
                "dateTime" | "dateTimeStamp" => return Some(Value::Template("{{now_iso}}".into())),
                "date" => return Some(Value::Template("{{now_iso | first(10)}}".into())),
                "anyURI" => return Some(Value::Text("https://example.com/".into())),
                "string" | "normalizedString" | "token" => {
                    if let Some(kind) = of_name(name) {
                        return Some(Value::Template(format!("{{{{fake.{kind}}}}}")));
                    }
                }
                _ => {}
            }
        }
        if let Some(at) = self.steps.iter().rposition(|s| !s.values.is_empty()) {
            let step = &self.steps[at];
            let spaces = family == Family::Text;
            // The prefix of a name in a list is one of the schema, which the envelope does not declare.
            if self.comes_from("QName") {
                return None;
            }
            return step
                .values
                .iter()
                .map(|value| if spaces { value } else { value.trim() })
                // Not whether it is of the type: a list may be of any type of a `union`, of which one is kept here.
                .find(|value| {
                    let mut steps = self.steps.iter().enumerate();
                    self.measures(value, family, means.looks)
                        && steps.all(|(n, s)| {
                            (n == at || s.lists(value, family, means.looks))
                                && s.accept(value, family, means)
                        })
                })
                .map(|value| Value::Text(value.to_string()));
        }
        self.candidates(family, means)
            .into_iter()
            .find(|value| self.accepts(value, family, means))
            .map(Value::Text)
    }

    /// A list of the fewest items its length allows, one at least.
    fn list(&self, item: &Simple<'a>, means: Means<'a, '_>) -> Option<Value> {
        if let Some(step) = self.steps.iter().rev().find(|s| !s.values.is_empty()) {
            let value = step.values.first()?;
            return Some(Value::Text(value.trim().to_string()));
        }
        let (min, max) = self.lengths();
        let count = min.max(1).min(max);
        if count > MAX_TEXT / 10 || self.steps.iter().any(|s| !s.patterns.is_empty()) {
            return None;
        }
        // Without the name of the field: fake data may hold spaces, which would make several items of one.
        let item = item.value("", means)?;
        let (Value::Text(text) | Value::Template(text)) = &item;
        if text.len() * count > MAX_TEXT {
            return None;
        }
        let all = vec![text.as_str(); count].join(" ");
        Some(match &item {
            Value::Text(text) if text.contains(char::is_whitespace) => return None,
            Value::Text(_) => Value::Text(all),
            Value::Template(_) => Value::Template(all),
        })
    }

    /// Whether nothing narrows the type it comes from.
    pub(super) fn is_free(&self) -> bool {
        self.steps.iter().all(Facets::is_empty)
    }

    fn bounds(&self) -> impl Iterator<Item = Bound<'a>> {
        let steps = self.steps.iter();
        steps.flat_map(|step| [step.min, step.max]).flatten()
    }

    fn lengths(&self) -> (usize, usize) {
        let min = self.steps.iter().filter_map(|s| s.min_length).max();
        let max = self.steps.iter().filter_map(|s| s.max_length).min();
        (min.unwrap_or(0), max.unwrap_or(usize::MAX))
    }

    /// Texts to try, those that read best first.
    fn candidates(&self, family: Family, means: Means<'a, '_>) -> Vec<String> {
        let (min, max) = self.lengths();
        if min > MAX_TEXT {
            return Vec::new();
        }
        let mut found: Vec<String> = Vec::new();
        // A long number is read again for each text made near it.
        let written = |bound: Bound| 20 + bound.text.len();
        if !means
            .looks
            .pay(1 + min / 16 + self.bounds().map(written).sum::<usize>())
        {
            return found;
        }
        let bounds = || self.bounds();
        match family {
            Family::Text | Family::Word => {
                let mut text = "string".repeat(min.div_ceil(6).max(1));
                // Cut where the length ends: a whole word when it fits.
                text.truncate(if min > 6 { min } else { max.min(6) });
                found.push(text);
            }
            Family::Integer(low, high) => {
                let near = bounds().filter_map(|bound| whole(bound.text));
                let near = near.flat_map(|n| [n, n + 1, n - 1]);
                let all = [1, 0].into_iter().chain(near).chain([high, low]);
                found.extend(all.map(|n| n.to_string()));
            }
            Family::Decimal | Family::Float => {
                found.extend(["1", "0", "-1", "0.5"].map(String::from));
                for bound in bounds() {
                    found.push(bound.text.trim().to_string());
                    if let Some(n) = decimal(bound.text) {
                        // The round numbers on each side of it, then the closest one there is.
                        for step in [SCALE, SCALE / 10, SCALE / 100, SCALE / 1000, 1] {
                            let below = n.div_euclid(step) * step;
                            let near = [below + step, below, below - step];
                            found.extend(near.map(decimal_text));
                        }
                    }
                }
                // Between two bounds that exclude themselves.
                let ends: Vec<i128> = bounds().filter_map(|bound| decimal(bound.text)).collect();
                if let [a, b] = ends[..] {
                    found.push(decimal_text((a + b) / 2));
                }
            }
            Family::Hex => {
                found.push("00".repeat(if min > 0 { min } else { max.min(4) }));
            }
            Family::Base64 => {
                let bytes = if min > 0 { min } else { max.min(3) };
                let end = ["", "AA==", "AAA="][bytes % 3];
                found.push(format!("{}{end}", "AAAA".repeat(bytes / 3)));
            }
            Family::Fixed(texts) => {
                found.extend(texts.iter().map(|text| text.to_string()));
                found.extend(
                    bounds()
                        .filter(|bound| !bound.exclusive)
                        .map(|bound| bound.text.trim().to_string()),
                );
            }
        }
        if matches!(
            family,
            Family::Text | Family::Word | Family::Integer(..) | Family::Decimal | Family::Float
        ) {
            // The narrowest restriction first: a text made for it is likely one its base takes.
            for pattern in self.steps.iter().rev().flat_map(|step| &step.patterns) {
                if let Some(Some(known)) = means.patterns.get(pattern) {
                    let accepts = |text: &str| known.accepts(text, means.looks);
                    found.extend(pattern::matching(&known.read, min, max, accepts));
                }
            }
        }
        found
    }

    /// Whether a text has the length asked: counted in bytes for binary data, and only where a length means something.
    fn measures(&self, text: &str, family: Family, looks: &Looks) -> bool {
        if !looks.pay(1 + text.len() / 16) {
            return false;
        }
        let length = match family {
            Family::Text | Family::Word => text.chars().count(),
            Family::Hex => text.len() / 2,
            Family::Base64 => {
                let padding = text.bytes().rev().take_while(|b| *b == b'=').count();
                (text.len() / 4 * 3).saturating_sub(padding)
            }
            _ => return true,
        };
        let (min, max) = self.lengths();
        (min..=max).contains(&length)
    }

    fn accepts(&self, text: &str, family: Family, means: Means<'a, '_>) -> bool {
        let of_type = match (family, &self.kind) {
            (Family::Text, Kind::Builtin("token")) => {
                text.trim() == text && !text.contains("  ") && !text.contains(['\t', '\n', '\r'])
            }
            (Family::Text, Kind::Builtin("normalizedString")) => !text.contains(['\t', '\n', '\r']),
            (Family::Word, Kind::Builtin("anyURI")) => text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/:.-_~".contains(&b)),
            (Family::Word, Kind::Builtin("NMTOKEN" | "NMTOKENS")) => {
                super::xml::is_name(&format!("a{text}")) && !text.is_empty()
            }
            (Family::Word, _) => super::xml::is_name(text),
            (Family::Integer(low, high), _) => {
                whole(text).is_some_and(|n| (low..=high).contains(&n))
            }
            (Family::Decimal | Family::Float, _) => decimal(text).is_some(),
            _ => true,
        };
        of_type
            && self.measures(text, family, means.looks)
            && self.steps.iter().all(|step| {
                step.lists(text, family, means.looks) && step.accept(text, family, means)
            })
    }
}

impl<'a> Facets<'a> {
    fn is_empty(&self) -> bool {
        self.values.is_empty()
            && self.patterns.is_empty()
            && self.min.is_none()
            && self.max.is_none()
            && self.min_length.is_none()
            && self.max_length.is_none()
            && self.total_digits.is_none()
            && self.fraction_digits.is_none()
    }

    /// Whether a text is one of its values, when it lists some.
    fn lists(&self, text: &str, family: Family, looks: &Looks) -> bool {
        let spaces = family == Family::Text;
        let mut values = self.values.iter();
        self.values.is_empty()
            || values.any(|value| {
                looks.pay(1 + value.len() / 16)
                    && (*value == text || (!spaces && value.trim() == text))
            })
    }

    /// Whether a text meets every other facet.
    fn accept(&self, text: &str, family: Family, means: Means<'a, '_>) -> bool {
        let ends = [self.min, self.max].into_iter().flatten();
        let numbers = text.len() + ends.map(|end| end.text.len()).sum::<usize>();
        if !means.looks.pay(1 + numbers / 16) {
            return false;
        }
        let matched = self.patterns.is_empty()
            || self.patterns.iter().any(|pattern| {
                let known = means.patterns.get(pattern).and_then(Option::as_ref);
                known.is_some_and(|known| known.accepts(text, means.looks))
            });
        matched && self.accepts_digits(text, family) && self.accepts_bounds(text, family)
    }

    fn accepts_digits(&self, text: &str, family: Family) -> bool {
        if !matches!(family, Family::Integer(..) | Family::Decimal) {
            return true;
        }
        let digits = text.trim_start_matches(['-', '+']);
        let (before, after) = digits.split_once('.').unwrap_or((digits, ""));
        let (before, after) = (
            before.trim_start_matches('0').len(),
            after.trim_end_matches('0').len(),
        );
        self.total_digits.is_none_or(|most| before + after <= most)
            && self.fraction_digits.is_none_or(|most| after <= most)
    }

    fn accepts_bounds(&self, text: &str, family: Family) -> bool {
        if matches!(family, Family::Fixed(_)) {
            // Two dates are not compared: only a bound itself is known to be within the bounds.
            let bounds = [self.min, self.max];
            let mut known = bounds.iter().flatten().peekable();
            return known.peek().is_none()
                || known.any(|bound| !bound.exclusive && bound.text.trim() == text);
        }
        let Some(n) = decimal(text) else {
            return self.min.is_none() && self.max.is_none();
        };
        let beyond = |bound: Option<Bound>, lower: bool| {
            bound.is_some_and(|bound| match decimal(bound.text) {
                Some(end) if lower => n < end || (bound.exclusive && n == end),
                Some(end) => n > end || (bound.exclusive && n == end),
                None => !unbounded(bound.text),
            })
        };
        !beyond(self.min, true) && !beyond(self.max, false)
    }
}

fn unbounded(text: &str) -> bool {
    matches!(text.trim(), "INF" | "-INF" | "+INF")
}

fn whole(text: &str) -> Option<i128> {
    let n: i128 = text.trim().parse().ok()?;
    (n.unsigned_abs() < 1 << 120).then_some(n)
}

/// A decimal as a whole number of `1 / SCALE`: `0.1` is exact.
const SCALE: i128 = 1_000_000_000;

fn decimal(text: &str) -> Option<i128> {
    let text = text.trim();
    if let Some((digits, power)) = text.split_once(['e', 'E']) {
        let power: i32 = power.parse().ok()?;
        let mut n = decimal(digits)?;
        for _ in 0..power.unsigned_abs().min(80) {
            n = if power > 0 {
                // A bound this far bounds nothing that is tried here.
                n.checked_mul(10)
                    .unwrap_or(if n > 0 { i128::MAX / 4 } else { i128::MIN / 4 })
            } else {
                n / 10
            };
        }
        return Some(n.clamp(i128::MIN / 4, i128::MAX / 4));
    }
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let (before, after) = digits.split_once('.').unwrap_or((digits, ""));
    let figures = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if (before.is_empty() && after.is_empty()) || !figures(before) || !figures(after) {
        return None;
    }
    let after = after.trim_end_matches('0');
    let before = before.trim_start_matches('0');
    if after.len() > 9 || before.len() > 28 {
        return None;
    }
    let part = |part: &str| {
        if part.is_empty() {
            Some(0)
        } else {
            part.parse::<i128>().ok()
        }
    };
    let fraction = part(after)? * 10_i128.pow(9 - after.len() as u32);
    Some(sign * (part(before)? * SCALE + fraction))
}

fn decimal_text(n: i128) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let (whole, part) = (
        n.unsigned_abs() / SCALE as u128,
        n.unsigned_abs() % SCALE as u128,
    );
    let text = format!("{sign}{whole}.{part:09}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A pattern of XML Schema as this engine reads it: it accepts whole texts, and has classes for the names of XML.
/// `^` and `$` are plain characters there, which authors write as they do elsewhere: they are read as meant
/// (`has_anchors`).
fn translated(pattern: &str) -> Option<String> {
    if pattern.len() > MAX_PATTERN || sets_flags(pattern) {
        return None;
    }
    let mut out = String::from("^(?:");
    let mut inside_class = false;
    let mut before = ' ';
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                match chars.next()? {
                    'i' => out.push_str("[A-Za-z_:]"),
                    'c' => out.push_str("[A-Za-z0-9._:-]"),
                    other => out.extend(['\\', other]),
                }
                before = ' ';
                continue;
            }
            // A class taken out of another (`[a-z-[aeiou]]`), and what this engine alone reads as an operation.
            '[' if inside_class => return None,
            '&' | '-' | '~' if inside_class && before == c => return None,
            '[' => inside_class = true,
            ']' => inside_class = false,
            _ => {}
        }
        out.push(c);
        before = c;
    }
    out.push_str(")$");
    Some(out)
}

/// Whether a pattern holds `^` or `$` where only a plain character may be meant by a schema.
pub(super) fn has_anchors(pattern: &str) -> bool {
    let mut chars = pattern.chars();
    let mut inside_class = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => drop(chars.next()),
            '[' => inside_class = true,
            ']' => inside_class = false,
            '^' | '$' if !inside_class => return true,
            _ => {}
        }
    }
    false
}

pub(super) fn compile(pattern: &str) -> Option<Pattern> {
    let read = translated(pattern)?;
    Some(Pattern {
        regex: pattern::compiled(&read, PATTERN_SIZE)?,
        weight: pattern::weight(&read),
        read,
    })
}

impl Pattern {
    /// Pays for each character of the text, in each state it may leave the engine in.
    fn accepts(&self, text: &str, looks: &Looks) -> bool {
        looks.pay(1 + text.len().saturating_mul(self.weight) / 16) && self.regex.is_match(text)
    }
}
