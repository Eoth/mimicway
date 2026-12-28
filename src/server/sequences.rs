//! The count behind `{{seq}}`: how many answers each service has rendered, from 0.
use crate::models::Service;
use crate::store::ConfigChange;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// By group, then by name: two groups may each have a service of one name.
type Counts = HashMap<Option<String>, HashMap<String, u64>>;

#[derive(Clone, Default)]
pub struct Sequences(Arc<Mutex<Counts>>);

impl Sequences {
    fn lock(&self) -> MutexGuard<'_, Counts> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn next(&self, service: &Service) -> u64 {
        let mut counts = self.lock();
        let known = counts
            .get_mut(&service.group_name)
            .and_then(|of_group| of_group.get_mut(&service.name));
        let next = match known {
            Some(next) => next,
            // The names are copied for the first answer of a service only.
            None => counts
                .entry(service.group_name.clone())
                .or_default()
                .entry(service.name.clone())
                .or_default(),
        };
        *next += 1;
        *next - 1
    }

    /// Follows a change of the configuration (`MockStore::on_change`): a service that is gone starts from 0 when one of
    /// its name comes back; one that was edited goes on.
    pub fn follow(&self, change: &ConfigChange<'_>) {
        let mut counts = self.lock();
        let ConfigChange::Edited { after, .. } = change else {
            return counts.clear();
        };
        if counts.is_empty() {
            return;
        }
        let services = after.services.iter();
        let there: std::collections::HashSet<(&Option<String>, &str)> = services
            .map(|service| (&service.group_name, service.name.as_str()))
            .collect();
        counts.retain(|group, of_group| {
            of_group.retain(|name, _| there.contains(&(group, name.as_str())));
            !of_group.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MockConfig;
    use crate::server::test_support::mock_service;

    #[test]
    fn a_count_is_that_of_one_service_and_ends_with_it() {
        let of = |group: &str| Service {
            group_name: Some(group.into()),
            ..mock_service("svc", "svc")
        };
        let (a, b) = (of("a"), of("b"));
        let config = |services: &[&Service]| MockConfig {
            services: services.iter().map(|one| (*one).clone()).collect(),
            groups: Vec::new(),
        };
        let counts = Sequences::default();
        assert_eq!(
            [counts.next(&a), counts.next(&a), counts.next(&b)],
            [0, 1, 0]
        );
        let edited = Service {
            is_mocked: false,
            ..a.clone()
        };
        counts.follow(&ConfigChange::Edited {
            before: &config(&[&a, &b]),
            after: &config(&[&edited]),
        });
        assert_eq!([counts.next(&a), counts.next(&b)], [2, 0]);
        counts.follow(&ConfigChange::Replaced(&config(&[&a])));
        assert_eq!(counts.next(&a), 0);
    }
}
