//! The audit log (decision 9): one entry for each change applied to the configuration, to the API tokens and to the
//! TCP services. The store makes the entry from what there was and what there is, under the lock of the change; the task
//! that writes the configuration numbers it and writes it just before the text it goes with. So its order is the one of
//! the changes, and a handler has nothing to remember.
//!
//! `audit/` of the data directory holds one JSON object per line. Each file is named after the number of its first line,
//! and every line has one number, one more than the line before: where a line stands says its number, even when it
//! cannot be read any more. A file holds an eighth of `AUDIT_MAX_BYTES`, and the oldest goes when a new one needs room.
//!
//! Every change has its entry, whatever its author did before: a log that stops telling is no log. What an author may
//! take is the lines: one share of the log, the size of a file, which comes back in an hour (`Shares`). Past it, their
//! entries are short. An entry that the disk refused is counted in the next one.
//!
//! Who makes a change is known from the call, kept beside it while it runs (`acting`), as its language is. A change made
//! outside of one is the server's.
mod lines;

use super::{BackupDirs, MockStore, StoreError, saved};
use crate::auth::middleware::AuthUser;
use crate::auth::tokens::ApiToken;
use crate::i18n::{current, in_language};
use crate::models::{Group, MockConfig, Service};
#[cfg(feature = "tcp-mock")]
use crate::tcp::config::TcpService;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FILES: u64 = 8;
/// What the differences of one entry may take of a file, and its list of changes as much: an entry holds in a file.
const SHARE_OF_AN_ENTRY: u64 = 4;
/// What the address of a call keeps: the names in it are in the changes too.
const LONGEST_VIA: usize = 300;
/// What a name keeps.
const LONGEST_NAME: usize = 200;
/// What the list of changes takes in the entry of an author who took their share.
const SHORT_ENTRY: usize = 2 * 1024;
/// What a file holds at most, however large the log: a page reads one whole.
const LARGEST_FILE: u64 = 4 * 1024 * 1024;
/// What a page of entries may take, its last entry excepted.
const PAGE_BYTES: usize = 1024 * 1024;

tokio::task_local! {
    static ACTOR: RefCell<Arc<Actor>>;
}

/// Who makes the changes of a task, and by what.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Actor {
    pub who: Who,
    /// The call, as `PUT /api/services/orders`, or what changes the configuration without one.
    pub via: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum Who {
    User(String),
    Token(String),
    /// Authentication is off: the server knows nobody.
    Anonymous,
    Server,
}

impl Who {
    /// `known`: authentication is on, so that somebody called "anonymous" is somebody.
    pub fn of(user: &AuthUser, known: bool) -> Self {
        match &user.token {
            Some(token) => Self::Token(token.name.clone()),
            None if known => Self::User(user.username.clone()),
            None => Self::Anonymous,
        }
    }
}

/// Runs `work`, whose changes are those of `who`.
pub async fn acting<F: Future>(who: Who, mut via: String, work: F) -> F::Output {
    via.truncate(via.floor_char_boundary(LONGEST_VIA));
    let actor = RefCell::new(Arc::new(Actor { who, via }));
    ACTOR.scope(actor, work).await
}

/// From here on, the changes of `acting` are those of `who`: for what reads only under the lock of the configuration on
/// whose behalf it changes it.
pub fn signed_by(who: Who) {
    // Without `acting`, there is nobody to correct.
    let _ = ACTOR.try_with(|actor| Arc::make_mut(&mut actor.borrow_mut()).who = who);
}

/// `work`, to be given to another task, with the author and the language of this one.
pub fn as_now<F: Future>(work: F) -> impl Future<Output = F::Output> {
    ACTOR.scope(RefCell::new(actor()), in_language(current(), work))
}

fn actor() -> Arc<Actor> {
    let server = || {
        Arc::new(Actor {
            who: Who::Server,
            via: "server".into(),
        })
    };
    let here = ACTOR.try_with(|actor| actor.borrow().clone());
    here.unwrap_or_else(|_| server())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Service,
    Group,
    Token,
    #[cfg(feature = "tcp-mock")]
    TcpService,
}

