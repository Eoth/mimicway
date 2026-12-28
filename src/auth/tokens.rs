//! API tokens: how a script or a CI job calls the management API without the credentials of a person.
//!
//! A super-admin creates one with a scope and an end; its secret is shown once, and only its SHA-256 is kept (the
//! secret is 256 random bits: there is nothing for a slow hash to protect). They live in a file of their own in the data
//! directory: neither an export nor a backup of the configuration holds them, and restoring one revives none.
//!
//! What a token may do is `AuthUser` (`auth::middleware`), as for a person, with less in two ways: a token never manages
//! the tokens, nor a group itself (its name, its members), so that whoever steals one keeps nothing past its end.
//!
//! A token names its groups, and anyone may create a group: one whose group goes loses it at once (`follow`), so that
//! it never opens a group created later under that name.
use crate::models::MockConfig;
use crate::store::{ConfigChange, Digest};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What a secret starts with: the middleware tells it from the token of a person, and a scanner of leaked secrets finds it.
pub const PREFIX: &str = "mimicway_";
pub const MAX_TOKENS: usize = 200;
pub const MAX_DAYS: u64 = 366;
const FILE: &str = "api-tokens.json";
const SECRET_BYTES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Reads what a member of its groups reads.
    Read,
    /// Changes what its groups hold: services, tables, situations.
    Write,
    /// Everything a super-admin may do, the tokens aside.
    Admin,
}

/// A token as it is listed: everything but its secret.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApiToken {
    pub name: String,
    pub scope: Scope,
    /// Empty for an admin token.
    pub groups: Vec<String>,
    pub created_by: String,
    /// In milliseconds since the epoch, like the next one.
    pub created_at: u64,
    pub expires_at: u64,
}

