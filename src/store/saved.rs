//! The text a configuration is saved as, and read back from: YAML, one line per value, made to be compared line by
//! line, copied and versioned. It holds the version of its format and leaves out what a reader fills in, and a body
//! that several responses have is written once, under a YAML anchor (`&body-…`), which the others name (`*body-…`).
//!
//! A version of the format says what a value left out is: that never changes inside one. What is left out here, every
//! release since 0.3.0 already fills in the same way, and a YAML reader follows anchors by itself: a file saved now
//! still loads in these releases, and the files they saved, which hold no version, load here.
use crate::i18n::tr;
use crate::models::MockConfig;
use crate::store::Digest;
use std::collections::HashMap;
use yaml_serde::{Mapping, Value};

/// The version of the format written. The files saved before there was one are of version 1.
const VERSION: u64 = 2;
/// A shorter body costs less than its anchor and the names of it.
const WORTH_SHARING: usize = 60;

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

/// How many bytes the configuration is, as the API gives and takes it: what `MAX_CONFIG_BYTES` bounds, so that an
/// export comes back in one import. What is saved is shorter.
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
    let mut whole = yaml_serde::to_value(config)?;
    each(&mut whole, "groups", |group| leave_out(group, GROUP));
    let mut bodies = HashMap::new();
    each(&mut whole, "services", |service| {
        leave_out(service, SERVICE);
        each(service, "rules", |rule| {
            leave_out(rule, RULE);
            member(rule, "conditions", |one| leave_out(one, CONDITIONS));
            each_response(rule, |response| {
                leave_out(response, RESPONSE);
                member(response, "chaos", |chaos| leave_out(chaos, CHAOS));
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
    });
    let mut names = HashMap::new();
    for (body, _) in bodies.into_iter().filter(|(_, times)| *times > 1) {
        let written = yaml_serde::to_string(&body)?;
        if written.len() >= WORTH_SHARING {
            let digest = Digest::of(written.as_bytes()).to_string();
            names.insert(body, format!("body-{}", &digest[..16]));
        }
    }
    let text = with_anchors(whole, &names)?;
    Ok(format!("version: {VERSION}\n{text}"))
}

/// The YAML of `whole`, where each body of `names` is written once. The writer of YAML has no anchors: it is given
/// marks, which the text then has replaced. Nobody can write such a mark in a mock beforehand: it is drawn here.
fn with_anchors(
    mut whole: Value,
    names: &HashMap<Value, String>,
) -> Result<String, yaml_serde::Error> {
    if names.is_empty() {
        return yaml_serde::to_string(&whole);
    }
    let mark = format!("shared{:016x}{:016x}", fastrand::u64(..), fastrand::u64(..));
    let mut written: HashMap<&str, ()> = HashMap::new();
    each(&mut whole, "services", |service| {
        each(service, "rules", |rule| {
            each_response(rule, |response| {
                let Some(name) = response.get("body").and_then(|body| names.get(body)) else {
                    return;
                };
                let first = written.insert(name, ()).is_none();
                let Value::Mapping(members) = response else {
                    return;
                };
                let old = std::mem::take(members);
                *members = old
                    .into_iter()
                    .map(|(key, value)| match key.as_str() {
                        Some("body") if first => (format!("{mark}first-{name}").into(), value),
                        Some("body") => (key, format!("{mark}again-{name}").into()),
                        _ => (key, value),
                    })
                    .collect::<Mapping>();
            });
        });
    });
    let mut text = yaml_serde::to_string(&whole)?;
    drop(written);
    for name in names.values() {
        text = text.replace(&format!("{mark}first-{name}:"), &format!("body: &{name}"));
    }
    Ok(text.replace(&format!("{mark}again-"), "*"))
}

/// Reads a text saved by any release so far, or written by hand.
pub fn read(text: &str) -> Result<MockConfig, String> {
    newer(text).map_or(Ok(()), Err)?;
    yaml_serde::from_str(text).map_err(|e| e.to_string())
}

/// Why a text of a later format is not read: what it leaves out may not be what it is here.
pub fn newer(text: &str) -> Option<String> {
    // A line that starts with a key is one of the document itself: everything inside it is further in.
    let version = text
        .lines()
        .find_map(|line| line.strip_prefix("version:"))?;
    let version = version.split('#').next().unwrap_or_default().trim();
    // Anything but a number is a key somebody added, which nothing reads.
    let newer = version.parse().is_ok_and(|version: u64| version > VERSION);
    newer.then(|| {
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
