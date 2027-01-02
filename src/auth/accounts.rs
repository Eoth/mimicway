//! Which account of the provider goes by which name (decision 8).
//!
//! The groups and `SUPER_ADMINS` hold names, which people read; the only stable identity of someone is the `sub` their
//! provider gives them. A name may change hands there: someone leaves, and a newcomer takes it. So the first account
//! that signs in under a name keeps it, and another one is refused for as long as the name opens something here.
//!
//! Kept in the data directory, in a file of its own: the SHA-256 of each `sub`, the names, and the issuer they are true
//! for.
use super::tokens::{now_ms, replace_file};
use crate::store::Digest;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const FILE: &str = "accounts.json";
/// Past it, the oldest names that open nothing are forgotten.
const MAX_ACCOUNTS: usize = 10_000;

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    issuer: String,
    names: BTreeMap<String, Account>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Account {
    sub_sha256: String,
    /// In milliseconds since the epoch.
    since: u64,
}

#[derive(Default)]
struct Inner {
    /// `None` keeps them in memory only, for tests.
    file: Option<PathBuf>,
    kept: Mutex<Kept>,
}

#[derive(Clone, Default)]
pub struct Accounts(Arc<Inner>);

/// The name is another account's, and opens something.
#[derive(Debug, PartialEq, Eq)]
pub struct Taken;