impl ApiToken {
    pub fn new(
        name: String,
        scope: Scope,
        groups: Vec<String>,
        created_by: String,
        days: u64,
    ) -> Self {
        let created_at = now_ms();
        let life = Duration::from_secs(days.min(MAX_DAYS) * 24 * 60 * 60);
        Self {
            name,
            scope,
            groups,
            created_by,
            created_at,
            expires_at: created_at + life.as_millis() as u64,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    token: ApiToken,
    sha256: String,
}

/// Why a secret opens nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Unknown,
    Expired,
}

/// Why a token is not created.
#[derive(Debug, PartialEq, Eq)]
pub enum NotCreated {
    NameTaken,
    TooMany,
}

#[derive(Default)]
struct Inner {
    /// `None` keeps them in memory only, for tests.
    file: Option<PathBuf>,
    kept: RwLock<Vec<Kept>>,
    /// Held while the file is written, from the reading of what it will hold: the last write holds the last change.
    writing: Mutex<()>,
}

#[derive(Clone, Default)]
pub struct ApiTokens(Arc<Inner>);

impl ApiTokens {
    /// Reads the tokens of a data directory. A file that cannot be read stops the server: starting without the tokens
    /// would write that over them at the first change.
    pub fn open(data_dir: &Path, config: &MockConfig) -> Result<Self, String> {
        let file = data_dir.join(FILE);
        let said = |why: &dyn std::fmt::Display| {
            format!("cannot read the API tokens from {}: {why}", file.display())
        };
        let kept: Vec<Kept> = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| said(&e))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(said(&e)),
        };
        let tokens = Self(Arc::new(Inner {
            file: Some(file),
            kept: RwLock::new(kept),
            writing: Mutex::default(),
        }));
        // The configuration may have been changed by hand while the server was stopped.
        tokens.follow(&ConfigChange::Replaced(config));
        Ok(tokens)
    }

    pub fn list(&self) -> Vec<ApiToken> {
        let kept = self.0.kept.read().unwrap_or_else(|e| e.into_inner());
        kept.iter().map(|one| one.token.clone()).collect()
    }

    /// Adds a token and gives its secret, once it is on the disk.
    pub fn create(&self, token: ApiToken) -> std::io::Result<Result<String, NotCreated>> {
        let mut secret = [0; SECRET_BYTES];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut secret)
            .map_err(|_| std::io::Error::other("the system gives no random numbers"))?;
        let secret: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
        let secret = format!("{PREFIX}{secret}");
        let name = token.name.clone();
        {
            let mut kept = self.0.kept.write().unwrap_or_else(|e| e.into_inner());
            if kept.iter().any(|one| one.token.name == token.name) {
                return Ok(Err(NotCreated::NameTaken));
            }
            if kept.len() >= MAX_TOKENS {
                return Ok(Err(NotCreated::TooMany));
            }
            let sha256 = Digest::of(secret.as_bytes()).to_string();
            kept.push(Kept { token, sha256 });
        }
        if let Err(error) = self.write() {
            // Nobody has its secret: it goes.
            let mut kept = self.0.kept.write().unwrap_or_else(|e| e.into_inner());
            kept.retain(|one| one.token.name != name);
            return Err(error);
        }
        Ok(Ok(secret))
    }

    /// Forgets a token: from now on in memory, and once this returns on the disk too. `false` when there is none.
    pub fn revoke(&self, name: &str) -> std::io::Result<bool> {
        let was_there = {
            let mut kept = self.0.kept.write().unwrap_or_else(|e| e.into_inner());
            let before = kept.len();
            kept.retain(|one| one.token.name != name);
            kept.len() < before
        };
        // Written even when it was gone from the memory: trying again after an error of the disk ends the revocation.
        self.write()?;
        Ok(was_there)
    }

    /// The token this secret opens.
    pub fn check(&self, secret: &str) -> Result<ApiToken, Refused> {
        let sha256 = Digest::of(secret.as_bytes()).to_string();
        let kept = self.0.kept.read().unwrap_or_else(|e| e.into_inner());
        let mut kept = kept.iter();
        let found = kept
            .find(|one| one.sha256 == sha256)
            .ok_or(Refused::Unknown)?;
        if now_ms() >= found.token.expires_at {
            return Err(Refused::Expired);
        }
        Ok(found.token.clone())
    }

    /// Follows the groups (`MockStore::on_change`): a group renamed is so in the tokens, and one that is gone leaves
    /// them.
    pub fn follow(&self, change: &ConfigChange<'_>) {
        let (after, renamed) = match change {
            ConfigChange::Replaced(after) => (after, HashMap::new()),
            ConfigChange::Edited { before, after } => (after, renamed(before, after)),
        };
        let groups: HashSet<&str> = after.groups.iter().map(|g| g.name.as_str()).collect();
        let mut changed = false;
        {
            let mut kept = self.0.kept.write().unwrap_or_else(|e| e.into_inner());
            for one in kept.iter_mut() {
                let now = one.token.groups.iter();
                let now = now.map(|name| renamed.get(name.as_str()).copied().unwrap_or(name));
                let now: Vec<String> = now
                    .filter(|name| groups.contains(name))
                    .map(String::from)
                    .collect();
                if now != one.token.groups {
                    one.token.groups = now;
                    changed = true;
                }
            }
        }
        if !changed {
            return;
        }
        let tokens = self.clone();
        let write = move || {
            if let Err(error) = tokens.write() {
                tracing::error!(%error, "the API tokens were not written: a group they lost may come back at the next start");
            }
        };
        // The change of the configuration does not wait for the disk.
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(write)),
            Err(_) => write(),
        }
    }

    fn write(&self) -> std::io::Result<()> {
        let Some(file) = &self.0.file else {
            return Ok(());
        };
        let _one_at_a_time = self.0.writing.lock().unwrap_or_else(|e| e.into_inner());
        let json = {
            let kept = self.0.kept.read().unwrap_or_else(|e| e.into_inner());
            serde_json::to_vec_pretty(&*kept)?
        };
        let writing = file.with_extension("json.tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut new = options.open(&writing)?;
        new.write_all(&json)?;
        new.sync_all()?;
        std::fs::rename(&writing, file)?;
        // Without it, a power cut could bring back a token that was revoked.
        #[cfg(unix)]
        if let Some(dir) = file.parent() {
            std::fs::File::open(dir)?.sync_all()?;
        }
        Ok(())
    }
}

/// The groups that have another name, by the one they had: `PUT /groups/{name}` leaves the others where they are.
fn renamed<'a>(before: &'a MockConfig, after: &'a MockConfig) -> HashMap<&'a str, &'a str> {
    if before.groups.len() != after.groups.len() {
        return HashMap::new();
    }
    let pairs = before.groups.iter().zip(&after.groups);
    pairs
        .filter(|(was, is)| was.name != is.name)
        .map(|(was, is)| (was.name.as_str(), is.name.as_str()))
        .collect()
}

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_millis() as u64
}

#[cfg(test)]
mod tests;
