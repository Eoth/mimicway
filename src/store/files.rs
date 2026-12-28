//! The files that rules answer with (`BodyFile`): `DATA_PATH/files`, each under the SHA-256 of its bytes, so that a file
//! is never changed, two rules share one, and a rule that names it says all there is to know.
//!
//! A file no rule names any more goes when the room is needed, not before: a backup may name it, a form may be about to.
//! So a new file past `MAX_FILES_BYTES` first removes the files that neither the configuration nor a backup names, those
//! of the last hour excepted.
//!
//! A file is read from the disk a piece at a time, and opened for each: a client that reads slowly, or no more, holds
//! one piece in memory and no open file.
use super::{BackupDirs, MockStore, StoreError};
use crate::i18n::tr;
use crate::models::MockConfig;
use axum::body::Bytes;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The largest file, and so the largest body of `POST /api/files`: what a mocked service reads of a request.
pub const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;
/// What a file is read by.
pub const PIECE: usize = 64 * 1024;
/// The least a file takes on the disk: files of one byte have a bound too.
const BLOCK: u64 = 4096;
/// What a file of that length takes of `MAX_FILES_BYTES`.
pub fn room_taken(length: u64) -> u64 {
    length.max(BLOCK)
}

/// How long a file stays that nothing names yet.
const UNNAMED_FOR: Duration = Duration::from_secs(3600);
const DIGEST_BYTES: usize = 32;

/// The name of a file: the SHA-256 of its bytes, in lower-case hexadecimal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Digest([u8; DIGEST_BYTES]);

impl Digest {
    pub fn of(bytes: &[u8]) -> Self {
        let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
        let mut own = [0; DIGEST_BYTES];
        own.copy_from_slice(digest.as_ref());
        Self(own)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let (pairs, []) = text.as_bytes().as_chunks::<2>() else {
            return None;
        };
        if pairs.len() != DIGEST_BYTES {
            return None;
        }
        let digit = |letter: u8| match letter {
            b'0'..=b'9' => Some(letter - b'0'),
            b'a'..=b'f' => Some(letter - b'a' + 10),
            _ => None,
        };
        let mut own = [0; DIGEST_BYTES];
        for (byte, pair) in own.iter_mut().zip(pairs) {
            *byte = digit(pair[0])? * 16 + digit(pair[1])?;
        }
        Some(Self(own))
    }
}

impl std::fmt::Display for Digest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// A file kept here, to be read a piece at a time.
#[derive(Clone, Debug)]
pub struct StoredFile {
    path: PathBuf,
    length: usize,
}

impl StoredFile {
    pub fn length(&self) -> usize {
        self.length
    }

    /// The bytes from `from` to `to`, which are at most `PIECE` apart.
    pub async fn read(&self, from: usize, to: usize) -> std::io::Result<Bytes> {
        let path = self.path.clone();
        let read = tokio::task::spawn_blocking(move || {
            let mut file = std::fs::File::open(path)?;
            file.seek(SeekFrom::Start(from as u64))?;
            let mut piece = vec![0; to - from];
            file.read_exact(&mut piece)?;
            Ok(Bytes::from(piece))
        });
        read.await.map_err(std::io::Error::other)?
    }
}

/// One file is written at a time, so that two of them do not both take the last room.
#[derive(Clone, Default)]
pub(super) struct Writing(Arc<tokio::sync::Mutex<()>>);

impl MockStore {
    fn files_dir(&self) -> PathBuf {
        self.root.join("files")
    }

    /// The file named `digest`, when it is here: a configuration brought from elsewhere may name one that is not.
    pub async fn stored_file(&self, digest: Digest) -> Option<StoredFile> {
        let path = self.files_dir().join(digest.to_string());
        let found = tokio::task::spawn_blocking(move || {
            let about = std::fs::metadata(&path).ok().filter(|one| one.is_file())?;
            let length = about.len() as usize;
            Some(StoredFile { path, length })
        });
        found.await.ok()?
    }

    /// Keeps a file, on the disk before its name is given.
    pub async fn keep_file(&self, bytes: Bytes) -> Result<Digest, StoreError> {
        self.check_writable()?;
        let _one_at_a_time = self.writing.0.lock().await;
        let store = self.clone();
        let kept = tokio::task::spawn_blocking(move || {
            let dir = store.own_files_dir()?;
            store.make_room(&dir, Digest::of(&bytes), bytes.len() as u64)?;
            Self::keep_file_in(&dir, &bytes)
        });
        kept.await.map_err(|e| StoreError::Io(e.to_string()))?
    }

