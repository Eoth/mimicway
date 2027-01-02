//! Which account of the provider goes by which name (decision 8).
//!
//! The groups and `SUPER_ADMINS` hold names, which people read; the only stable identity of someone is the `sub` their
//! provider gives them. A name may change hands there: someone leaves, and a newcomer takes it. So the first account
//! that signs in under a name keeps it, and another one is refused for as long as the name is held, that is, for as long
//! as it opens something here (`Names::sign_in` says what counts, and the one who is not refused for a group). A name
//! that opens nothing goes to whoever comes: refusing them too would let anyone keep its owner out. Every session is the one of the account its name belongs to: those of the account before end first.
//!
//! Kept in the data directory, in a file of its own: the SHA-256 of each `sub`, the names, and the issuer they are true
//! for.
use super::AuthConfig;
use super::sessions::{Person, Sessions};
use super::tokens::{now_ms, replace_file};
use crate::models::Group;
use crate::store::Digest;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard};

const FILE: &str = "accounts.json";
/// Past it, a name that is not in use is forgotten for each new one: the one whose last sign-in is the oldest.
const MAX_ACCOUNTS: usize = 10_000;

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    issuer: String,
    names: BTreeMap<String, Account>,
    /// The file lacks a name: the disk refused it.
    #[serde(skip)]
    unwritten: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Account {
    sub_sha256: String,
    /// In milliseconds since the epoch; written along with the next new name.
    last_sign_in: u64,
}

#[derive(Clone, Default)]
pub struct Accounts {
    /// `None` keeps them in memory only, for tests.
    file: Option<PathBuf>,
    kept: Arc<Mutex<Kept>>,
}

/// The name is another account's, and is held.
#[derive(Debug, PartialEq, Eq)]
pub struct Taken;

/// The names, while no other sign-in reads or changes them.
pub struct Names {
    file: Option<PathBuf>,
    kept: OwnedMutexGuard<Kept>,
}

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
                ..Kept::default()
            };
        }
        Ok(Self {
            file: Some(file),
            kept: Arc::new(Mutex::new(kept)),
        })
    }

    /// One sign-in at a time: whoever holds this reads what holds a name, takes it and opens the session with nobody in
    /// between.
    pub async fn lock(&self) -> Names {
        Names {
            file: self.file.clone(),
            kept: self.kept.clone().lock_owned().await,
        }
    }
}

impl Names {
    /// Opens the session of `person`, whom the account `sub` is, and ends those of the account that had their name;
    /// `None` when the system gives no random numbers.
    pub fn sign_in(
        &mut self,
        person: Person,
        sub: &str,
        config: &AuthConfig,
        groups: &[Group],
        sessions: &Sessions,
    ) -> Result<Option<String>, Taken> {
        let (opening, signed_in) = (config.names_that_open(groups), sessions.names());
        // Whoever signs in may make a group and put any name in it: that alone does not keep out someone whom the
        // provider gives every right, the one to change that group included. A right that the provider gave holds the
        // name for as long as its session lasts.
        let held = |name: &str| {
            config.is_super_admin(name)
                || signed_in.get(name) == Some(&true)
                || (opening.contains(name) && !person.is_super_admin)
        };
        let in_use = |name: &str| opening.contains(name) || signed_in.contains_key(name);
        if !self.take(&person.username, sub, held, in_use)? {
            sessions.end_all_of(&person.username);
        }
        Ok(sessions.open(person))
    }

    /// Gives `name` to the account `sub`, unless it is another's and `held`. Whether it was that account's already: if
    /// not, the sessions under this name are not its own. `in_use`: the names that are not forgotten to make room.
    fn take(
        &mut self,
        name: &str,
        sub: &str,
        held: impl Fn(&str) -> bool,
        in_use: impl Fn(&str) -> bool,
    ) -> Result<bool, Taken> {
        let sub_sha256 = Digest::of(sub.as_bytes()).to_string();
        let kept = &mut *self.kept;
        let already = match kept.names.get(name) {
            Some(account) if account.sub_sha256 == sub_sha256 => true,
            Some(_) if held(name) => return Err(Taken),
            Some(_) => false,
            None => {
                if kept.names.len() >= MAX_ACCOUNTS {
                    let free = kept.names.iter().filter(|(name, _)| !in_use(name));
                    let oldest = free.min_by_key(|(_, account)| account.last_sign_in);
                    if let Some(oldest) = oldest.map(|(name, _)| name.clone()) {
                        kept.names.remove(&oldest);
                    }
                }
                false
            }
        };
        let account = Account {
            sub_sha256,
            last_sign_in: now_ms(),
        };
        kept.names.insert(name.into(), account);
        kept.unwritten |= !already;
        Ok(already)
    }

