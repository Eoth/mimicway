//! What the system is asked to tell of the files: each directory that is read, and each name on the way to one of them
//! or to the target of a link, whose directory is watched for it. So a change is seen wherever it is made: in a file, in
//! what a link leads to, in a link turned to something else, in a directory taken away and put back.
//!
//! Everything is watched before it is read, so that a change falls either before the reading or in what the system tells.
use super::{FILES, Kind, MAX_DEPTH, entries_of};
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
    directories: HashSet<PathBuf>,
    names: HashSet<PathBuf>,
}

impl Wanted {
    fn has(&self, path: &Path) -> bool {
        let hidden = || {
            let name = path.file_name().unwrap_or_default();
            name.as_encoded_bytes().starts_with(b".")
        };
        self.names.contains(path)
            || self.directories.contains(path)
            || path
                .parent()
                .is_some_and(|one| self.directories.contains(one))
                && !hidden()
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
                // Reading a file is an event as well: ours would never end.
                !matches!(event.kind, EventKind::Access(_))
                    && (event.need_rescan() || event.paths.iter().any(|path| wanted.has(path)))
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

    /// Watches what `directory` leads to now, in place of what is watched, or says why some of it is not: what is
    /// watched is a directory, not its name, and the one of that name may be another one by now.
    pub fn again(&mut self, directory: &Path) -> Result<(), String> {
        for path in std::mem::take(&mut self.watched) {
            // Gone already, when its directory is.
            let _ = self.watcher.unwatch(&path);
        }
        *self.wanted() = Wanted::default();
        self.refused = None;
        match std::path::absolute(directory) {
            Ok(whole) => {
                let real = self.way_to(&whole);
                self.tree(&real, &real, 0);
            }
            Err(e) => self.refused = Some(e.to_string()),
        }
        self.refused.take().map_or(Ok(()), Err)
    }

    fn wanted(&self) -> std::sync::MutexGuard<'_, Wanted> {
        self.wanted.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn watch(&mut self, directory: &Path) {
        if !self.watched.insert(directory.to_path_buf()) {
            return;
        }
        if let Err(e) = self.watcher.watch(directory, RecursiveMode::NonRecursive) {
            // Nothing there yet: the directory above tells when there is. Nobody may read it: nothing in it is read
            // either.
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
        }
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
                    self.watch(&holder);
                    if links < MAX_LINKS
                        && let Ok(to) = std::fs::read_link(&at)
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

    fn tree(&mut self, root: &Path, directory: &Path, depth: usize) {
        self.wanted().directories.insert(directory.to_path_buf());
        self.watch(directory);
        let answers =
            directory != root && directory.parent() == Some(root) && directory.ends_with(FILES);
        for one in entries_of(directory).unwrap_or_default() {
            let path = directory.join(&one.name);
            match one.kind {
                Kind::Directory if depth < MAX_DEPTH && !answers => {
                    self.tree(root, &path, depth + 1)
                }
                Kind::Link if answers || one.is_of_mocks() => {
                    self.way_to(&path);
                }
                _ => {}
            }
        }
    }
}