    /// Keeps the files that come with a configuration read from files, which hold in `MAX_FILES_BYTES` together, and
    /// removes those that neither it, nor the one in force, nor the saved ones name: there is no more here than the files
    /// of these three.
    pub(crate) async fn keep_files_of_mocks(
        &self,
        wanted: HashSet<Digest>,
        new: Vec<Bytes>,
    ) -> Result<(), StoreError> {
        if new.is_empty() && !self.files_dir().exists() {
            return Ok(());
        }
        let _one_at_a_time = self.writing.0.lock().await;
        let in_force = self.snapshot().await;
        let store = self.clone();
        let kept = tokio::task::spawn_blocking(move || {
            let dir = store.own_files_dir()?;
            // `MOCKS_DIR` may be the data directory, or lead to it: these files are then those that the user wrote.
            let theirs = store.source.as_ref().is_some_and(|source| {
                std::fs::canonicalize(source.directory.join("files")).is_ok_and(|one| one == dir)
            });
            if !theirs {
                let mut named = store.named_files()?;
                named.extend(wanted);
                named.extend(named_by(&in_force));
                for (other, path, _) in files_in(&dir)? {
                    if !named.contains(&other) {
                        std::fs::remove_file(path).map_err(io)?;
                    }
                }
            }
            for bytes in new {
                Self::keep_file_in(&dir, &bytes)?;
            }
            Ok(())
        });
        kept.await.map_err(|e| StoreError::Io(e.to_string()))?
    }

    fn own_files_dir(&self) -> Result<PathBuf, StoreError> {
        BackupDirs::created_under(&self.root, self.files_dir())
    }

    fn keep_file_in(dir: &Path, bytes: &[u8]) -> Result<Digest, StoreError> {
        let digest = Digest::of(bytes);
        // Written again when it is already here: its hour starts anew.
        let writing = dir.join(".writing");
        let mut file = std::fs::File::create(&writing).map_err(io)?;
        file.write_all(bytes).map_err(io)?;
        file.sync_all().map_err(io)?;
        std::fs::rename(&writing, dir.join(digest.to_string())).map_err(io)?;
        Ok(digest)
    }

    fn make_room(&self, dir: &Path, digest: Digest, length: u64) -> Result<(), StoreError> {
        let mut others = files_in(dir)?;
        others.retain(|one| one.0 != digest);
        let room = self.quotas.files_bytes as u64;
        let mut total = room_taken(length)
            + others
                .iter()
                .map(|one| room_taken(one.2.len()))
                .sum::<u64>();
        if total <= room {
            return Ok(());
        }
        // No rule can name a file while it goes. The configuration in memory may be ahead of its file, for as long as the
        // disk refuses it.
        let config = self.config.blocking_read();
        let mut named = self.named_files()?;
        named.extend(named_by(&config));
        for (other, path, about) in others {
            let recent = about
                .modified()
                .is_ok_and(|at| at.elapsed().is_ok_and(|since| since < UNNAMED_FOR));
            if named.contains(&other) || recent {
                continue;
            }
            std::fs::remove_file(&path).map_err(io)?;
            tracing::info!(file = %other, "file removed: no rule and no backup names it");
            total -= room_taken(about.len());
        }
        drop(config);
        if total <= room {
            return Ok(());
        }
        Err(StoreError::OverQuota(tr(
            "With this file, the files of the rules would take {0} bytes, over the limit of {1} (MAX_FILES_BYTES). A file that was replaced goes an hour after it was sent, once no backup names it.",
            &[&total, &room],
        )))
    }

    /// The files that the configuration and its backups name, read from their text: a backup of an older format counts
    /// as well.
    fn named_files(&self) -> Result<HashSet<Digest>, StoreError> {
        let dirs = BackupDirs::open(&self.root, &self.path)?;
        let mut texts: Vec<PathBuf> = dirs.config_file.into_iter().collect();
        for dir in [&dirs.backups, &dirs.protected] {
            let entries = std::fs::read_dir(dir).map_err(io)?.flatten();
            texts.extend(entries.map(|one| one.path()).filter(|path| path.is_file()));
        }
        let mut named = HashSet::new();
        for text in texts {
            let read = std::fs::read(&text)
                .map_err(|e| StoreError::Io(format!("{} cannot be read: {e}", text.display())))?;
            digests_in(&read, &mut named);
        }
        Ok(named)
    }
}

fn io(e: std::io::Error) -> StoreError {
    StoreError::Io(e.to_string())
}

/// The files kept in `dir`, with what the disk says of each.
fn files_in(dir: &Path) -> Result<Vec<(Digest, PathBuf, std::fs::Metadata)>, StoreError> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(io)?.flatten() {
        let named = entry.file_name().to_str().and_then(Digest::parse);
        if let (Some(named), Ok(about)) = (named, entry.metadata()) {
            found.push((named, entry.path(), about));
        }
    }
    Ok(found)
}

/// The files that the rules of a configuration answer with.
fn named_by(config: &MockConfig) -> impl Iterator<Item = Digest> {
    let rules = config.services.iter().flat_map(|service| &service.rules);
    let responses = rules.flat_map(|rule| {
        let others = rule.scenarios.iter().map(|one| &one.response);
        others.chain([&rule.response])
    });
    let files = responses.filter_map(|response| response.file.as_ref());
    files.filter_map(|file| Digest::parse(&file.sha256))
}

/// Every word of `text` that can be the name of a file.
fn digests_in(text: &[u8], found: &mut HashSet<Digest>) {
    let words = text.split(|byte| !byte.is_ascii_alphanumeric());
    let digests = words.filter_map(|word| Digest::parse(std::str::from_utf8(word).ok()?));
    found.extend(digests);
}

#[cfg(test)]
mod tests;
