//! The lines that differ between two texts, as `diff -u` writes them (`@@ -3,4 +3,5 @@`, then the lines marked ` `, `-`
//! and `+`), which a patch tool applies. Not the smallest difference: the lines that each text holds once are paired
//! first, in their longest common order, and what stands between two pairs is replaced whole, but for the lines its two
//! sides start and end with. The cost grows as the lines do, whatever they are, and the name of a rule, which a service
//! holds once, keeps its rule in place.
use std::collections::HashMap;
use std::ops::Range;

/// The lines shown around a difference.
const CONTEXT: usize = 3;

/// A run of lines replaced: which ones, by which ones. One of the two may be empty, never both.
#[derive(Debug, Clone, PartialEq)]
struct Replaced {
    old: Range<usize>,
    new: Range<usize>,
}

/// What a cut text is missing.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Written {
    pub text: String,
    /// The end is not there: it did not hold in what was given for it.
    pub cut: bool,
}

/// The difference, which takes at most `*room` bytes once in a JSON string; what it takes leaves the room.
pub(super) fn difference(old: &str, new: &str, room: &mut usize) -> Written {
    let (old, new): (Vec<&str>, Vec<&str>) = (lines(old), lines(new));
    let mut written = Written::default();
    let replaced = replacements(&old, &new);
    let mut from = 0;
    while from < replaced.len() {
        // Two differences whose contexts touch are one hunk.
        let mut to = from + 1;
        while to < replaced.len()
            && replaced[to].old.start - replaced[to - 1].old.end <= 2 * CONTEXT
        {
            to += 1;
        }
        if !hunk(&old, &new, &replaced[from..to], room, &mut written) {
            written.cut = true;
            return written;
        }
        from = to;
    }
    written
}

/// Writes one hunk, or the first lines of it, those that hold in the room: `false` when some do not.
fn hunk(
    old: &[&str],
    new: &[&str],
    replaced: &[Replaced],
    room: &mut usize,
    written: &mut Written,
) -> bool {
    let (first, last) = (&replaced[0], &replaced[replaced.len() - 1]);
    let before = first.old.start.min(CONTEXT);
    let after = (old.len() - last.old.end).min(CONTEXT);
    let old_lines = first.old.start - before..last.old.end + after;
    let new_lines = first.new.start - before..last.new.end + after;
    let mut text = format!("@@ -{} +{} @@\n", place(&old_lines), place(&new_lines));
    let head = text.len();
    let (mut left, mut holds) = match room.checked_sub(text.len() + 1) {
        Some(left) => (left, true),
        None => (*room, false),
    };
    let mut line = |mark: char, line: &str| {
        // Its mark, and its break written as two characters, as the quotes and the backslashes are.
        let length = 3 + line.len() + line.matches(['"', '\\']).count();
        holds = holds && length <= left;
        if holds {
            left -= length;
            text.push(mark);
            text.push_str(line);
            text.push('\n');
        }
    };
    let mut at = old_lines.start;
    for one in replaced {
        old[at..one.old.start].iter().for_each(|l| line(' ', l));
        old[one.old.clone()].iter().for_each(|l| line('-', l));
        new[one.new.clone()].iter().for_each(|l| line('+', l));
        at = one.old.end;
    }
    old[at..old_lines.end].iter().for_each(|l| line(' ', l));
    if text.len() > head {
        written.text.push_str(&text);
        *room = left;
    }
    holds
}

/// `start,length`, the first line being 1; the line before when there is none.
fn place(lines: &Range<usize>) -> String {
    let start = lines.start + usize::from(!lines.is_empty());
    format!("{start},{}", lines.len())
}

/// The lines, without their breaks. Both texts end with one: they are YAML written here.
fn lines(text: &str) -> Vec<&str> {
    text.split_terminator('\n').collect()
}

/// What to replace in `old` to have `new`, in order.
fn replacements(old: &[&str], new: &[&str]) -> Vec<Replaced> {
    let mut all = Vec::new();
    let (mut old_at, mut new_at) = (0, 0);
    let end = [(old.len(), new.len())];
    for (old_to, new_to) in anchors(old, new).into_iter().chain(end) {
        let (was, is) = (&old[old_at..old_to], &new[new_at..new_to]);
        let same = |(a, b): &(&&str, &&str)| a == b;
        let head = was.iter().zip(is).take_while(same).count();
        let (was_left, is_left) = (was[head..].iter().rev(), is[head..].iter().rev());
        let tail = was_left.zip(is_left).take_while(same).count();
        let one = Replaced {
            old: old_at + head..old_to - tail,
            new: new_at + head..new_to - tail,
        };
        if !(one.old.is_empty() && one.new.is_empty()) {
            all.push(one);
        }
        // The anchor itself is the same on both sides, and may start the next run as well as any line.
        (old_at, new_at) = (old_to, new_to);
    }
    all
}

/// The lines that each side holds once, paired, in the longest order they share.
fn anchors(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    /// Where each line is, `None` for one that is there several times.
    fn once<'a>(lines: &[&'a str]) -> HashMap<&'a str, Option<usize>> {
        let mut places = HashMap::with_capacity(lines.len());
        for (at, line) in lines.iter().enumerate() {
            places
                .entry(*line)
                .and_modify(|place| *place = None)
                .or_insert(Some(at));
        }
        places
    }
    let in_new = once(new);
    let mut pairs: Vec<(usize, usize)> = once(old)
        .into_iter()
        .filter_map(|(line, place)| Some((place?, (*in_new.get(line)?)?)))
        .collect();
    pairs.sort_unstable();
    longest_rising(&pairs)
}

/// The longest run of pairs, sorted by their first place, whose second places rise too.
fn longest_rising(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // For each length, the pair that ends such a run at the lowest place; and for each pair, the one before it.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(pairs.len());
    for (at, (_, place)) in pairs.iter().enumerate() {
        let length = ends.partition_point(|end| pairs[*end].1 < *place);
        before.push(length.checked_sub(1).map(|shorter| ends[shorter]));
        match ends.get_mut(length) {
            Some(end) => *end = at,
            None => ends.push(at),
        }
    }
    let mut run: Vec<(usize, usize)> =
        std::iter::successors(ends.last().copied(), |at| before[*at])
            .map(|at| pairs[at])
            .collect();
    run.reverse();
    run
}

#[cfg(test)]
mod tests;
