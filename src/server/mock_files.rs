//! The configuration read from files (`MOCKS_DIR`), for mocks reviewed and versioned with the application: one service,
//! one group or a whole configuration per file, in YAML or JSON, wherever it is under the directory. The server then
//! changes nothing of it (`MockStore::of_files`) and follows the files.
//!
//! Everything or nothing: files that are wrong together replace nothing, so a half-written change never takes a mock
//! away. `mimicway validate` reads a directory with the same code, so what it accepts is what a server loads. The rules
//! are those of an import (`api::check_entries`), and one more: a key that nothing reads is refused, since a misspelt
//! one would otherwise be dropped in silence. The keys are those of the JSON Schema given to editors (`SCHEMA`), which a
//! test writes from the types that read the files.
//!
//! The system tells when a file changes. Not seen: a change made on another machine of a network file system, for which
//! `POST /api/config/reload` reads the files again.
use crate::i18n::tr;
use crate::models::{Group, MockConfig, Service};
use crate::server::api::{Entry, check_entries, reason_of};
use crate::store::{Digest, FileProblem, FilesSource, MAX_FILE_BYTES, MockStore, StoreError};
use base64::Engine;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// What a file may hold, for the completion and the checks of an editor.
pub const SCHEMA: &str = include_str!("mock_files/schema.json");

/// The files that rules answer with, whatever their names: a rule finds one by its SHA-256.
const FILES: &str = "files";
/// Deeper than any tree of mocks: a loop of directories ends there.
const MAX_DEPTH: usize = 16;
/// The largest file of mocks read: twice the configuration a server holds by default, with the files it brings.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Several files change together (a checkout): they are read once nothing has changed for this long.
const QUIET: Duration = Duration::from_millis(200);
/// Read by then all the same, however often a file changes.
const AT_MOST: Duration = Duration::from_secs(5);

/// A whole configuration, as the interface exports it.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "Configuration"))]
struct Whole {
    #[serde(default)]
    services: Vec<Service>,
    #[serde(default)]
    groups: Vec<Group>,
    /// The files that its rules answer with: the bytes in base64, under their SHA-256.
    #[serde(default)]
    files: BTreeMap<String, String>,
}

/// What the files of a directory hold together.
#[derive(Debug)]
pub struct Mocks {
    pub config: MockConfig,
    /// How many files it was read from.
    pub read: usize,
    files: BTreeMap<String, Bytes>,
}

/// The bytes of a file that rules answer with.
#[derive(Debug)]
enum Bytes {
    Here(Vec<u8>),
    In(PathBuf),
}

