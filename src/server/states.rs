//! The state each service is in, for the rules that ask for one or change it (`Rule::state`): a build "in progress" for
//! two polls, then finished. Held in memory alone, like the counts of the rules; never written to the configuration.
//!
//! | The rule says | The service is in | The rule |
//! |---|---|---|
//! | nothing of a state | any state | answers as its conditions say |
//! | only in `a` | `a` | answers as its conditions say |
//! | only in `a` | another state | is passed over |
//! | go to `b`, after `n` answers | any state it answers in | its `n`th answer since the service entered that state puts the service in `b` |
//!
//! Every service starts in `START`. Going to a state is entering it, the same one included: the answers are counted from
//! zero again. The answer that changes the state is given in the state before (`{{state}}`, the request log).
//!
//! **Requests at the same time.** The conditions of the rules read nothing of the state: they are evaluated once, without
//! any lock (`may_answer`). Which of the rules left answers, the count of its answer and the move are one step under the
//! lock (`choose`). So a rule that leaves a state after `n` answers gives `n` of them, however many requests come
//! together, and no request waits for the matching of another one.
//!
//! **Back to the start.** A change of the service, of its name or of its group, and a configuration replaced
//! (`MockStore::on_change`). A request read before the change is answered by the rules it was read with, and moves
//! nothing: they are no longer those of the service.
use crate::engine::{MatchEngine, RequestData};
use crate::models::{Rule, START, Service};
use crate::store::ConfigChange;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

struct Current {
    name: String,
    /// The answers of the rules that go to another state, since this one was entered.
    answers: HashMap<String, u32>,
}

/// By group, then by name: what identifies a service. One that is not there is in `START`, and nothing was counted.
type ByService = HashMap<Option<String>, HashMap<String, Current>>;

#[derive(Default)]
struct States {
    services: ByService,
}

impl States {
    fn of(&self, service: &Service) -> Option<&Current> {
        self.services.get(&service.group_name)?.get(&service.name)
    }

    fn enter(&mut self, service: &Service, name: &str) {
        let of_group = self.services.entry(service.group_name.clone());
        let of_service = of_group.or_default().entry(service.name.clone());
        of_service.insert_entry(Current {
            name: name.to_string(),
            answers: HashMap::new(),
        });
    }

    /// One more answer of a rule in the state the service entered; how many it gave there.
    fn count(&mut self, service: &Service, rule: &str) -> u32 {
        let of_group = self.services.get_mut(&service.group_name);
        let Some(current) = of_group.and_then(|of_group| of_group.get_mut(&service.name)) else {
            return 0;
        };
        let answers = current.answers.entry(rule.to_string()).or_default();
        *answers += 1;
        *answers
    }
}

/// A rule that answers a request, and the parameters of its sub-path.
pub type Answering<'a> = (&'a Rule, HashMap<String, String>);

/// The rules that answer a request in one state or another, up to the first one that does in every state.
pub fn may_answer<'a>(rules: &'a [Rule], request: &RequestData) -> Vec<Answering<'a>> {
    let mut found = Vec::new();
    for rule in rules {
        if let Some(params) = MatchEngine::matches_in_some_state(rule, request) {
            found.push((rule, params));
            if rule.only_in().is_none() {
                break;
            }
        }
    }
    found
}

#[derive(Clone, Default)]
pub struct ServiceStates(Arc<Mutex<States>>);

impl ServiceStates {
    fn lock(&self) -> MutexGuard<'_, States> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn current(&self, service: &Service) -> String {
        let states = self.lock();
        states
            .of(service)
            .map_or(START, |current| &current.name)
            .to_string()
    }

    /// Puts a service in a state, as if it had just entered it.
    pub fn set(&self, service: &Service, name: &str) {
        self.lock().enter(service, name);
    }

    /// The state the service is in, and which of the rules that `may_answer` does in it: the answer is counted, and the
    /// service moved when the rule says so. `moves`: whether the service is still the one the rules were read from.
    pub fn choose<'a>(
        &self,
        service: &Service,
        may_answer: Vec<Answering<'a>>,
        moves: bool,
    ) -> (String, Option<Answering<'a>>) {
        let mut states = self.lock();
        let state = states
            .of(service)
            .map_or(START, |current| &current.name)
            .to_string();
        let chosen = may_answer
            .into_iter()
            .find(|(rule, _)| rule.only_in().is_none_or(|only_in| only_in == state));
        let next = chosen.as_ref().and_then(|(rule, _)| {
            let (next, after) = rule.state.as_ref()?.next()?;
            Some((&rule.name, next, after))
        });
        if let Some((rule, next, after)) = next.filter(|_| moves) {
            let answers = match after {
                0 | 1 => after,
                _ => {
                    if states.of(service).is_none() {
                        states.enter(service, START);
                    }
                    states.count(service, rule)
                }
            };
            if answers >= after {
                states.enter(service, next);
            }
        }
        (state, chosen)
    }

    /// Follows a change of the configuration (`MockStore::on_change`): a service that is not the one it was is in
    /// `START` again.
    pub fn follow(&self, change: &ConfigChange<'_>) {
        let mut states = self.lock();
        let ConfigChange::Edited { before, after } = change else {
            states.services.clear();
            return;
        };
        if states.services.is_empty() {
            return;
        }
        let by_name = |services: &'_ [Service]| -> HashMap<(Option<String>, String), usize> {
            let named = services.iter().enumerate();
            named
                .map(|(at, s)| ((s.group_name.clone(), s.name.clone()), at))
                .collect()
        };
        let (was, is) = (by_name(&before.services), by_name(&after.services));
        states.services.retain(|group, of_group| {
            of_group.retain(|name, _| {
                let key = (group.clone(), name.clone());
                match (was.get(&key), is.get(&key)) {
                    (Some(was), Some(is)) => before.services[*was] == after.services[*is],
                    _ => false,
                }
            });
            !of_group.is_empty()
        });
    }
}

#[cfg(test)]
mod tests;