/// One thing that has a name and a text, on one side of a change.
#[derive(Debug, Clone, PartialEq)]
pub struct Thing {
    pub kind: Kind,
    pub group: Option<String>,
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    name: String,
    did: Did,
    /// Its name before, when it has another one or is in another group.
    #[serde(skip_serializing_if = "Option::is_none")]
    was: Option<Named>,
    /// The lines that differ in the text of the configuration file.
    diff: String,
    /// The end of the lines is not there: they are longer than what the entry may take.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    cut: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Named {
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Did {
    Created,
    Changed,
    Removed,
}

/// An entry that waits for its number.
#[derive(Debug, Serialize)]
pub(super) struct Entry {
    at: String,
    who: Who,
    via: String,
    changes: Vec<Change>,
    /// How many more there are, which did not hold in the entry.
    #[serde(skip_serializing_if = "is_zero")]
    more: usize,
    /// The services or the groups are in another order.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    reordered: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// One service or group, before and after: `None` where there is none.
type Pair<'a, T> = (Option<&'a T>, Option<&'a T>);

/// What differs between two lists, and whether what is in both is in another order.
struct Paired<'a, T> {
    differing: Vec<Pair<'a, T>>,
    reordered: bool,
}

/// Pairs what has the same identity on both sides, then, when nothing came nor went in number, what stands at the same
/// place: a service renamed or moved. Only what differs is given, in the order of `after`, what is gone last.
fn paired<'a, T: PartialEq, K: Eq + std::hash::Hash>(
    before: &'a [T],
    after: &'a [T],
    edited: bool,
    identity: impl Fn(&'a T) -> K,
) -> Paired<'a, T> {
    let was: HashMap<K, usize> = before
        .iter()
        .enumerate()
        .map(|(at, one)| (identity(one), at))
        .collect();
    let mut left = vec![true; before.len()];
    let mut sources: Vec<Option<usize>> = after
        .iter()
        .map(|one| was.get(&identity(one)).copied())
        .collect();
    sources.iter().flatten().for_each(|at| left[*at] = false);
    if edited && before.len() == after.len() {
        for (at, source) in sources.iter_mut().enumerate() {
            if source.is_none() && left[at] {
                *source = Some(at);
                left[at] = false;
            }
        }
    }
    let reordered = !sources.iter().flatten().is_sorted();
    let there = after
        .iter()
        .zip(sources)
        .map(|(one, source)| (source.map(|at| &before[at]), Some(one)));
    let gone = before.iter().zip(left).filter(|(_, left)| *left);
    let all = there.chain(gone.map(|(one, _)| (Some(one), None)));
    Paired {
        differing: all.filter(|(was, is)| was != is).collect(),
        reordered,
    }
}

fn of_service(service: &Service) -> Thing {
    Thing {
        kind: Kind::Service,
        group: service.group_name.clone(),
        name: service.name.clone(),
        text: saved::text_of_service(service),
    }
}

fn of_group(group: &Group) -> Thing {
    Thing {
        kind: Kind::Group,
        group: None,
        name: group.name.clone(),
        text: saved::text_of_group(group),
    }
}

/// What a name keeps in an entry.
fn short(mut name: String) -> String {
    name.truncate(name.floor_char_boundary(LONGEST_NAME));
    name
}

impl Entry {
    fn new(
        audit: &Audit,
        things: impl Iterator<Item = (Option<Thing>, Option<Thing>)>,
        reordered: bool,
    ) -> Self {
        let actor = actor();
        let share = audit.place.file_bytes();
        let left = share.saturating_sub(audit.shares.taken(&actor.who, share)) as usize;
        let mut for_diffs = audit.place.room().min(left);
        let mut for_names = audit.place.room().min(left.max(SHORT_ENTRY));
        let (mut changes, mut more) = (Vec::new(), 0);
        for (was, is) in things {
            let Some(change) = Change::between(was, is, &mut for_diffs) else {
                continue;
            };
            let named = [Some(&change.name), change.group.as_ref()];
            let was = change.was.iter();
            let was = was.flat_map(|was| [Some(&was.name), was.group.as_ref()]);
            let names = named.into_iter().chain(was).flatten();
            let in_json = |name: &String| serde_json::to_string(name).map_or(0, |json| json.len());
            // The keys and the signs around the names.
            let length = 160 + names.map(in_json).sum::<usize>();
            match for_names.checked_sub(length) {
                Some(left) if more == 0 => {
                    for_names = left;
                    changes.push(change);
                }
                _ => more += 1,
            }
        }
        let entry = Self {
            at: now(),
            who: actor.who.clone(),
            via: actor.via.clone(),
            changes,
            more,
            reordered,
        };
        let length = serde_json::to_vec(&entry).map_or(0, |line| line.len());
        audit.shares.take(&actor.who, length as u64, share);
        entry
    }

