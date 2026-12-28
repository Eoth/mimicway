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
//! **Requests at the same time.** A rule is chosen in the state read, then its answer is counted under the lock only if
//! that state is still the one the service entered; if not, the choice is made again. So a rule that leaves a state
//! after `n` answers gives `n` of them, however many requests come together. Choosing again costs only when another
//! request has moved the service meanwhile.
//!
//! **Back to the start.** A change of the service, of its name or of its group, and a configuration replaced
//! (`MockStore::on_change`). A request already being matched when its service changes may still count for the rules it
//! was read with.
use crate::engine::{MatchEngine, RequestData};
use crate::models::{Rule, START, Service};
use crate::store::ConfigChange;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

struct Current {
    name: String,
    /// Another number each time a state is entered: a name alone would not tell a state left and entered again.
    entered: u64,
    /// The answers of the rules that go to another state, since this one was entered.
    answers: HashMap<String, u32>,
}

/// By group, then by name: what identifies a service. One that is not there is in `START`, and nothing was counted.
type ByService = HashMap<Option<String>, HashMap<String, Current>>;

#[derive(Default)]
struct States {
    services: ByService,
    entered: u64,
}

impl States {
    fn of(&self, service: &Service) -> Option<&Current> {
        self.services.get(&service.group_name)?.get(&service.name)
    }

    fn enter(&mut self, service: &Service, name: &str) -> &mut Current {
        self.entered += 1;
        let entered = self.entered;
        let of_group = self.services.entry(service.group_name.clone());
        let of_service = of_group.or_default().entry(service.name.clone());
        of_service
            .insert_entry(Current {
                name: name.to_string(),
                entered,
                answers: HashMap::new(),
            })
            .into_mut()
    }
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

    /// The rule that answers a request, whose `state` is then the one the service was in, and the parameters of its
    /// sub-path; the answer is counted, and the service moved when the rule says so.
    pub fn take<'a>(
        &self,
        service: &'a Service,
        request: &mut RequestData,
    ) -> Option<(&'a Rule, HashMap<String, String>)> {
        loop {
            let entered = {
                let states = self.lock();
                let current = states.of(service);
                request.state = current.map(|c| c.name.clone());
                current.map(|c| c.entered)
            };
            let (rule, params) = MatchEngine::first_match(&service.rules, request)?;
            let Some((next, after)) = rule.state.as_ref().and_then(|state| state.next()) else {
                return Some((rule, params));
            };
            let mut states = self.lock();
            if states.of(service).map(|c| c.entered) != entered {
                continue;
            }
            if after <= 1 {
                states.enter(service, next);
                return Some((rule, params));
            }
            let current = match entered {
                Some(_) => {
                    let of_group = states.services.get_mut(&service.group_name);
                    of_group.and_then(|of_group| of_group.get_mut(&service.name))
                }
                None => Some(states.enter(service, START)),
            };
            if let Some(current) = current {
                let answers = current.answers.entry(rule.name.clone()).or_default();
                *answers += 1;
                if *answers >= after {
                    states.enter(service, next);
                }
            }
            return Some((rule, params));
        }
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
