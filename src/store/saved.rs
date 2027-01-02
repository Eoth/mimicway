//! The text a configuration is saved as, and read back from: YAML, one line per value, made to be compared line by
//! line, copied and versioned. It holds the version of its format and leaves out what a reader fills in, and a body
//! that several responses have is written once, under a YAML anchor (`&body-…`), which the others name (`*body-…`).
//!
//! A version of the format says what a value left out is: that never changes inside one. What is left out here, every
//! release since 0.3.0 already fills in the same way, and a YAML reader follows anchors by itself: a file saved now
//! still loads in these releases, and the files they saved, which hold no version, load here.
use crate::i18n::tr;
use crate::models::{Group, MockConfig, Service};
use crate::store::Digest;
use std::collections::{HashMap, HashSet};
use yaml_serde::{Mapping, Value};

/// The version of the format written. The files saved before there was one are of version 1.
const VERSION: u64 = 2;
/// A shorter body costs less than its anchor and the names of it.
const WORTH_SHARING: usize = 80;

/// The name of an anchor: this, then the first digits of the SHA-256 of the body, enough that no two bodies made for it
/// have the same.
const NAME: &str = "body-";
const NAME_DIGITS: usize = 32;

/// What is left out of an object: the key, and the value that a reader gives it then, in YAML.
type Usual = &'static [(&'static str, &'static str)];
const GROUP: Usual = &[("admins", "[]"), ("members", "[]")];
const SERVICE: Usual = &[("rewrite_directory_urls", "false"), ("group_name", "~")];
const RULE: Usual = &[("sub_path", "~"), ("script", "~"), ("response_mode", "~")];
const CONDITIONS: Usual = &[("all_of", "[]"), ("any_of", "[]")];
const RESPONSE: Usual = &[("status", "200"), ("headers", "[]"), ("chaos", "~")];
const CHAOS: Usual = &[
    ("delay_ms", "~"),
    ("delay_min_ms", "~"),
    ("delay_max_ms", "~"),
    ("error_rate", "~"),
    ("error_status", "500"),
];