    fn of_configuration(
        audit: &Audit,
        before: &MockConfig,
        after: &MockConfig,
        edited: bool,
    ) -> Self {
        let services = paired(&before.services, &after.services, edited, |s| {
            (s.group_name.as_deref(), s.name.as_str())
        });
        let groups = paired(&before.groups, &after.groups, edited, |g| g.name.as_str());
        let reordered = services.reordered || groups.reordered;
        let groups = groups
            .differing
            .into_iter()
            .map(|(was, is)| (was.map(of_group), is.map(of_group)));
        let services = services
            .differing
            .into_iter()
            .map(|(was, is)| (was.map(of_service), is.map(of_service)));
        Self::new(audit, groups.chain(services), reordered)
    }
}

impl Change {
    /// `None` when both sides say the same.
    fn between(was: Option<Thing>, is: Option<Thing>, room: &mut usize) -> Option<Self> {
        let did = match (&was, &is) {
            (None, Some(_)) => Did::Created,
            (Some(_), None) => Did::Removed,
            _ => Did::Changed,
        };
        if was == is {
            return None;
        }
        let text = |thing: &Option<Thing>| thing.as_ref().map(|one| one.text.clone());
        let (old, new) = (text(&was), text(&is));
        let lines::Written { text, cut } = lines::difference(
            old.as_deref().unwrap_or_default(),
            new.as_deref().unwrap_or_default(),
            room,
        );
        let renamed = match (&was, &is) {
            (Some(was), Some(is)) if (&was.group, &was.name) != (&is.group, &is.name) => {
                Some(Named {
                    group: was.group.clone().map(short),
                    name: short(was.name.clone()),
                })
            }
            _ => None,
        };
        let Thing {
            kind, group, name, ..
        } = is.or(was)?;
        Some(Self {
            kind,
            group: group.map(short),
            name: short(name),
            did,
            was: renamed,
            diff: text,
            cut,
        })
    }
}

fn now() -> String {
    crate::engine::format_millis(crate::engine::clock::now_ms(), "yyyy-MM-ddTHH:mm:ss.SSSZ")
}

/// The log of a store, for who makes the entries and who reads them.
#[derive(Debug, Clone)]
pub(super) struct Audit {
    pub(super) place: Place,
    shares: Arc<Shares>,
    /// Held while something that is not in the configuration changes, until its entry is on its way.
    outside: Arc<tokio::sync::Mutex<()>>,
}

impl Audit {
    pub(super) fn new(root: &Path, most: usize) -> Self {
        Self {
            place: Place {
                root: root.to_path_buf(),
                most: most as u64,
                reading: Arc::default(),
            },
            shares: Arc::default(),
            outside: Arc::default(),
        }
    }
}

const HOUR: Duration = Duration::from_secs(3600);

/// What each author took of the log, given back evenly, a share an hour, with when it was counted. An author who took it
/// whole still has an entry for each change, a short one without lines. Those who have it whole again are forgotten.
#[derive(Debug, Default)]
struct Shares(Mutex<HashMap<Who, (u64, Instant)>>);

impl Shares {
    /// What is left of `taken` after `since`.
    fn still(taken: u64, since: Duration, share: u64) -> u64 {
        let back = share as f64 * since.as_secs_f64() / HOUR.as_secs_f64();
        taken.saturating_sub(back as u64)
    }

    fn taken(&self, who: &Who, share: u64) -> u64 {
        let held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        held.get(who)
            .map_or(0, |(taken, at)| Self::still(*taken, at.elapsed(), share))
    }

    fn take(&self, who: &Who, bytes: u64, share: u64) {
        let now = Instant::now();
        let mut held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        held.retain(|_, (taken, at)| {
            *taken = Self::still(*taken, now - *at, share);
            *at = now;
            *taken > 0
        });
        // No more than the share: whatever its author wrote, it is whole again in an hour.
        let (taken, _) = held.entry(who.clone()).or_insert((0, now));
        *taken = (*taken + bytes).min(share);
    }
}

/// Where the log is kept, and how much of it.
#[derive(Debug, Clone)]
pub(super) struct Place {
    root: PathBuf,
    most: u64,
    /// Held to write an entry and to read a file: nobody reads half a line.
    reading: Arc<Mutex<()>>,
}

