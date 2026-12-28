//! What merging a configuration file into this instance would do, item by item, said before anything changes
//! (`POST /api/config/compare`): the file is an export of a service, of a group or of everything, or a pack of
//! `examples/`. Nothing is written here: the interface shows the answer, then creates and updates what the user kept.
//!
//! | In the file | Here | Verdict |
//! |---|---|---|
//! | a group | no group of that name | new, under its code, or under another one when its code is taken |
//! | a group | a group of the same name | same: it stays as it is, its code, its members and its tables included |
//! | a service | nothing at its place (group, name) | new |
//! | a service | the same, but for the marks of automatic mode | same |
//! | a service | another one | different, with what differs |
//! | either | creating or reading it is refused to this user | refused, with the reason |
//!
//! The refusals are those of the routes that create: their own checks run on a copy of the configuration, which
//! becomes what the merge would make of it. Comparing costs what the import of the whole file does: each service is
//! looked for among the others.
use super::{
    AppError, check_group_identity, check_service_slot, service_matches, trim_service_name,
};
use crate::i18n::tr;
use crate::models::{Group, MockConfig, Service};
use crate::server::validation::validate_service;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum State {
    New,
    Same,
    Different,
    Refused,
}

#[derive(Debug, serde::Serialize)]
pub(super) struct GroupVerdict {
    pub name: String,
    pub state: State,
    /// The code of its addresses here: that of the group already there, or the one the merge gives it.
    pub code: String,
    pub reason: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub(super) struct ServiceVerdict {
    pub name: String,
    pub group_name: Option<String>,
    pub state: State,
    pub reason: Option<String>,
    #[serde(flatten)]
    pub differences: Differences,
}

/// From the service that is here to the one of the file.
#[derive(Debug, Default, PartialEq, serde::Serialize)]
pub(super) struct Differences {
    /// Anything but the rules: addresses, mode, locale.
    pub settings: bool,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
    /// The rules that both have come in another order: another one may answer.
    pub reordered: bool,
}

/// In the order of the file.
#[derive(Debug, serde::Serialize)]
pub(super) struct Comparison {
    pub groups: Vec<GroupVerdict>,
    pub services: Vec<ServiceVerdict>,
}

type MayCreate<'a> = dyn Fn(&MockConfig, Option<&str>) -> Result<(), AppError> + 'a;

/// What the user who compares may do.
pub(super) struct Rights<'a> {
    /// Under what name they become an admin of the groups they create, or `None` when they create none.
    pub creates_groups_as: Option<&'a str>,
    /// Whether they may create a service in a group of this configuration, or outside any group.
    pub create: &'a MayCreate<'a>,
    /// Whether they may read and change a service that is here.
    pub access: &'a dyn Fn(&Service) -> bool,
}

pub(super) fn compare(current: &MockConfig, file: MockConfig, rights: &Rights) -> Comparison {
    let mut merged = current.clone();
    let groups = file
        .groups
        .into_iter()
        .map(|group| compare_group(&mut merged, group, rights))
        .collect();
    let mut places = HashSet::new();
    let services = file
        .services
        .into_iter()
        .map(|service| {
            let place = (service.group_name.clone(), service.name.trim().to_string());
            let twice = !places.insert(place);
            compare_service(current, &mut merged, service, twice, rights)
        })
        .collect();
    Comparison { groups, services }
}

fn compare_group(merged: &mut MockConfig, mut group: Group, rights: &Rights) -> GroupVerdict {
    group.name = group.name.trim().to_string();
    if let Some(here) = merged.groups.iter().find(|g| g.name == group.name) {
        return GroupVerdict {
            name: group.name,
            state: State::Same,
            code: here.code.clone(),
            reason: None,
        };
    }
    let name = group.name.clone();
    let Some(creator) = rights.creates_groups_as else {
        return GroupVerdict {
            name,
            state: State::Refused,
            code: String::new(),
            reason: Some(reason_of(AppError::Forbidden)),
        };
    };
    group.admins = vec![creator.to_string()];
    let under_its_code = check_group_identity(merged, group.clone(), None);
    let created = under_its_code.or_else(|_| {
        group.code.clear();
        check_group_identity(merged, group, None)
    });
    match created {
        Ok(group) => {
            let code = group.code.clone();
            merged.groups.push(group);
            GroupVerdict {
                name,
                state: State::New,
                code,
                reason: None,
            }
        }
        Err(error) => GroupVerdict {
            name,
            state: State::Refused,
            code: String::new(),
            reason: Some(reason_of(error)),
        },
    }
}

fn compare_service(
    current: &MockConfig,
    merged: &mut MockConfig,
    mut service: Service,
    twice: bool,
    rights: &Rights,
) -> ServiceVerdict {
    trim_service_name(&mut service);
    let group = service.group_name.clone();
    let mut verdict = ServiceVerdict {
        name: service.name.clone(),
        group_name: group.clone(),
        state: State::New,
        reason: None,
        differences: Differences::default(),
    };
    let stored = current
        .services
        .iter()
        .find(|s| service_matches(s, group.as_deref(), &service.name));
    let refusal = match (validate_service(&service), stored) {
        (Err(e), _) => Some(AppError::Validation(e.message)),
        (Ok(()), Some(stored)) if !twice => {
            (!(rights.access)(stored)).then_some(AppError::Forbidden)
        }
        _ => (rights.create)(merged, group.as_deref())
            .and_then(|()| check_service_slot(merged, &service, None))
            .err(),
    };
    if let Some(error) = refusal {
        verdict.state = State::Refused;
        verdict.reason = Some(reason_of(error));
        return verdict;
    }
    match stored {
        Some(stored) => {
            verdict.differences = differences(stored, &service);
            verdict.state = match verdict.differences == Differences::default() {
                true => State::Same,
                false => State::Different,
            };
        }
        None => merged.services.push(service),
    }
    verdict
}

/// What the file would change in a service, the marks of automatic mode left aside: an export of a part has none.
fn differences(here: &Service, file: &Service) -> Differences {
    let rules_by_name = |service: &Service| -> HashMap<String, _> {
        let unmarked = service.rules.iter().map(|rule| {
            let mut rule = rule.clone();
            rule.automatic = None;
            (rule.name.clone(), rule)
        });
        unmarked.collect()
    };
    let (rules_here, rules_there) = (rules_by_name(here), rules_by_name(file));
    let names = |of: &Service, wanted: &dyn Fn(&String) -> bool| -> Vec<String> {
        let names = of.rules.iter().map(|rule| &rule.name);
        names.filter(|name| wanted(name)).cloned().collect()
    };
    let settings = |service: &Service| Service {
        rules: Vec::new(),
        automatic: None,
        ..service.clone()
    };
    let in_both =
        |name: &String| rules_here.contains_key(name.as_str()) && rules_there.contains_key(name);
    Differences {
        settings: settings(here) != settings(file),
        added: names(file, &|name| !rules_here.contains_key(name)),
        removed: names(here, &|name| !rules_there.contains_key(name)),
        changed: names(file, &|name| {
            in_both(name) && rules_here.get(name) != rules_there.get(name)
        }),
        reordered: names(here, &in_both) != names(file, &in_both),
    }
}

/// The sentence of a refusal, as the route that refuses says it.
pub(in crate::server) fn reason_of(error: AppError) -> String {
    match error {
        AppError::Validation(message) | AppError::Conflict(message) => message,
        _ => tr(
            "You have no right to create or change a service there.",
            &[],
        ),
    }
}

#[cfg(test)]
mod tests;