/// What the files of `directory` hold, or everything that keeps them from being used.
pub fn read(directory: &Path) -> Result<Mocks, Vec<FileProblem>> {
    let mut problems = Vec::new();
    let mut found = Vec::new();
    find(directory, "", 0, &mut found, &mut problems);
    found.sort();
    if found.is_empty() && problems.is_empty() {
        problems.push(problem(
            &directory.display().to_string(),
            tr("There is no .yaml, .yml or .json file here.", &[]),
        ));
    }
    let mut whole = Whole {
        services: Vec::new(),
        groups: Vec::new(),
        files: BTreeMap::new(),
    };
    // The file each service and each group comes from.
    let (mut of_services, mut of_groups) = (Vec::new(), Vec::new());
    for (at, name) in found.iter().enumerate() {
        match read_one(&directory.join(name)) {
            Ok(one) => {
                of_services.resize(whole.services.len() + one.services.len(), at);
                of_groups.resize(whole.groups.len() + one.groups.len(), at);
                whole.services.extend(one.services);
                whole.groups.extend(one.groups);
                whole.files.extend(one.files);
            }
            Err(messages) => {
                problems.extend(messages.into_iter().map(|message| problem(name, message)));
            }
        }
    }
    let mut files = BTreeMap::new();
    find_files(&directory.join(FILES), &mut files, &mut problems);
    for (name, text) in whole.files {
        let bytes = base64::engine::general_purpose::STANDARD.decode(text);
        match bytes {
            Ok(bytes) if Digest::of(&bytes).to_string() == name => {
                files.insert(name, Bytes::Here(bytes));
            }
            _ => problems.push(problem(
                FILES,
                tr(
                    "The bytes given for the file {0} are not its bytes.",
                    &[&name],
                ),
            )),
        }
    }
    // An entry that names a group or a file of an unreadable file is not wrong for it: these are judged once every file
    // can be read.
    if !problems.is_empty() {
        return Err(problems);
    }

    let config = MockConfig {
        services: whole.services,
        groups: whole.groups,
    };
    for (at, service) in config.services.iter().enumerate() {
        for file in files_named(service) {
            if !files.contains_key(&file.sha256) {
                let message = tr(
                    "The service \"{0}\" answers with the file \"{1}\" ({2}), which is not here: put it in the directory \"{3}\".",
                    &[&service.name, &file.name, &file.sha256, &FILES],
                );
                problems.push(problem(&found[of_services[at]], message));
            }
        }
    }
    let (config, refused) = check_entries(config);
    problems.extend(refused.into_iter().map(|(entry, error)| {
        let from = match entry {
            Entry::Group(at) => of_groups[at],
            Entry::Service(at) => of_services[at],
        };
        problem(&found[from], reason_of(error))
    }));
    if !problems.is_empty() {
        return Err(problems);
    }
    let named: Vec<&str> = config
        .services
        .iter()
        .flat_map(files_named)
        .map(|file| file.sha256.as_str())
        .collect();
    files.retain(|name, _| named.contains(&name.as_str()));
    Ok(Mocks {
        config,
        read: found.len(),
        files,
    })
}

fn problem(file: &str, message: String) -> FileProblem {
    FileProblem {
        file: file.to_string(),
        message,
    }
}

/// One line per problem.
pub fn listed(problems: &[FileProblem]) -> String {
    let lines: Vec<String> = problems
        .iter()
        .map(|one| format!("{}: {}", one.file, one.message))
        .collect();
    lines.join("\n")
}

fn files_named(service: &Service) -> impl Iterator<Item = &crate::models::BodyFile> {
    let rules = service.rules.iter();
    let responses = rules.flat_map(|rule| {
        let others = rule.scenarios.iter().map(|one| &one.response);
        others.chain([&rule.response])
    });
    responses.filter_map(|response| response.file.as_ref())
}

/// The files of mocks under `directory`, by their paths from the first one. A name that starts with a dot is passed over
/// (`.git`, the directories Kubernetes keeps behind a mounted ConfigMap), and so is a link to a directory.
fn find(
    directory: &Path,
    from: &str,
    depth: usize,
    found: &mut Vec<String>,
    problems: &mut Vec<FileProblem>,
) {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(e) => {
            let shown = match from {
                "" => directory.display().to_string(),
                _ => from.to_string(),
            };
            problems.push(problem(&shown, e.to_string()));
            return;
        }
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let shown = match from {
            "" => name.clone(),
            _ => format!("{from}/{name}"),
        };
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if depth < MAX_DEPTH && shown != FILES {
                find(&entry.path(), &shown, depth + 1, found, problems);
            }
            continue;
        }
        let extension = Path::new(&name).extension().and_then(|one| one.to_str());
        if matches!(extension, Some("yaml" | "yml" | "json")) {
            found.push(shown);
        }
    }
}