    /// Writes a name that the file lacks, and waits for the disk. One that is full must not lock out who would make room
    /// on it: the name stays held in memory, and the next sign-in, whoever it is, writes it.
    pub fn write(&mut self) {
        let Some(file) = self.file.as_deref().filter(|_| self.kept.unwritten) else {
            return;
        };
        let json = serde_json::to_vec_pretty(&*self.kept).map_err(std::io::Error::from);
        match json.and_then(|json| replace_file(file, &json)) {
            Ok(()) => self.kept.unwritten = false,
            Err(error) => {
                tracing::error!(%error, "who signed in under this name was not written: if the server stops before the next sign-in, the first account to use the name keeps it");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;
    use proptest::prelude::*;

    const HERE: &str = "https://id.example.com";

    fn names(accounts: &Accounts) -> Names {
        accounts
            .lock()
            .now_or_never()
            .expect("nobody else has them")
    }

    /// Signs in while `held` are the names that open something. Whether the name was that account's already.
    fn sign_in(accounts: &Accounts, name: &str, sub: &str, held: &[&str]) -> Result<bool, Taken> {
        let mut names = names(accounts);
        let is_held = |name: &str| held.contains(&name);
        let already = names.take(name, sub, is_held, is_held)?;
        names.write();
        Ok(already)
    }

    fn data_dir() -> PathBuf {
        crate::server::test_support::temp_data_dir("accounts")
    }

    #[test]
    fn a_name_that_is_held_stays_with_its_first_account() {
        let accounts = Accounts::default();
        assert_eq!(sign_in(&accounts, "alice", "1", &["alice"]), Ok(false));
        assert_eq!(sign_in(&accounts, "alice", "2", &["alice"]), Err(Taken));
        assert_eq!(sign_in(&accounts, "alice", "1", &["alice"]), Ok(true));
        // Two names, one account: a person renamed at the provider.
        assert_eq!(sign_in(&accounts, "alicia", "1", &["alice"]), Ok(false));
    }

    #[test]
    fn a_name_that_nothing_holds_goes_to_the_account_that_uses_it() {
        let accounts = Accounts::default();
        assert_eq!(sign_in(&accounts, "alice", "1", &[]), Ok(false));
        assert_eq!(sign_in(&accounts, "alice", "2", &["bob"]), Ok(false));
        // Once a group has it, the account that has it now keeps it.
        assert_eq!(sign_in(&accounts, "alice", "1", &["alice"]), Err(Taken));
        assert_eq!(sign_in(&accounts, "alice", "2", &["alice"]), Ok(true));
    }

    #[test]
    fn who_goes_by_a_name_outlives_a_restart_and_another_issuer_is_confirmed() {
        let dir = data_dir();
        let held = ["alice"];
        let first = Accounts::open(&dir, HERE, None).unwrap();
        assert_eq!(sign_in(&first, "alice", "secret-sub", &held), Ok(false));
        let written = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(
            written.contains("alice") && !written.contains("secret-sub"),
            "{written}"
        );

        let again = Accounts::open(&dir, HERE, None).unwrap();
        assert_eq!(sign_in(&again, "alice", "2", &held), Err(Taken));

        let there = "https://id.example.org";
        for former in [None, Some(there), Some("https://id.example.net")] {
            let why = Accounts::open(&dir, there, former).err().unwrap();
            assert!(why.contains(&format!("OIDC_FORMER_ISSUER={HERE}")), "{why}");
        }
        let elsewhere = Accounts::open(&dir, there, Some(HERE)).unwrap();
        assert_eq!(sign_in(&elsewhere, "alice", "2", &held), Ok(false));
        // The former one left named does no harm: the accounts are those of the new one from now on.
        let again = Accounts::open(&dir, there, Some(HERE)).unwrap();
        assert_eq!(sign_in(&again, "alice", "1", &held), Err(Taken));
    }

    /// A team that is all there signs nobody new in: its own next sign-in is the one that writes.
    #[test]
    fn a_name_that_the_disk_refused_is_written_by_the_next_sign_in() {
        let dir = data_dir();
        let accounts = Accounts::open(&dir, HERE, None).unwrap();
        // A directory of that name: the file cannot be put there.
        let in_the_way = dir.join(FILE);
        std::fs::create_dir(&in_the_way).unwrap();
        assert_eq!(sign_in(&accounts, "alice", "1", &["alice"]), Ok(false));
        assert_eq!(sign_in(&accounts, "alice", "2", &["alice"]), Err(Taken));
        std::fs::remove_dir(&in_the_way).unwrap();
        assert_eq!(sign_in(&accounts, "alice", "1", &["alice"]), Ok(true));
        let again = Accounts::open(&dir, HERE, None).unwrap();
        assert_eq!(sign_in(&again, "alice", "2", &["alice"]), Err(Taken));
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
        sign_in(&accounts, "alice", "1", &[]).unwrap();
        let mode = std::fs::metadata(dir.join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn the_names_kept_are_bounded_and_those_held_or_used_last_stay() {
        let accounts = Accounts::default();
        let long_ago = |n: usize| Account {
            sub_sha256: Digest::of(b"1").to_string(),
            last_sign_in: n as u64,
        };
        let numbered = (0..MAX_ACCOUNTS).map(|n| (format!("user{n}"), long_ago(n)));
        names(&accounts).kept.names = numbered.collect();
        // The first of them is held, and the second one signs in again.
        let held = ["user0"];
        sign_in(&accounts, "user1", "1", &held).unwrap();
        for newcomer in ["one", "two"] {
            sign_in(&accounts, newcomer, "2", &held).unwrap();
        }
        let kept = names(&accounts).kept.names.clone();
        assert_eq!(kept.len(), MAX_ACCOUNTS);
        for (name, stays) in [
            ("user0", true),
            ("user1", true),
            ("user2", false),
            ("user3", false),
            ("user4", true),
            ("one", true),
        ] {
            assert_eq!(kept.contains_key(name), stays, "{name}");
        }
        assert_eq!(sign_in(&accounts, "user0", "2", &held), Err(Taken));
        // Someone is signed in under the oldest one: another account may take it, and it is not forgotten.
        let mut names = names(&accounts);
        let taken = names.take(
            "three",
            "2",
            |_| false,
            |name| ["user0", "user4"].contains(&name),
        );
        assert_eq!(taken, Ok(false));
        let kept = |name: &str| names.kept.names.contains_key(name);
        assert!(kept("user4") && !kept("user5"));
    }

    /// What happens to a server, name and account being numbers.
    #[derive(Debug, Clone)]
    enum Step {
        SignIn {
            name: usize,
            sub: usize,
            is_super_admin: bool,
        },
        /// Of the session that was opened so many sign-ins ago.
        SignOut(usize),
        /// A group takes the name in, or lets it go.
        Group(usize),
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            5 => (0usize..3, 0usize..3, proptest::bool::weighted(0.3)).prop_map(
                |(name, sub, is_super_admin)| Step::SignIn { name, sub, is_super_admin }
            ),
            2 => (0usize..6).prop_map(Step::SignOut),
            2 => (0usize..3).prop_map(Step::Group),
        ]
    }

    /// A session as the rule of decision 8 sees it.
    struct Open {
        secret: String,
        name: usize,
        sub: usize,
        is_super_admin: bool,
        lasts: bool,
    }

    proptest! {
        #![proptest_config(crate::test_seed::config(1024, 0xacc0_0475))]

        // The rule said over plain lists: another account than the one that had it last is refused a name of
        // SUPER_ADMINS, or one under which a super-admin is signed in, or, unless the provider makes a super-admin of
        // them, one that a group holds. Otherwise whoever comes has it, and the sessions of the others under it end.
        // Fewer steps than one name may have sessions: their bound is judged in `sessions`.
        #[test]
        fn who_is_let_in_and_whose_sessions_last_are_those_of_the_rule(
            steps in proptest::collection::vec(step(), 1..20),
            carol_is_named in proptest::bool::ANY,
            admins_the_group in proptest::array::uniform3(proptest::bool::ANY),
        ) {
            const NAMES: [&str; 3] = ["alice", "bob", "carol"];
            let (accounts, sessions) = (Accounts::default(), Sessions::default());
            let mut open: Vec<Open> = Vec::new();
            let super_admins: Vec<String> = carol_is_named.then(|| "carol".into()).into_iter().collect();
            let config = AuthConfig { super_admins, ..Default::default() };
            let group = Group {
                name: "team".into(),
                code: "team1".into(),
                admins: Vec::new(),
                members: Vec::new(),
                tables: Default::default(),
                situations: Vec::new(),
            };
            let mut in_a_group = [false; 3];
            let mut had_by = [None; 3];
            for step in steps {
                match step {
                    Step::Group(name) => in_a_group[name] ^= true,
                    Step::SignOut(ago) => {
                        if let Some(one) = open.iter_mut().rev().nth(ago) {
                            sessions.end(&one.secret);
                            one.lasts = false;
                        }
                    }
                    Step::SignIn { name, sub, is_super_admin } => {
                        let of_a_super_admin = |one: &Open| one.name == name && one.lasts && one.is_super_admin;
                        let by_right = open.iter().any(of_a_super_admin) || (carol_is_named && name == 2);
                        let held = by_right || (in_a_group[name] && !is_super_admin);
                        let refused = held && had_by[name].is_some_and(|had| had != sub);
                        let listed = |admins: bool| {
                            let listed = (0..3).filter(|n| in_a_group[*n] && admins_the_group[*n] == admins);
                            listed.map(|n| NAMES[n].to_string()).collect()
                        };
                        let groups = [Group { admins: listed(true), members: listed(false), ..group.clone() }];
                        let person = Person { username: NAMES[name].into(), is_super_admin };
                        let sub_there = format!("s-{sub}");
                        let let_in = names(&accounts).sign_in(person, &sub_there, &config, &groups, &sessions);
                        prop_assert_eq!(let_in.is_err(), refused);
                        if let Ok(secret) = let_in {
                            had_by[name] = Some(sub);
                            for one in open.iter_mut().filter(|one| one.name == name && one.sub != sub) {
                                one.lasts = false;
                            }
                            open.push(Open { secret: secret.unwrap(), name, sub, is_super_admin, lasts: true });
                        }
                    }
                }
                for one in &open {
                    let lasts = sessions.check(&one.secret).is_some();
                    prop_assert_eq!(lasts, one.lasts, "s-{} as {}", one.sub, NAMES[one.name]);
                }
            }
        }
    }
}
