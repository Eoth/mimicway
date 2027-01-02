//! The judge is `git apply`, strict about the places, the counts and the context of every hunk: it makes the new text
//! from the old one and the difference, for drawn texts, all in one patch. Not seen by it: whether a difference could be
//! shorter, which the named cases look at.
use super::*;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;
use std::fmt::Write as _;

/// So many lines left out at a place, and those put there.
type Edit = (usize, usize, Vec<u8>);

/// Texts of few different lines, so that many are there several times, and the second made from the first.
fn two_texts() -> impl Strategy<Value = (Vec<u8>, Vec<Edit>)> {
    let some = |most: usize| prop::collection::vec(0u8..30, 0..most);
    let edits = prop::collection::vec((0usize..60, 0usize..6, some(6)), 0..4);
    (some(60), edits)
}

fn text(lines: &[u8]) -> String {
    let words = ["", "- name: ", "  \"quoted\" \\ ", "é "];
    let line = |n: &u8| format!("{}{}\n", words[*n as usize % 4], *n as usize / 4);
    lines.iter().map(line).collect()
}

fn whole(old: &str, new: &str) -> String {
    let mut room = usize::MAX;
    let written = difference(old, new, &mut room);
    assert!(!written.cut);
    written.text
}

#[test]
fn a_patch_tool_makes_the_new_text_from_the_old_one() {
    let mut runner = TestRunner::new(crate::test_seed::config(1, 0xa0d17));
    let dir = crate::server::test_support::temp_data_dir("audit-lines");
    let (mut patch, mut wanted) = (String::new(), Vec::new());
    for n in 0..600 {
        let (old, edits) = two_texts().new_tree(&mut runner).unwrap().current();
        let mut new = old.clone();
        for (at, gone, put) in edits {
            let at = at.min(new.len());
            let to = (at + gone).min(new.len());
            new.splice(at..to, put);
        }
        let (old, new) = (text(&old), text(&new));
        let difference = whole(&old, &new);
        if old == new {
            assert_eq!(difference, "");
            continue;
        }
        let name = |side: &str, text: &str| match text.is_empty() {
            true => "/dev/null".to_string(),
            false => format!("{side}/{n}"),
        };
        if !old.is_empty() {
            std::fs::write(dir.join(n.to_string()), &old).unwrap();
        }
        let (a, b) = (name("a", &old), name("b", &new));
        write!(patch, "--- {a}\n+++ {b}\n{difference}").unwrap();
        wanted.push((n, new));
    }
    assert!(wanted.len() > 400, "{}", wanted.len());
    std::fs::write(dir.join("patch"), patch).unwrap();
    let applied = std::process::Command::new("git")
        .args(["apply", "--whitespace=nowarn", "patch"])
        .current_dir(&dir)
        .env("GIT_CEILING_DIRECTORIES", &dir)
        .output()
        .expect("git");
    let said = String::from_utf8_lossy(&applied.stderr);
    assert!(applied.status.success(), "{said}");
    for (n, new) in wanted {
        let made = std::fs::read_to_string(dir.join(n.to_string())).unwrap_or_default();
        assert_eq!(made, new, "text {n}");
    }
}

#[test]
fn two_rules_changed_far_apart_are_two_hunks_and_the_rules_between_are_not_told() {
    let rules = |statuses: [u16; 6]| -> String {
        let rule = |(n, status)| {
            format!(
                "- name: rule {n}\n  method: GET\n  response:\n    status: {status}\n    body: []\n"
            )
        };
        statuses.into_iter().enumerate().map(rule).collect()
    };
    let old = rules([200; 6]);
    let new = rules([500, 200, 200, 200, 200, 404]);
    assert_eq!(
        whole(&old, &new),
        "@@ -1,7 +1,7 @@\n - name: rule 0\n   method: GET\n   response:\n-    status: 200\n+    status: 500\n     \
         body: []\n - name: rule 1\n   method: GET\n@@ -26,5 +26,5 @@\n - name: rule 5\n   method: GET\n   response:\n\
         -    status: 200\n+    status: 404\n     body: []\n"
    );
}

#[test]
fn a_rule_moved_is_told_as_one_rule() {
    let rule = |n: u8| {
        format!(
            "- name: rule {n}\n  method: GET\n  status: {}\n",
            200 + n as u16
        )
    };
    let order = |all: [u8; 4]| all.map(rule).concat();
    let told = whole(&order([0, 1, 2, 3]), &order([1, 2, 3, 0]));
    let marked = |mark: char| told.lines().filter(|l| l.starts_with(mark)).count();
    assert_eq!((marked('-'), marked('+')), (3, 3), "{told}");
}

#[test]
fn the_room_is_what_the_text_takes_in_json_and_the_lines_that_do_not_hold_are_left_out() {
    let old: String = (0..40).map(|n| format!("line {n} \"\\\n")).collect();
    let new = old
        .replace("line 2 ", "two ")
        .replace("line 30 ", "thirty ");
    let told = whole(&old, &new);
    let in_json = serde_json::to_string(&told).unwrap().len() - 2;
    let mut room = in_json;
    assert_eq!(difference(&old, &new, &mut room).text, told);
    assert_eq!(room, 0);

    let mut room = in_json - 1;
    let written = difference(&old, &new, &mut room);
    assert!(written.cut);
    let first = &told[..told.trim_end().rfind('\n').unwrap() + 1];
    let taken = serde_json::to_string(first).unwrap().len() - 2;
    assert_eq!((written.text.as_str(), room), (first, in_json - 1 - taken));
    assert_eq!(
        difference(&old, &new, &mut 0),
        Written {
            text: String::new(),
            cut: true
        }
    );
}