/// How many bytes the configuration is, as the API gives and takes it: one of the two lengths that `MAX_CONFIG_BYTES`
/// bounds, so that an export comes back in one import. The other is the one of the text saved: most often shorter, but
/// many times longer for lists in lists, where each line has its indent.
pub(super) fn length(config: &MockConfig) -> usize {
    struct Counted(usize);
    impl std::io::Write for Counted {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut counted = Counted(0);
    let written = serde_json::to_writer(&mut counted, config);
    written.map_or(0, |()| counted.0)
}

pub fn text(config: &MockConfig) -> Result<String, yaml_serde::Error> {
    text_within(config, usize::MAX).map(Option::unwrap_or_default)
}

/// The text of one service, as the file of the configuration has it but for its bodies: each is written where it is, or a
/// change of one response would show in the other that has the same body.
pub(super) fn text_of_service(service: &Service) -> String {
    let mut one = yaml_serde::to_value(service).unwrap_or_default();
    leave_out_of_service(&mut one, |_| {});
    alone(one)
}

pub(super) fn text_of_group(group: &Group) -> String {
    let mut one = yaml_serde::to_value(group).unwrap_or_default();
    leave_out(&mut one, GROUP);
    alone(one)
}

/// What came from a configuration in memory has a text: no key of it is a list.
fn alone(one: Value) -> String {
    yaml_serde::to_string(&one).unwrap_or_default()
}

/// The text of `config`, none when it is longer than `most` bytes: the writing stops there, whatever the length would
/// have been.
pub(super) fn text_within(
    config: &MockConfig,
    most: usize,
) -> Result<Option<String>, yaml_serde::Error> {
    let mut whole = yaml_serde::to_value(config)?;
    each(&mut whole, "groups", |group| leave_out(group, GROUP));
    let mut bodies = HashMap::new();
    each(&mut whole, "services", |service| {
        leave_out_of_service(service, |response| {
            if let Some(body) = response.get("body") {
                match bodies.get_mut(body) {
                    Some(times) => *times += 1,
                    None => {
                        bodies.insert(body.clone(), 1);
                    }
                }
            }
        });
    });
    let mut names = HashMap::new();
    let mut left = most;
    for (body, _) in bodies.into_iter().filter(|(_, times)| *times > 1) {
        // Each is written once in the text too, further in.
        let Some(written) = written_within(&body, left)? else {
            return Ok(None);
        };
        left -= written.len();
        if written.len() >= WORTH_SHARING {
            let digest = Digest::of(written.as_bytes()).to_string();
            names.insert(body, format!("{NAME}{}", &digest[..NAME_DIGITS]));
        }
    }
    let version = format!("version: {VERSION}\n");
    let Some(most) = most.checked_sub(version.len()) else {
        return Ok(None);
    };
    Ok(with_anchors(whole, &names, most)?.map(|text| version + text.as_str()))
}

/// Leaves out of a service what a reader fills in, and gives `seen` each of its responses.
fn leave_out_of_service(service: &mut Value, mut seen: impl FnMut(&Value)) {
    leave_out(service, SERVICE);
    each(service, "rules", |rule| {
        leave_out(rule, RULE);
        member(rule, "conditions", |one| leave_out(one, CONDITIONS));
        each_response(rule, |response| {
            leave_out(response, RESPONSE);
            member(response, "chaos", |chaos| leave_out(chaos, CHAOS));
            seen(response);
        });
    });
}

/// The YAML of `value`, none when it is longer than `most` bytes.
fn written_within(value: &Value, most: usize) -> Result<Option<String>, yaml_serde::Error> {
    struct Bounded<'a> {
        text: &'a mut Vec<u8>,
        most: usize,
        full: &'a mut bool,
    }
    impl std::io::Write for Bounded<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > self.most - self.text.len() {
                *self.full = true;
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            self.text.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (mut text, mut full) = (Vec::new(), false);
    let bounded = Bounded {
        text: &mut text,
        most,
        full: &mut full,
    };
    let written = yaml_serde::to_writer(bounded, value);
    if full {
        return Ok(None);
    }
    written?;
    String::from_utf8(text)
        .map(Some)
        .map_err(serde::ser::Error::custom)
}

/// The YAML of `whole`, where each body of `names` is written once. The writer of YAML has no anchors: it is given
/// marks, which the text then has replaced, all in one reading. Nobody can write such a mark in a mock beforehand: it is
/// drawn here.
fn with_anchors(
    mut whole: Value,
    names: &HashMap<Value, String>,
    most: usize,
) -> Result<Option<String>, yaml_serde::Error> {
    if names.is_empty() {
        return written_within(&whole, most);
    }
    let mark = format!("shared{:016x}{:016x}", fastrand::u64(..), fastrand::u64(..));
    let (first, again) = (format!("{mark}first-"), format!("{mark}again-"));
    let mut written = HashSet::new();
    let mut marked = 0;
    each(&mut whole, "services", |service| {
        each(service, "rules", |rule| {
            each_response(rule, |response| {
                let Some(name) = response.get("body").and_then(|body| names.get(body)) else {
                    return;
                };
                marked += 1;
                let is_first = written.insert(name);
                let Value::Mapping(members) = response else {
                    return;
                };
                let old = std::mem::take(members);
                *members = old
                    .into_iter()
                    .map(|(key, value)| match key.as_str() {
                        Some("body") if is_first => (format!("{first}{name}").into(), value),
                        Some("body") => (key, format!("{again}{name}").into()),
                        _ => (key, value),
                    })
                    .collect::<Mapping>();
            });
        });
    });
    // A mark is longer than what takes its place, by less than itself.
    let room = most.saturating_add(marked * first.len());
    let Some(text) = written_within(&whole, room)? else {
        return Ok(None);
    };
    let mut anchored = String::with_capacity(text.len());
    let mut pieces = text.split(mark.as_str());
    anchored.extend(pieces.next());
    for piece in pieces {
        if let Some(rest) = piece.strip_prefix("again-") {
            anchored.push('*');
            anchored.push_str(rest);
        } else if let Some((name, rest)) = piece
            .strip_prefix("first-")
            .and_then(|piece| piece.split_once(':'))
        {
            anchored.push_str("body: &");
            anchored.push_str(name);
            anchored.push_str(rest);
        }
    }
    Ok((anchored.len() <= most).then_some(anchored))
}

/// Reads a text saved by any release so far, or written by hand.
pub fn read(text: &str) -> Result<MockConfig, String> {
    newer(text).map_or(Ok(()), Err)?;
    yaml_serde::from_str(unmarked(text)).map_err(|e| e.to_string())
}

/// Without the mark that some editors put at the start of a file, which would be read as a part of its first key.
fn unmarked(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Why a text of a later format is not read: what it leaves out may not be what it is here.
pub fn newer(text: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Versioned {
        version: Option<String>,
    }
    // What is no YAML is said by who reads it whole.
    newer_version(
        &yaml_serde::from_str::<Versioned>(unmarked(text))
            .ok()?
            .version?,
    )
}

/// `newer`, of the version alone.
pub fn newer_version(version: &str) -> Option<String> {
    let version = version.trim();
    // Anything but a number is a key somebody added, which nothing reads.
    let number = version.parse::<f64>().ok().filter(|one| one.is_finite())?;
    (number > VERSION as f64).then(|| {
        tr(
            "this configuration is of version {0} of the format, and this Mimicway reads up to version {1}: use the release that saved it, or a later one",
            &[&version, &VERSION],
        )
    })
}

fn leave_out(object: &mut Value, usual: Usual) {
    if let Value::Mapping(members) = object {
        members.retain(|key, value| {
            let is_usual = |(name, usual): &(&str, &str)| {
                key.as_str() == Some(name)
                    && match *usual {
                        "~" => value.is_null(),
                        "[]" => value.as_sequence().is_some_and(Vec::is_empty),
                        "false" => value.as_bool() == Some(false),
                        number => value
                            .as_u64()
                            .is_some_and(|value| value.to_string() == *number),
                    }
            };
            !usual.iter().any(is_usual)
        });
    }
}

fn member(object: &mut Value, key: &str, change: impl FnOnce(&mut Value)) {
    if let Some(member) = object.get_mut(key) {
        change(member);
    }
}

fn each(object: &mut Value, key: &str, change: impl FnMut(&mut Value)) {
    let items = object.get_mut(key).and_then(Value::as_sequence_mut);
    items.into_iter().flatten().for_each(change);
}

/// The answer of a rule, then those of its scenarios.
fn each_response(rule: &mut Value, mut change: impl FnMut(&mut Value)) {
    member(rule, "response", &mut change);
    each(rule, "scenarios", |scenario| {
        member(scenario, "response", &mut change)
    });
}

#[cfg(test)]
mod tests;