impl Accounts {
    /// Reads who goes by which name with this issuer. A file that cannot be read stops the server: without it, whoever
    /// comes first would take any name. So does one of another issuer, whose names the groups may still hold, unless
    /// `former` names it: its accounts are then forgotten.
    pub fn open(data_dir: &Path, issuer: &str, former: Option<&str>) -> Result<Self, String> {
        let file = data_dir.join(FILE);
        let said = |why: &dyn std::fmt::Display| {
            format!(
                "cannot read who signed in under which name from {}: {why}",
                file.display()
            )
        };
        let mut kept: Kept = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| said(&e))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Kept::default(),
            Err(e) => return Err(said(&e)),
        };
        if kept.issuer != issuer {
            if !kept.names.is_empty() && former != Some(&kept.issuer) {
                return Err(format!(
                    "OIDC_ISSUER is now {issuer}, and people signed in through {before}: the groups and SUPER_ADMINS hold \
                     names that the new provider may give to others. Look at them, then set OIDC_FORMER_ISSUER={before} \
                     to start",
                    before = kept.issuer
                ));
            }
            kept = Kept {
                issuer: issuer.into(),
                names: BTreeMap::new(),
            };
        }
        Ok(Self(Arc::new(Inner {
            file: Some(file),
            kept: Mutex::new(kept),
        })))
    }

    /// The account `sub` signs in under `name`: whether it was another account's until now. `opening`: the names that open
    /// something now. Waits for the disk when the account is new to the name.
    pub fn sign_in(&self, name: &str, sub: &str, opening: &HashSet<&str>) -> Result<bool, Taken> {
        let sub_sha256 = Digest::of(sub.as_bytes()).to_string();
        // Held while the file is written: the last write holds the last change.
        let mut kept = self.0.kept.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(account) = kept.names.get(name) {
            if account.sub_sha256 == sub_sha256 {
                return Ok(false);
            }
            if opening.contains(name) {
                return Err(Taken);
            }
        } else if kept.names.len() >= MAX_ACCOUNTS {
            let useless = kept
                .names
                .iter()
                .filter(|(name, _)| !opening.contains(name.as_str()));
            let oldest = useless.min_by_key(|(_, account)| account.since);
            if let Some(oldest) = oldest.map(|(name, _)| name.clone()) {
                kept.names.remove(&oldest);
            }
        }
        let since = now_ms();
        let before = kept
            .names
            .insert(name.into(), Account { sub_sha256, since });
        // A disk that is full must not lock out who would make room on it: the name stays held in memory.
        if let Some(file) = &self.0.file
            && let Err(error) = serde_json::to_vec_pretty(&*kept)
                .map_err(std::io::Error::from)
                .and_then(|json| replace_file(file, &json))
        {
            tracing::error!(%error, "who signed in under this name was not written: after a restart, the first account to use it keeps it");
        }
        Ok(before.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: &str = "https://id.example.com";

    fn opening(names: &[&'static str]) -> HashSet<&'static str> {
        names.iter().copied().collect()
    }

    fn data_dir() -> PathBuf {
        crate::server::test_support::temp_data_dir("accounts")
    }

    #[test]
    fn a_name_that_opens_something_stays_with_its_first_account() {
        let accounts = Accounts::default();
        let held = opening(&["alice"]);
        assert_eq!(accounts.sign_in("alice", "1", &held), Ok(false));
        assert_eq!(accounts.sign_in("alice", "2", &held), Err(Taken));
        assert_eq!(accounts.sign_in("alice", "1", &held), Ok(false));
        // Two names, one account: a person renamed at the provider.
        assert_eq!(accounts.sign_in("alicia", "1", &held), Ok(false));
    }

    #[test]
    fn a_name_that_opens_nothing_goes_to_the_account_that_uses_it() {
        let accounts = Accounts::default();
        assert_eq!(accounts.sign_in("alice", "1", &opening(&[])), Ok(false));
        assert_eq!(accounts.sign_in("alice", "2", &opening(&[])), Ok(true));
        // Once a group holds it, the account that has it now keeps it.
        let held = opening(&["alice"]);
        assert_eq!(accounts.sign_in("alice", "1", &held), Err(Taken));
        assert_eq!(accounts.sign_in("alice", "2", &held), Ok(false));
    }

    #[test]
    fn who_goes_by_a_name_outlives_a_restart_and_another_issuer_is_confirmed() {
        let dir = data_dir();
        let held = opening(&["alice"]);
        let first = Accounts::open(&dir, HERE, None).unwrap();
        assert_eq!(first.sign_in("alice", "secret-sub", &held), Ok(false));
        let written = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(
            written.contains("alice") && !written.contains("secret-sub"),
            "{written}"
        );

        let again = Accounts::open(&dir, HERE, None).unwrap();
        assert_eq!(again.sign_in("alice", "2", &held), Err(Taken));

        let there = "https://id.example.org";
        for former in [None, Some(there), Some("https://id.example.net")] {
            let why = Accounts::open(&dir, there, former).err().unwrap();
            assert!(why.contains(&format!("OIDC_FORMER_ISSUER={HERE}")), "{why}");
        }
        let elsewhere = Accounts::open(&dir, there, Some(HERE)).unwrap();
        assert_eq!(elsewhere.sign_in("alice", "2", &held), Ok(false));
        // The former one left named does no harm: the accounts are those of the new one from now on.
        let again = Accounts::open(&dir, there, Some(HERE)).unwrap();
        assert_eq!(again.sign_in("alice", "1", &held), Err(Taken));
    }

    #[test]
    fn a_file_that_cannot_be_read_stops_the_server() {
        let dir = data_dir();
        std::fs::write(dir.join(FILE), "{").unwrap();
        let why = Accounts::open(&dir, HERE, None).err().unwrap();
        assert!(why.contains(FILE), "{why}");
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_read_by_the_account_of_the_server_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = data_dir();
        let accounts = Accounts::open(&dir, HERE, None).unwrap();
        accounts.sign_in("alice", "1", &opening(&[])).unwrap();
        let mode = std::fs::metadata(dir.join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn the_names_kept_are_bounded_and_those_that_open_something_stay() {
        let accounts = Accounts::default();
        let held = opening(&["first"]);
        accounts.sign_in("first", "0", &held).unwrap();
        for n in 1..MAX_ACCOUNTS + 5 {
            accounts.sign_in(&format!("user{n}"), "1", &held).unwrap();
        }
        assert_eq!(accounts.0.kept.lock().unwrap().names.len(), MAX_ACCOUNTS);
        assert_eq!(accounts.sign_in("first", "2", &held), Err(Taken));
    }
}
