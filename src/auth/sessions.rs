//! The sessions of the people who sign in through their provider's page: a secret of Mimicway's own, kept in the memory
//! of the page and sent with each call (decision 8). Only its SHA-256 is here, in memory: stopping the server signs
//! everyone out.
use super::tokens::{now_ms, random_bytes};
use crate::store::Digest;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// What a secret starts with; never `tokens::PREFIX`, by which an API token is known.
pub const PREFIX: &str = "mimicway-session_";
/// The rights a provider gave are not asked again before the end: no longer than a day of work.
pub const LIFE_MS: u64 = 8 * 60 * 60 * 1000;
/// Past it, the oldest session of the same person goes: nobody can push the others out by signing in again and again.
const MAX_PER_PERSON: usize = 20;
const MAX_SESSIONS: usize = 10_000;

/// Who signed in, and whether the provider or `SUPER_ADMINS` makes them a super-admin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub username: String,
    pub is_super_admin: bool,
}

struct Session {
    person: Person,
    ends_at: u64,
}

#[derive(Clone, Default)]
pub struct Sessions(Arc<RwLock<HashMap<Digest, Session>>>);

impl Sessions {
    /// Opens a session and gives its secret; `None` when the system gives no random numbers.
    pub fn open(&self, person: Person) -> Option<String> {
        self.open_at(person, now_ms())
    }

    fn open_at(&self, person: Person, now: u64) -> Option<String> {
        let secret = random_bytes()?
            .iter()
            .fold(String::new(), |mut text, byte| {
                use std::fmt::Write;
                let _ = write!(text, "{byte:02x}");
                text
            });
        let secret = format!("{PREFIX}{secret}");
        let mut open = self.0.write().unwrap_or_else(|e| e.into_inner());
        open.retain(|_, session| now < session.ends_at);
        let of_the_same = |session: &Session| session.person.username == person.username;
        if open.values().filter(|session| of_the_same(session)).count() >= MAX_PER_PERSON {
            close_the_oldest(&mut open, of_the_same);
        } else if open.len() >= MAX_SESSIONS {
            close_the_oldest(&mut open, |_| true);
        }
        let ends_at = now + LIFE_MS;
        open.insert(Digest::of(secret.as_bytes()), Session { person, ends_at });
        Some(secret)
    }

    /// Who this secret is the session of, `None` once it ended.
    pub fn check(&self, secret: &str) -> Option<Person> {
        self.check_at(secret, now_ms())
    }

    fn check_at(&self, secret: &str, now: u64) -> Option<Person> {
        let open = self.0.read().unwrap_or_else(|e| e.into_inner());
        let session = open.get(&Digest::of(secret.as_bytes()))?;
        (now < session.ends_at).then(|| session.person.clone())
    }

    pub fn end(&self, secret: &str) {
        let mut open = self.0.write().unwrap_or_else(|e| e.into_inner());
        open.remove(&Digest::of(secret.as_bytes()));
    }

    /// The names under which someone is signed in now, and whether one of their sessions is a super-admin's.
    pub fn names(&self) -> HashMap<String, bool> {
        self.names_at(now_ms())
    }

    fn names_at(&self, now: u64) -> HashMap<String, bool> {
        let open = self.0.read().unwrap_or_else(|e| e.into_inner());
        let mut names = HashMap::new();
        for session in open.values().filter(|session| now < session.ends_at) {
            let person = &session.person;
            *names.entry(person.username.clone()).or_default() |= person.is_super_admin;
        }
        names
    }

    /// Ends every session under this name, which is another account's now.
    pub fn end_all_of(&self, username: &str) {
        let mut open = self.0.write().unwrap_or_else(|e| e.into_inner());
        open.retain(|_, session| session.person.username != username);
    }
}

fn close_the_oldest(open: &mut HashMap<Digest, Session>, among: impl Fn(&Session) -> bool) {
    let oldest = open
        .iter()
        .filter(|(_, session)| among(session))
        .min_by_key(|(_, session)| session.ends_at)
        .map(|(digest, _)| *digest);
    if let Some(oldest) = oldest {
        open.remove(&oldest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(username: &str) -> Person {
        Person {
            username: username.into(),
            is_super_admin: false,
        }
    }

    #[test]
    fn a_session_opens_until_its_end_and_only_for_its_secret() {
        let sessions = Sessions::default();
        let secret = sessions.open_at(person("alice"), 1000).unwrap();
        assert!(secret.starts_with(PREFIX) && !secret.starts_with(super::super::tokens::PREFIX));
        assert_eq!(sessions.check_at(&secret, 1000), Some(person("alice")));
        let last = 1000 + LIFE_MS - 1;
        assert_eq!(sessions.check_at(&secret, last), Some(person("alice")));
        assert_eq!(sessions.check_at(&secret, last + 1), None);
        assert_eq!(sessions.check_at(&format!("{secret}0"), 1000), None);
        assert_eq!(sessions.check_at("", 1000), None);
    }

    #[test]
    fn signing_out_ends_one_session_and_leaves_the_others() {
        let sessions = Sessions::default();
        let (here, there) = (
            sessions.open(person("alice")).unwrap(),
            sessions.open(person("alice")).unwrap(),
        );
        assert_ne!(here, there);
        sessions.end(&here);
        assert_eq!(sessions.check(&here), None);
        assert_eq!(sessions.check(&there), Some(person("alice")));
    }

    #[test]
    fn a_name_is_in_use_until_its_last_session_ends() {
        let sessions = Sessions::default();
        let admin = Person {
            is_super_admin: true,
            ..person("alice")
        };
        sessions.open_at(admin, 0).unwrap();
        sessions.open_at(person("alice"), 1000).unwrap();
        let alice = |is_super_admin| HashMap::from([("alice".to_string(), is_super_admin)]);
        assert_eq!(sessions.names_at(LIFE_MS - 1), alice(true));
        assert_eq!(sessions.names_at(LIFE_MS), alice(false));
        assert_eq!(sessions.names_at(1000 + LIFE_MS), HashMap::new());
        sessions.open_at(person("bob"), 1000).unwrap();
        sessions.end_all_of("bob");
        assert_eq!(sessions.names_at(1000), alice(true));
    }

    #[test]
    fn someone_who_signs_in_again_and_again_only_closes_their_own_sessions() {
        let sessions = Sessions::default();
        let bob = sessions.open_at(person("bob"), 0).unwrap();
        let alice: Vec<String> = (0..=MAX_PER_PERSON as u64)
            .map(|at| sessions.open_at(person("alice"), at).unwrap())
            .collect();
        assert_eq!(sessions.check_at(&bob, 100), Some(person("bob")));
        assert_eq!(sessions.check_at(&alice[0], 100), None);
        assert!(
            alice[1..]
                .iter()
                .all(|secret| sessions.check_at(secret, 100).is_some())
        );
    }

    #[test]
    fn the_sessions_kept_are_bounded_and_those_that_ended_go_first() {
        let sessions = Sessions::default();
        for n in 0..MAX_SESSIONS as u64 {
            let session = Session {
                person: person(&format!("user{n}")),
                ends_at: LIFE_MS + n,
            };
            let digest = Digest::of(&n.to_be_bytes());
            sessions.0.write().unwrap().insert(digest, session);
        }
        let held = || sessions.0.read().unwrap().len();
        assert_eq!(held(), MAX_SESSIONS);
        sessions.open_at(person("one-more"), 20_000).unwrap();
        assert_eq!(held(), MAX_SESSIONS);
        sessions.open_at(person("tomorrow"), 3 * LIFE_MS).unwrap();
        assert_eq!(held(), 1);
    }
}