/// The files that rules answer with, each under its SHA-256.
fn find_files(
    directory: &Path,
    files: &mut BTreeMap<String, Bytes>,
    problems: &mut Vec<FileProblem>,
) {
    let entries = std::fs::read_dir(directory).into_iter().flatten().flatten();
    for path in entries
        .map(|entry| entry.path())
        .filter(|one| one.is_file())
    {
        let shown = || {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            format!("{FILES}/{name}")
        };
        match std::fs::read(&path) {
            Ok(bytes) if bytes.len() > MAX_FILE_BYTES => problems.push(problem(
                &shown(),
                tr("This file is over {0} bytes.", &[&MAX_FILE_BYTES]),
            )),
            Ok(bytes) => {
                files.insert(Digest::of(&bytes).to_string(), Bytes::In(path));
            }
            Err(e) => problems.push(problem(&shown(), e.to_string())),
        }
    }
}

fn read_one(path: &Path) -> Result<Whole, Vec<String>> {
    let one = |message: String| vec![message];
    let length = std::fs::metadata(path)
        .map_err(|e| one(e.to_string()))?
        .len();
    if length > MAX_BYTES {
        return Err(one(tr("This file is over {0} bytes.", &[&MAX_BYTES])));
    }
    let text = std::fs::read_to_string(path).map_err(|e| one(e.to_string()))?;
    let json = path.extension().is_some_and(|one| one == "json");
    let given: serde_json::Value = parsed(&text, json).map_err(one)?;
    let Some(keys) = given.as_object() else {
        return Err(one(tr(
            "A file of mocks holds a service, a group, or a configuration with its \"services\" and its \"groups\".",
            &[],
        )));
    };
    let has = |key: &str| keys.contains_key(key);
    let (kind, whole) = if has("services") || has("groups") {
        ("Configuration", parsed::<Whole>(&text, json))
    } else if has("code") {
        let group = parsed::<Group>(&text, json);
        let whole = group.map(|group| Whole {
            services: Vec::new(),
            groups: vec![group],
            files: BTreeMap::new(),
        });
        ("Group", whole)
    } else {
        let service = parsed::<Service>(&text, json);
        let whole = service.map(|service| Whole {
            services: vec![service],
            groups: Vec::new(),
            files: BTreeMap::new(),
        });
        ("Service", whole)
    };
    // Before what the reading says: a misspelt key is often why another one is said to be missing.
    let unknown = keys::unknown(kind, &given);
    if !unknown.is_empty() {
        let said = unknown.iter().map(|at| tr("Unknown key: {0}.", &[at]));
        return Err(said.collect());
    }
    whole.map_err(one)
}

fn parsed<T: serde::de::DeserializeOwned>(text: &str, json: bool) -> Result<T, String> {
    if json {
        return serde_json::from_str(text).map_err(|e| e.to_string());
    }
    yaml_serde::from_str(text).map_err(|e| e.to_string())
}

/// The server's store when `MOCKS_DIR` names a directory.
pub async fn open(data_dir: &Path, directory: PathBuf) -> Result<MockStore, String> {
    let from = directory.clone();
    let mocks = tokio::task::spawn_blocking(move || read(&from));
    let mocks = mocks.await.map_err(|e| e.to_string())?;
    let mocks = mocks.map_err(|problems| listed(&problems))?;
    let store =
        MockStore::of_files(data_dir, directory, mocks.config).map_err(|e| e.to_string())?;
    keep(&store, mocks.files).await.map_err(|e| e.to_string())?;
    Ok(store)
}

/// The directory of `MOCKS_DIR`, none when it is unset or empty.
pub fn directory() -> Option<PathBuf> {
    let named = std::env::var_os("MOCKS_DIR")?;
    (!named.is_empty()).then(|| PathBuf::from(named))
}

/// Puts the files that rules answer with where the rules find them.
async fn keep(store: &MockStore, files: BTreeMap<String, Bytes>) -> Result<(), StoreError> {
    for (name, bytes) in files {
        if let Some(digest) = Digest::parse(&name)
            && store.stored_file(digest).await.is_some()
        {
            continue;
        }
        let bytes = match bytes {
            Bytes::Here(bytes) => bytes,
            Bytes::In(path) => std::fs::read(path).map_err(|e| StoreError::Io(e.to_string()))?,
        };
        let kept = store.keep_file_of_mocks(bytes.into()).await?.to_string();
        if kept != name {
            let message = tr("The file {0} changed while it was read.", &[&name]);
            return Err(StoreError::Io(message));
        }
    }
    Ok(())
}

