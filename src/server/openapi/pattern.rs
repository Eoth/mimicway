//! A short text that a regular expression accepts, for the `pattern` of a schema. The text is built from the parsed
//! expression, then checked by the expression itself: what cannot be built (a look-around, a back-reference, a bound
//! it cannot meet) gives nothing rather than a wrong text.
use regex::Regex;
use regex_syntax::hir::{Class, Hir, HirKind};
use std::collections::HashMap;

const MAX_TEXT: usize = 4096;

/// The expression, unless it takes more than `size` bytes.
pub(in crate::server) fn compiled(pattern: &str, size: usize) -> Option<Regex> {
    regex::RegexBuilder::new(pattern)
        .size_limit(size)
        .dfa_size_limit(size)
        .build()
        .ok()
}

/// A text of `min` to `max` characters made from a pattern, and accepted by `accepts`, which is asked three times at
/// most.
pub(in crate::server) fn matching(
    pattern: &str,
    min: usize,
    max: usize,
    accepts: impl Fn(&str) -> bool,
) -> Option<String> {
    let hir = regex_syntax::Parser::new().parse(pattern).ok()?;
    let mut chars = Chars::new();
    let mut build = |length| {
        let mut out = String::new();
        write(&hir, length, &mut out, &mut chars)?;
        Some(out)
    };
    // The shortest text, then one whose repetitions go on until the length asked, for the whole of it or for what is
    // left once the rest is written.
    let shortest = build(0)?;
    let missing = min.saturating_sub(shortest.chars().count());
    [Some(shortest), build(min), build(missing)]
        .into_iter()
        .flatten()
        .find(|text| {
            let length = text.chars().count();
            (min..=max).contains(&length) && accepts(text)
        })
}

/// How much work it is to follow a pattern: about the states of its engine, a repetition counting for each of its times.
pub(in crate::server) fn weight(pattern: &str) -> usize {
    fn of(hir: &Hir) -> usize {
        match hir.kind() {
            HirKind::Empty | HirKind::Look(_) => 1,
            HirKind::Literal(literal) => literal.0.len(),
            HirKind::Class(Class::Unicode(class)) => 1 + class.ranges().len() / 8,
            HirKind::Class(Class::Bytes(_)) => 1,
            HirKind::Capture(capture) => 1 + of(&capture.sub),
            HirKind::Concat(parts) | HirKind::Alternation(parts) => parts
                .iter()
                .fold(1, |sum: usize, part| sum.saturating_add(of(part))),
            HirKind::Repetition(repetition) => {
                let times = repetition.max.unwrap_or(repetition.min).max(1);
                of(&repetition.sub).saturating_mul(times as usize)
            }
        }
    }
    let read = regex_syntax::Parser::new().parse(pattern);
    read.map_or(usize::MAX, |hir| of(&hir))
}

/// The character written for each class, found once: a long text repeats it thousands of times.
type Chars = HashMap<*const Class, Option<char>>;

/// A letter or a digit where the class has one: it reads better than its first character, often a control one.
fn char_of(class: &Class) -> Option<char> {
    let mut readable = ('a'..='z')
        .chain('0'..='9')
        .chain('A'..='Z')
        .chain(' '..='~');
    match class {
        Class::Unicode(class) => {
            let ranges = class.ranges();
            let accepts = |c: &char| {
                let after = ranges.partition_point(|range| range.start() <= *c);
                after > 0 && ranges[after - 1].end() >= *c
            };
            readable
                .find(accepts)
                .or_else(|| ranges.first().map(|range| range.start()))
        }
        Class::Bytes(class) => readable.find(|&c| {
            let mut ranges = class.ranges().iter();
            ranges.any(|range| (range.start()..=range.end()).contains(&(c as u8)))
        }),
    }
}

fn write(hir: &Hir, length: usize, out: &mut String, chars: &mut Chars) -> Option<()> {
    if out.len() > MAX_TEXT {
        return None;
    }
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => {}
        HirKind::Literal(literal) => out.push_str(std::str::from_utf8(&literal.0).ok()?),
        HirKind::Class(class) => out.push((*chars.entry(class).or_insert_with(|| char_of(class)))?),
        HirKind::Capture(capture) => write(&capture.sub, length, out, chars)?,
        HirKind::Concat(parts) => {
            for part in parts {
                write(part, length, out, chars)?;
            }
        }
        HirKind::Alternation(branches) => write(branches.first()?, length, out, chars)?,
        HirKind::Repetition(repetition) => {
            let mut times = 0;
            while times < repetition.min
                || (out.len() < length && repetition.max.is_none_or(|max| times < max))
            {
                let before = out.len();
                write(&repetition.sub, length, out, chars)?;
                times += 1;
                // Nothing written: a million times nothing is still nothing.
                if out.len() == before {
                    break;
                }
            }
        }
    }
    Some(())
}