impl Place {
    /// Whether anything is kept: `AUDIT_MAX_BYTES=0` turns the log off.
    pub(super) fn is_kept(&self) -> bool {
        self.most > 0
    }

    /// The bytes that the differences of one entry may take, and its list of changes as many.
    fn room(&self) -> usize {
        (self.file_bytes() / SHARE_OF_AN_ENTRY) as usize
    }

    fn file_bytes(&self) -> u64 {
        (self.most / FILES).min(LARGEST_FILE)
    }

    fn dir(&self) -> Result<PathBuf, StoreError> {
        // Told by GET /api/health, which anyone may call: where the directory is stays in the log of the server.
        BackupDirs::created_under(&self.root, self.root.join("audit")).map_err(|e| {
            tracing::error!(error = %e, "the directory of the audit log cannot be used");
            StoreError::Io("the audit directory cannot be used (see the log of the server)".into())
        })
    }

    /// The files, the oldest first, with the number of their first entry and their length.
    fn files(&self) -> Result<Vec<Part>, StoreError> {
        if !self.root.join("audit").exists() {
            return Ok(Vec::new());
        }
        let mut parts: Vec<Part> = std::fs::read_dir(self.dir()?)
            .map_err(io)?
            .flatten()
            .filter_map(|entry| {
                let about = entry.metadata().ok().filter(|about| about.is_file())?;
                let name = entry.file_name();
                let first = name.to_str()?.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
                Some(Part {
                    first: first.parse().ok()?,
                    path: entry.path(),
                    length: about.len(),
                })
            })
            .collect();
        parts.sort_by_key(|part| part.first);
        Ok(parts)
    }
}

const PREFIX: &str = "audit-";
const SUFFIX: &str = ".jsonl";

#[derive(Debug)]
struct Part {
    first: u64,
    path: PathBuf,
    length: u64,
}

fn io(e: std::io::Error) -> StoreError {
    StoreError::Io(e.to_string())
}

/// The end of the log, for the one task that writes it.
pub(super) struct Writer {
    place: Place,
    /// The file that takes the next entry, and the number of that one. Read from the disk at the first entry, and after
    /// a write that failed, which may have left a part of a line.
    end: Option<End>,
    /// How many entries the disk refused since the last one written.
    missed: usize,
}

/// What a line says of its number.
#[derive(Deserialize)]
struct Given {
    seq: u64,
}

struct End {
    path: PathBuf,
    length: u64,
    next: u64,
}

impl Writer {
    pub(super) fn new(place: Place) -> Self {
        Self {
            place,
            end: None,
            missed: 0,
        }
    }

    pub(super) fn write(&mut self, entry: &Entry) -> Result<(), StoreError> {
        let reading = self.place.reading.clone();
        let _alone = reading.lock().unwrap_or_else(|e| e.into_inner());
        let written = self.append(entry);
        self.missed = match written {
            Ok(()) => 0,
            Err(_) => self.missed + 1,
        };
        written
    }