pub fn problems_of(source: &FilesSource) -> Vec<FileProblem> {
    let problems = source.problems.lock().unwrap_or_else(|e| e.into_inner());
    problems.clone()
}

/// Reads the files again and gives what is wrong with them, in which case nothing changes. None when the configuration
/// does not come from files.
pub async fn reload(store: &MockStore) -> Option<Vec<FileProblem>> {
    let source = store.source()?;
    let _one_at_a_time = source.reading.lock().await;
    let directory = source.directory.clone();
    let read = tokio::task::spawn_blocking(move || read(&directory)).await;
    let read = read.unwrap_or_else(|e| Err(vec![problem("", e.to_string())]));
    let problems = match read {
        Err(problems) => problems,
        Ok(mocks) => match keep(store, mocks.files).await {
            Err(e) => vec![problem(FILES, e.to_string())],
            Ok(()) => {
                tracing::info!(
                    files = mocks.read,
                    services = mocks.config.services.len(),
                    "mocks read from their files"
                );
                store.follow(mocks.config).await;
                Vec::new()
            }
        },
    };
    for one in &problems {
        tracing::error!(file = %one.file, reason = %one.message, "mocks not read again: the ones of the last good reading stay");
    }
    *source.problems.lock().unwrap_or_else(|e| e.into_inner()) = problems.clone();
    Some(problems)
}

/// Follows the files of `store` until the process ends.
pub async fn follow(store: MockStore) {
    let Some(source) = store.source() else {
        return;
    };
    let (told, mut changes) = tokio::sync::mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // Reading a file is an event as well: ours would never end.
        if !event.is_ok_and(|one| matches!(one.kind, EventKind::Access(_))) {
            let _ = told.send(());
        }
    });
    let mut watched = Vec::new();
    loop {
        // Set again after each change: what is watched is a directory, not its name, and the one of that name may be
        // another one by now.
        let watching = watcher.as_mut().map_err(|e| e.to_string());
        let watching = watching.and_then(|watcher| {
            watch(watcher, &source.directory, &mut watched).map_err(|e| e.to_string())
        });
        if let Err(reason) = &watching {
            tracing::warn!(%reason, "changes of the mock files are not seen: POST /api/config/reload reads them again");
        }
        source.followed.store(watching.is_ok(), Ordering::Relaxed);
        // Read after the watch is set, so that no change falls between the two.
        reload(&store).await;
        if changes.recv().await.is_none() {
            return;
        }
        let by = tokio::time::Instant::now() + AT_MOST;
        while let Ok(Some(())) = tokio::time::timeout(QUIET, changes.recv()).await {
            if tokio::time::Instant::now() >= by {
                break;
            }
        }
    }
}

/// Watches `directory` in place of what is `watched`.
fn watch(
    watcher: &mut RecommendedWatcher,
    directory: &Path,
    watched: &mut Vec<PathBuf>,
) -> notify::Result<()> {
    for path in watched.drain(..) {
        // Gone already, when its directory is.
        let _ = watcher.unwatch(&path);
    }
    let whole = std::path::absolute(directory)?;
    // A link on the way to the directory may be turned to another one (git-sync does so at each revision).
    let links = whole.ancestors().filter(|part| part.is_symlink());
    for holder in links.filter_map(Path::parent) {
        watched.push(holder.to_path_buf());
        watcher.watch(holder, RecursiveMode::NonRecursive)?;
    }
    watched.push(whole.clone());
    watcher.watch(&whole, RecursiveMode::Recursive)
}

mod keys;
#[cfg(test)]
mod schema_tests;
#[cfg(test)]
mod tests;
