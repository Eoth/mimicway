//! A short text that a regular expression accepts, for the `pattern` of a schema. The text is built from the parsed
//! expression, then checked by the expression itself: what cannot be built (a look-around, a back-reference, a bound
//! it cannot meet) gives nothing rather than a wrong text.
use regex::Regex;
use regex_syntax::hir::{Hir, HirKind};

const MAX_TEXT: usize = 4096;

/// The expression, unless it takes more than `size` bytes.
pub(super) fn compiled(pattern: &str, size: usize) -> Option<Regex> {
    regex::RegexBuilder::new(pattern)
        .size_limit(size)
        .dfa_size_limit(size)
        .build()
        .ok()
}

/// A text of `min` to `max` characters made from a pattern, and accepted by all of `accepted`.
pub(super) fn matching(
    pattern: &str,
    accepted: &[Regex],
    min: usize,
    max: usize,
) -> Option<String> {
    let hir = regex_syntax::Parser::new().parse(pattern).ok()?;
    // The shortest text, then one whose repetitions go on until the length asked, for the whole of it or for what is
    // left once the rest is written.
    let shortest = build(&hir, 0)?;
    let missing = min.saturating_sub(shortest.chars().count());
    [Some(shortest), build(&hir, min), build(&hir, missing)]
        .into_iter()
        .flatten()
        .find(|text| {
            let length = text.chars().count();
            (min..=max).contains(&length) && accepted.iter().all(|regex| regex.is_match(text))
        })
}

fn build(hir: &Hir, length: usize) -> Option<String> {
    let mut out = String::new();
    write(hir, length, &mut out)?;
    Some(out)
}

fn write(hir: &Hir, length: usize, out: &mut String) -> Option<()> {
    if out.len() > MAX_TEXT {
        return None;
    }
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => {}
        HirKind::Literal(literal) => out.push_str(std::str::from_utf8(&literal.0).ok()?),
        HirKind::Class(class) => {
            let accepts = |c: char| match class {
                regex_syntax::hir::Class::Unicode(class) => class
                    .ranges()
                    .iter()
                    .any(|range| (range.start()..=range.end()).contains(&c)),
                regex_syntax::hir::Class::Bytes(class) => {
                    c.is_ascii()
                        && class
                            .ranges()
                            .iter()
                            .any(|range| (range.start()..=range.end()).contains(&(c as u8)))
                }
            };
            // A letter or a digit reads better than the first character of the class, often a control character.
            let readable = ('a'..='z')
                .chain('0'..='9')
                .chain('A'..='Z')
                .chain(' '..='~')
                .find(|&c| accepts(c));
            let first = || match class {
                regex_syntax::hir::Class::Unicode(class) => {
                    class.ranges().first().map(|r| r.start())
                }
                regex_syntax::hir::Class::Bytes(_) => None,
            };
            out.push(readable.or_else(first)?);
        }
        HirKind::Capture(capture) => write(&capture.sub, length, out)?,
        HirKind::Concat(parts) => {
            for part in parts {
                write(part, length, out)?;
            }
        }
        HirKind::Alternation(branches) => write(branches.first()?, length, out)?,
        HirKind::Repetition(repetition) => {
            let mut times = 0;
            while times < repetition.min
                || (out.len() < length && repetition.max.is_none_or(|max| times < max))
            {
                let before = out.len();
                write(&repetition.sub, length, out)?;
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