    /// An entry that fails leaves `self.end` empty: the disk says again where the log ends.
    fn append(&mut self, entry: &Entry) -> Result<(), StoreError> {
        #[derive(Serialize)]
        struct Numbered<'a> {
            seq: u64,
            #[serde(flatten)]
            entry: &'a Entry,
            /// The changes just before this one whose entry the disk refused.
            #[serde(skip_serializing_if = "is_zero")]
            missed: usize,
        }
        // Looked at each time: a link planted since the last entry is refused too.
        self.place.dir()?;
        let mut end = match self.end.take() {
            Some(end) => end,
            None => self.find_end()?,
        };
        let seq = end.next;
        let missed = self.missed;
        let mut line = serde_json::to_vec(&Numbered { seq, entry, missed })
            .map_err(|e| StoreError::Io(e.to_string()))?;
        line.push(b'\n');
        let length = line.len() as u64;
        // A file removed by hand is not made again under its name, which says the number of its first entry.
        let there = std::fs::symlink_metadata(&end.path).is_ok_and(|about| about.is_file());
        if end.length > 0 && (end.length + length > self.place.file_bytes() || !there) {
            end = self.new_file(seq)?;
        }
        let mut options = std::fs::File::options();
        // `create_new` follows no link.
        options.append(true).create_new(end.length == 0);
        let mut file = options.open(&end.path).map_err(io)?;
        if let Err(e) = file.write_all(&line) {
            // No half a line for an entry that is counted as missing. A disk that refuses this too leaves one, which
            // reads as an entry that cannot be read.
            let _ = file.set_len(end.length);
            return Err(io(e));
        }
        self.end = Some(End {
            length: end.length + length,
            next: seq + 1,
            ..end
        });
        Ok(())
    }

    /// Where the file of an earlier run stops. Its last line may have been cut by the stop: it is closed, and keeps its
    /// number.
    fn find_end(&self) -> Result<End, StoreError> {
        let Some(last) = self.place.files()?.pop() else {
            return self.new_file(1);
        };
        if last.length == 0 {
            std::fs::remove_file(&last.path).map_err(io)?;
            return self.new_file(last.first);
        }
        let held = std::fs::read(&last.path).map_err(io)?;
        // Lines taken out by hand: the numbers go on from the last one given, in a file where each line has its own again.
        let numbered = held
            .split(|byte| *byte == b'\n')
            .rev()
            .find_map(|line| serde_json::from_slice::<Given>(line).ok());
        let mut end = End {
            next: last.first + held.split_inclusive(|byte| *byte == b'\n').count() as u64,
            path: last.path,
            length: last.length,
        };
        if held.last().is_some_and(|byte| *byte != b'\n') {
            let mut file = std::fs::File::options()
                .append(true)
                .open(&end.path)
                .map_err(io)?;
            file.write_all(b"\n").map_err(io)?;
            end.length += 1;
        }
        match numbered {
            Some(last) if last.seq >= end.next => self.new_file(last.seq + 1),
            _ => Ok(end),
        }
    }

    /// The file whose first entry is `first`, once there is room for it.
    fn new_file(&self, first: u64) -> Result<End, StoreError> {
        let parts = self.place.files()?;
        let mut total: u64 = parts.iter().map(|part| part.length).sum();
        for part in parts {
            if total + self.place.file_bytes() <= self.place.most {
                break;
            }
            std::fs::remove_file(&part.path).map_err(io)?;
            tracing::info!(file = %part.path.display(), "the oldest entries of the audit log are removed past AUDIT_MAX_BYTES");
            total -= part.length;
        }
        Ok(End {
            path: self
                .place
                .dir()?
                .join(format!("{PREFIX}{first:012}{SUFFIX}")),
            length: 0,
            next: first,
        })
    }
}

/// Some entries, the latest first.
#[derive(Debug, Serialize)]
pub struct Page {
    pub entries: Vec<Box<serde_json::value::RawValue>>,
    /// The number to ask the entries before, `None` when there are none.
    pub before: Option<u64>,
    /// Whether the log is kept: not with `AUDIT_MAX_BYTES=0`.
    pub kept: bool,
}

/// What stands for a line that cannot be read.
#[derive(Serialize)]
struct Unreadable {
    seq: u64,
    unreadable: bool,
}

impl Place {
    /// At most `limit` entries, from the one before `before` down. Reads one file at a time, from its end.
    fn page(&self, before: u64, limit: usize) -> Result<Page, StoreError> {
        let mut page = Page {
            entries: Vec::new(),
            before: None,
            kept: self.is_kept(),
        };
        let mut room = PAGE_BYTES;
        for part in self.files()?.into_iter().rev() {
            if part.first >= before {
                continue;
            }
            // Removed since it was listed: with it goes all that is older.
            let Some(held) = self.read(&part.path)? else {
                break;
            };
            // Its first entry did not hold on the disk.
            if held.is_empty() {
                continue;
            }
            let lines: Vec<&[u8]> = held
                .strip_suffix(b"\n")
                .unwrap_or(&held)
                .split(|byte| *byte == b'\n')
                .collect();
            let numbered = lines.into_iter().enumerate();
            let numbered = numbered.map(|(at, line)| (part.first + at as u64, line));
            for (seq, line) in numbered.rev().filter(|(seq, _)| *seq < before) {
                if room == 0 || page.entries.len() == limit {
                    page.before = Some(seq + 1);
                    return Ok(page);
                }
                room = room.saturating_sub(line.len());
                page.entries.push(readable(seq, line)?);
            }
        }
        Ok(page)
    }
}

