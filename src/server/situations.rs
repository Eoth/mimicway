//! The situations of a group (`Group::situations`): "the bank is down" names the scenario that each rule concerned
//! answers with, across the services of the group. One of them may be on, for every request that names none.
//!
//! | The request | The rule answers with |
//! |---|---|
//! | asks for a scenario that the rule has | this scenario (`server::scenarios`) |
//! | names a situation of the group | the scenario of the rule in it, else its usual response |
//! | names a situation that the group does not have | its usual response: a run of tests is safe from the one that is on |
//! | names none, and one is on | the scenario of the rule in the one that is on, else its usual response |
//! | names none, and none is on | its usual response |
//!
//! Which one is on is held in memory alone, like the state of a service: none is after a restart, a configuration
//! replaced, or a change that takes the situation or its group away.
use crate::models::{Group, MockConfig, Service, Situation, SituationAnswer};
use crate::server::scenarios::{Asked, SITUATION};
use crate::store::ConfigChange;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

/// The situation that is on, by group.
#[derive(Clone, Default)]
pub struct Situations(Arc<Mutex<HashMap<String, String>>>);

impl Situations {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The situation a request is answered in.
    pub fn of<'a>(&self, group: Option<&'a Group>, asked: Asked) -> Option<&'a Situation> {
        let group = group.filter(|group| !group.situations.is_empty())?;
        match asked.name(&SITUATION) {
            Some(name) => named(group, name),
            None => self.on(group).and_then(|name| named(group, &name)),
        }
    }

    pub fn on(&self, group: &Group) -> Option<String> {
        self.lock().get(&group.name).cloned()
    }

    /// Turns a situation of the group on in place of the other, or none; false when the group does not have it.
    pub fn turn_on(&self, group: &Group, name: Option<&str>) -> bool {
        match name {
            Some(name) if named(group, name).is_none() => return false,
            Some(name) => self.lock().insert(group.name.clone(), name.to_string()),
            None => self.lock().remove(&group.name),
        };
        true
    }

    /// Follows a change of the configuration (`MockStore::on_change`).
    pub fn follow(&self, change: &ConfigChange<'_>) {
        let mut on = self.lock();
        let ConfigChange::Edited { after, .. } = change else {
            return on.clear();
        };
        on.retain(|group, name| {
            let group = after.groups.iter().find(|one| one.name == *group);
            group.is_some_and(|group| named(group, name).is_some())
        });
    }
}

fn named<'a>(group: &'a Group, name: &str) -> Option<&'a Situation> {
    group.situations.iter().find(|one| one.name == name)
}

/// The scenario that a rule of a service answers with in a situation.
pub fn scenario_in<'a>(situation: &'a Situation, service: &str, rule: &str) -> Option<&'a str> {
    let mut answers = situation.answers.iter();
    let of_rule = answers.find(|one| one.service == service && one.rule == rule);
    of_rule.map(|one| one.scenario.as_str())
}

/// A service edited in place keeps its answers in the situations of its group under its new name, and under those of
/// its rules and of their scenarios. A rule is renamed when another name takes its place in the list: one moved, added
/// or removed in the same change is not mistaken for it. An answer left under the new name, by a service or a rule that
/// is not there any more, goes: it would answer in place of the one followed.
pub fn follow_renames(config: &mut MockConfig, before: &Service, after: &Service) {
    if before.group_name != after.group_name {
        return;
    }
    let mut groups = config.groups.iter_mut();
    let Some(group) = groups.find(|one| Some(&one.name) == after.group_name.as_ref()) else {
        return;
    };
    let rules = (&before.rules[..], &after.rules[..]);
    let now = |rule: &str| same(rules, |one| &one.name, rule);
    for situation in &mut group.situations {
        let of_service = situation.answers.iter();
        let of_service = of_service.filter(|one| one.service == before.name);
        let renamed: Vec<&String> = of_service
            .filter_map(|one| {
                now(&one.rule)
                    .map(|(_, is)| &is.name)
                    .filter(|is| **is != one.rule)
            })
            .collect();
        situation.answers.retain(|one| {
            if one.service == before.name {
                !renamed.contains(&&one.rule)
            } else {
                one.service != after.name
            }
        });
    }
    let answers = group.situations.iter_mut().flat_map(|one| &mut one.answers);
    for answer in answers.filter(|one| one.service == before.name) {
        answer.service.clone_from(&after.name);
        let Some((was, is)) = now(&answer.rule) else {
            continue;
        };
        answer.rule.clone_from(&is.name);
        let scenarios = (&was.scenarios[..], &is.scenarios[..]);
        if let Some((_, is)) = same(scenarios, |one| &one.name, &answer.scenario) {
            answer.scenario.clone_from(&is.name);
        }
    }
    // Two rules may be given one name.
    for situation in &mut group.situations {
        let mut rules = HashSet::new();
        let first = |one: &SituationAnswer| rules.insert((one.service.clone(), one.rule.clone()));
        situation.answers.retain(first);
    }
}

/// What had a name before a change, and what it is now: the one of that name, or a new name in its place.
fn same<'a, T>(
    (before, after): (&'a [T], &'a [T]),
    name_of: impl Fn(&T) -> &String,
    name: &str,
) -> Option<(&'a T, &'a T)> {
    let find = |all: &'a [T], name: &str| all.iter().position(|one| name_of(one) == name);
    let at = find(before, name)?;
    let now = match find(after, name) {
        Some(now) => &after[now],
        None => {
            let in_place = after.get(at).filter(|_| before.len() == after.len())?;
            find(before, name_of(in_place))
                .is_none()
                .then_some(in_place)?
        }
    };
    Some((&before[at], now))
}

#[cfg(test)]
mod tests;
