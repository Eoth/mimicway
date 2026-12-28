//! What the system is asked to tell of the files: each directory that is read, and each name on the way to one of them
//! or to the target of a link, whose directory is watched for it. So a change is seen wherever it is made: in a file, in
//! what a link leads to, in a link turned to something else, in a directory taken away and put back.
//!
//! Everything is watched before it is read, so that a change falls either before the reading or in what the system tells.
use super::{FILES, Kind, MAX_DEPTH, Place, entries_of, is_of_mocks};
use notify::event::{AccessKind, AccessMode};
use notify::{ErrorKind, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

/// As many links one after the other as Linux follows.
const MAX_LINKS: usize = 40;

/// What an event has to be about: the directories watched for a name see others change (`/tmp`, a home directory).
#[derive(Default)]
struct Wanted {
    /// Those of the mocks, where only what is read counts: a log that the server itself writes there would have it read
    /// them for ever.
    directories: HashSet<PathBuf>,
    /// The one of the files that rules answer with, whatever their names.
    answers: Option<PathBuf>,
    names: HashSet<PathBuf>,
}

impl Wanted {
    fn has(&self, path: &Path) -> bool {
        if self.names.contains(path) || self.directories.contains(path) {
            return true;
        }
        let (Some(holder), Some(name)) = (path.parent(), path.file_name()) else {
            return false;
        };
        if name.as_encoded_bytes().starts_with(b".") {
            return false;
        }
        self.answers.as_deref() == Some(holder)
            || self.directories.contains(holder) && (is_of_mocks(name) || path.is_dir())
    }
}

/// Whether something may have changed: reading a file is an event as well, and ours would never end.
fn changes(kind: EventKind) -> bool {
    match kind {
        EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
        EventKind::Access(_) => false,
        _ => true,
    }
}

pub(super) struct Watching {
    watcher: RecommendedWatcher,
    wanted: Arc<Mutex<Wanted>>,
    watched: HashSet<PathBuf>,
    refused: Option<String>,
}

impl Watching {
    /// `tell` is called at each change, from a thread of its own.
    pub fn new(tell: impl Fn() + Send + 'static) -> notify::Result<Self> {
        let wanted = Arc::new(Mutex::new(Wanted::default()));
        let of_events = wanted.clone();
        let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            let about_them = event.map_or(true, |event| {
                let wanted = of_events.lock().unwrap_or_else(|e| e.into_inner());
                event.need_rescan()
                    || changes(event.kind) && event.paths.iter().any(|path| wanted.has(path))
            });
            if about_them {
                tell();
            }
        })?;
        Ok(Self {
            watcher,
            wanted,
            watched: HashSet::new(),
            refused: None,
        })
    }

    /// Watches what the directory leads to now, in place of what is watched, or says why some of it is not: what is
    /// watched is a directory, not its name, and the one of that name may be another one by now.
    pub fn again(&mut self, place: &Place) -> Result<(), String> {
        for path in std::mem::take(&mut self.watched) {
            // Gone already, when its directory is.
            let _ = self.watcher.unwatch(&path);
        }
        *self.wanted() = Wanted::default();
        self.refused = None;
        match std::path::absolute(&place.directory) {
            Ok(whole) => {
                let real = self.way_to(&whole);
                self.tree(place, &real, 0);
            }
            Err(e) => self.refused = Some(e.to_string()),
        }
        self.refused.take().map_or(Ok(()), Err)
    }

    fn wanted(&self) -> std::sync::MutexGuard<'_, Wanted> {
        self.wanted.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the changes of `directory` are told. When they are not because nothing is there, or because nobody may
    /// list it, what that hides is for the caller to judge.
    fn watch(&mut self, directory: &Path) -> bool {
        if self.watched.contains(directory) {
            return true;
        }
        if let Err(e) = self.watcher.watch(directory, RecursiveMode::NonRecursive) {
            let expected = match &e.kind {
                ErrorKind::PathNotFound => true,
                ErrorKind::Io(e) => matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound
                        | std::io::ErrorKind::PermissionDenied
                        | std::io::ErrorKind::NotADirectory
                ),
                _ => false,
            };
            if !expected {
                self.refused.get_or_insert(e.to_string());
            }
            return false;
        }
        self.watched.insert(directory.to_path_buf())
    }

    /// Watches every name on the way to `path`, through the links there are, and gives the path without them, whether or
    /// not something is there.
    fn way_to(&mut self, path: &Path) -> PathBuf {
        let parts = |path: &Path| -> Vec<OsString> {
            let parts = path.components().rev();
            parts.map(|one| one.as_os_str().to_os_string()).collect()
        };
        let (mut at, mut left, mut links) = (PathBuf::new(), parts(path), 0);
        while let Some(part) = left.pop() {
            match Path::new(&part).components().next() {
                Some(Component::Normal(name)) => {
                    let holder = at.clone();
                    at.push(name);
                    self.wanted().names.insert(at.clone());
                    let told = self.watch(&holder);
                    let to = std::fs::read_link(&at);
                    // A directory may be gone through and not listed, nor watched: a home often is. What it holds stays
                    // where it is, but for a link, which is there to be turned, and for what is not there yet.
                    if !told && holder.is_dir() && (to.is_ok() || !at.exists()) {
                        let holder = holder.display();
                        self.refused
                            .get_or_insert(format!("{holder} cannot be listed"));
                    }
                    if links < MAX_LINKS
                        && let Ok(to) = to
                    {
                        links += 1;
                        at.pop();
                        left.extend(parts(&to));
                    }
                }
                Some(Component::ParentDir) => {
                    at.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => at.push(&part),
                Some(Component::CurDir) | None => {}
            }
        }
        at
    }

    fn tree(&mut self, place: &Place, directory: &Path, depth: usize) {
        self.wanted().directories.insert(directory.to_path_buf());
        self.watch(directory);
        if depth == 0 {
            self.answers(&directory.join(FILES));
        }
        for one in entries_of(directory).unwrap_or_default() {
            let path = directory.join(&one.name);
            match one.kind {
                _ if depth == 0 && one.name == FILES => {}
                Kind::Directory if depth < MAX_DEPTH && !place.is_data(&path) => {
                    self.tree(place, &path, depth + 1);
                }
                Kind::Link if is_of_mocks(&one.name) => {
                    self.way_to(&path);
                }
                _ => {}
            }
        }
    }

    /// Watches the files that rules answer with, in a directory that may be a link to one, or not be there yet.
    fn answers(&mut self, directory: &Path) {
        let real = self.way_to(directory);
        self.wanted().answers = Some(real.clone());
        self.watch(&real);
        for one in entries_of(&real).unwrap_or_default() {
            if matches!(one.kind, Kind::Link) {
                self.way_to(&real.join(&one.name));
            }
        }
    }
}