fn readable(seq: u64, line: &[u8]) -> Result<Box<serde_json::value::RawValue>, StoreError> {
    serde_json::from_slice(line)
        .or_else(|_| {
            serde_json::value::to_raw_value(&Unreadable {
                seq,
                unreadable: true,
            })
        })
        .map_err(|e| StoreError::Io(e.to_string()))
}

impl Place {
    /// The bytes of a file of the log, `None` when it is gone.
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, StoreError> {
        let _alone = self.reading.lock().unwrap_or_else(|e| e.into_inner());
        match std::fs::read(path) {
            Ok(held) => Ok(Some(held)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io(e)),
        }
    }
}

impl MockStore {
    pub async fn record_token(&self, was: Option<&ApiToken>, is: Option<&ApiToken>) {
        let thing = |token: &ApiToken| Thing {
            kind: Kind::Token,
            group: None,
            name: token.name.clone(),
            text: yaml_serde::to_string(token).unwrap_or_default(),
        };
        self.record(was.map(thing), is.map(thing)).await;
    }

    #[cfg(feature = "tcp-mock")]
    pub async fn record_tcp(&self, before: &[TcpService], after: &[TcpService]) {
        let thing = |service: &TcpService| Thing {
            kind: Kind::TcpService,
            group: None,
            name: service.name.clone(),
            text: yaml_serde::to_string(service).unwrap_or_default(),
        };
        for (was, is) in paired(before, after, true, |s| s.name.as_str()).differing {
            self.record(was.map(thing), is.map(thing)).await;
        }
    }

    /// Writes the change of something that the store does not hold (an API token, a TCP service).
    async fn record(&self, was: Option<Thing>, is: Option<Thing>) {
        if self.audit.place.is_kept() && was != is {
            let slot = self.writer.room().await;
            let entry = Entry::new(&self.audit, std::iter::once((was, is)), false);
            slot.send(self.path.clone(), None, Some(entry));
        }
    }

    /// Taken before changing something that is not in the configuration (an API token, a TCP service), and held until its
    /// entry is given: the log tells these changes in their order, and a stop waits for them (`flush`).
    pub async fn changing_outside(&self) -> tokio::sync::OwnedMutexGuard<()> {
        self.audit.outside.clone().lock_owned().await
    }

    /// The entry of a change of the configuration, `None` when none is kept. To be asked for with a place in the queue, as
    /// it counts what its author takes. `edited`: a change of some of what is there, where what has another name at the
    /// same place was renamed; of another configuration put in its place, it is something else.
    pub(super) fn entry(
        &self,
        before: &MockConfig,
        after: &MockConfig,
        edited: bool,
    ) -> Option<Entry> {
        let kept = self.audit.place.is_kept() && before != after;
        kept.then(|| Entry::of_configuration(&self.audit, before, after, edited))
    }

    /// At most `limit` entries of the log older than `before`, the latest first, those of the changes made so far
    /// included.
    pub async fn audit_page(&self, before: Option<u64>, limit: usize) -> Result<Page, StoreError> {
        self.flush().await;
        let place = self.audit.place.clone();
        let read =
            tokio::task::spawn_blocking(move || place.page(before.unwrap_or(u64::MAX), limit));
        read.await.map_err(|e| StoreError::Io(e.to_string()))?
    }

    /// The whole log, the oldest entry first, one file at a time.
    pub async fn audit_lines(
        &self,
    ) -> Result<impl futures_util::Stream<Item = Result<Vec<u8>, StoreError>> + use<>, StoreError>
    {
        self.flush().await;
        let place = self.audit.place.clone();
        let files = tokio::task::spawn_blocking(move || place.files());
        let files = files.await.map_err(|e| StoreError::Io(e.to_string()))??;
        Ok(futures_util::stream::unfold(
            (self.audit.place.clone(), files.into_iter()),
            |(place, mut files)| async move {
                loop {
                    let (part, reader) = (files.next()?, place.clone());
                    let held = tokio::task::spawn_blocking(move || reader.read(&part.path)).await;
                    match held.map_err(|e| StoreError::Io(e.to_string())) {
                        Ok(Ok(None)) => continue,
                        Ok(Ok(Some(held))) => return Some((Ok(held), (place, files))),
                        Ok(Err(e)) | Err(e) => {
                            return Some((Err(e), (place, Vec::new().into_iter())));
                        }
                    }
                }
            },
        ))
    }
}

#[cfg(test)]
mod tests;
