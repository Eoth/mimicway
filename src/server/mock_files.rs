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
//! The system tells when a file changes (`watch`). Not seen: a change made on another machine of a network file system, for which
//! `POST /api/config/reload` reads the files again.
use crate::i18n::{Language, current, in_language, tr, work_in_language};
use crate::models::{Group, MockConfig, Service};
use crate::server::api::{Entry, check_entries, reason_of};
use crate::store::{
    Digest, FileProblem, FilesSource, MAX_FILE_BYTES, MockStore, Quotas, room_taken, saved,
};
use base64::Engine;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::io::Read as _;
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
    /// The one of the format, in a file that a Mimicway saved.
    #[serde(default)]
    #[allow(dead_code)]
    version: Option<Value>,
    #[serde(default)]
    services: Vec<Service>,
    #[serde(default)]
    groups: Vec<Group>,
    /// The files that its rules answer with: the bytes in base64, under their SHA-256.
    #[serde(default)]
    files: BTreeMap<String, String>,
}

/// Where the files are, and what bounds them.
#[derive(Clone)]
pub struct Place {
    pub directory: PathBuf,
    /// What the files that rules answer with have to hold in (`MAX_FILES_BYTES`).
    pub room: usize,
    /// The data of the server, which may be under the directory (`MOCKS_DIR=.`), and are no mocks.
    pub data: PathBuf,
}

impl Place {
    /// `directory`, for a server set by this environment.
    pub fn in_env(directory: PathBuf) -> Self {
        Self {
            directory,
            room: Quotas::from_env().files_bytes,
            data: MockStore::data_path(),
        }
    }

    fn of(store: &MockStore, directory: &Path) -> Self {
        Self {
            directory: directory.to_path_buf(),
            room: store.quotas().files_bytes,
            data: store.root().to_path_buf(),
        }
    }

    fn is_data(&self, path: &Path) -> bool {
        // Two calls to the disk for each directory: a name of one of the two may go through a link.
        let real = std::fs::canonicalize(path);
        real.is_ok_and(|real| std::fs::canonicalize(&self.data).is_ok_and(|data| data == real))
    }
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
    /// How many they are, and where.
    In(u64, PathBuf),
}

impl Bytes {
    fn length(&self) -> u64 {
        match self {
            Bytes::Here(bytes) => bytes.len() as u64,
            Bytes::In(length, _) => *length,
        }
    }
}

/// What the files hold, or everything that keeps them from being used.
pub fn read(place: &Place) -> Result<Mocks, Vec<FileProblem>> {
    let Place {
        directory, room, ..
    } = place;
    let mut problems = Vec::new();
    let mut found = Vec::new();
    find(place, directory, "", 0, &mut found, &mut problems);
    found.sort();
    if found.is_empty() && problems.is_empty() {
        problems.push(problem(
            &directory.display().to_string(),
            tr("There is no .yaml, .yml or .json file here.", &[]),
        ));
    }
    let mut whole = Whole {
        version: None,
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
    let taken: u64 = files.values().map(|one| room_taken(one.length())).sum();
    if taken > *room as u64 {
        let message = tr(
            "The files that rules answer with take {0} bytes, over the limit of {1} (MAX_FILES_BYTES).",
            &[&taken, room],
        );
        return Err(vec![problem(FILES, message)]);
    }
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

enum Kind {
    File,
    Directory,
    Link,
}

/// What a directory holds under a name.
struct Found {
    name: std::ffi::OsString,
    kind: Kind,
}

/// The entries of a directory that are looked at: a name that starts with a dot is passed over (`.git`, the directories
/// Kubernetes keeps behind a mounted ConfigMap).
fn entries_of(directory: &Path) -> std::io::Result<Vec<Found>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let kind = entry.file_type()?;
        let kind = match kind {
            _ if kind.is_symlink() => Kind::Link,
            _ if kind.is_dir() => Kind::Directory,
            _ => Kind::File,
        };
        entries.push(Found { name, kind });
    }
    Ok(entries)
}

/// By its name. A JSON Schema kept for the editors (`mimicway.schema.json`) is none.
fn is_of_mocks(name: &std::ffi::OsStr) -> bool {
    let extension = Path::new(name).extension();
    extension.is_some_and(|one| one == "yaml" || one == "yml" || one == "json")
        && !name.as_encoded_bytes().ends_with(b".schema.json")
}

/// The files of mocks under `directory`, by their paths from the first one. A link to a directory is passed over.
fn find(
    place: &Place,
    directory: &Path,
    from: &str,
    depth: usize,
    found: &mut Vec<String>,
    problems: &mut Vec<FileProblem>,
) {
    let entries = match entries_of(directory) {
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
    for one in entries {
        let name = one.name.to_string_lossy();
        let shown = match from {
            "" => name.to_string(),
            _ => format!("{from}/{name}"),
        };
        let path = directory.join(&one.name);
        match one.kind {
            Kind::Directory if depth < MAX_DEPTH && shown != FILES && !place.is_data(&path) => {
                find(place, &path, &shown, depth + 1, found, problems);
            }
            Kind::Directory => {}
            Kind::Link if path.is_dir() => {}
            _ if !is_of_mocks(&one.name) => {}
            _ if one.name.to_str().is_none() => {
                problems.push(problem(
                    &shown,
                    tr("The name of this file is not UTF-8.", &[]),
                ));
            }
            _ => found.push(shown),
        }
    }
}

/// The files that rules answer with, each under its SHA-256.
fn find_files(
    directory: &Path,
    files: &mut BTreeMap<String, Bytes>,
    problems: &mut Vec<FileProblem>,
) {
    let entries = match entries_of(directory) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            problems.push(problem(FILES, e.to_string()));
            return;
        }
    };
    for one in entries {
        let path = directory.join(&one.name);
        if path.is_dir() {
            continue;
        }
        match bytes_of(&path, MAX_FILE_BYTES as u64) {
            Ok(bytes) => {
                let length = bytes.len() as u64;
                files.insert(Digest::of(&bytes).to_string(), Bytes::In(length, path));
            }
            Err(message) => {
                let shown = format!("{FILES}/{}", one.name.to_string_lossy());
                problems.push(problem(&shown, message));
            }
        }
    }
}

/// The bytes of a file, `most` at most. Anything else than a file is refused before it is opened: a pipe would keep
/// whoever reads it waiting.
fn bytes_of(path: &Path, most: u64) -> Result<Vec<u8>, String> {
    let about = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !about.is_file() {
        return Err(tr("This is not a file.", &[]));
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    let read = file.take(most + 1).read_to_end(&mut bytes);
    read.map_err(|e| e.to_string())?;
    if bytes.len() as u64 > most {
        return Err(tr("This file is over {0} bytes.", &[&most]));
    }
    Ok(bytes)
}

fn read_one(path: &Path) -> Result<Whole, Vec<String>> {
    let one = |message: String| vec![message];
    let bytes = bytes_of(path, MAX_BYTES).map_err(one)?;
    let text = std::str::from_utf8(&bytes).map_err(|e| one(e.to_string()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let json = path.extension().is_some_and(|one| one == "json");
    let given::Given(mut given) = parsed(text, json).map_err(one)?;
    let version = given.get("version").map(|version| match version {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    });
    if let Some(newer) = version.and_then(|version| saved::newer_version(&version)) {
        return Err(one(newer));
    }
    let Some(keys) = given.as_object() else {
        return Err(one(tr(
            "A file of mocks holds a service, a group, or a configuration with its \"services\" and its \"groups\".",
            &[],
        )));
    };
    let has = |one: &[&str]| one.iter().any(|key| keys.contains_key(*key));
    let kind = if has(&["services", "groups"]) {
        "Configuration"
    } else if has(&["code", "admins", "members", "situations"]) {
        "Group"
    } else if keys
        .keys()
        .all(|key| matches!(key.as_str(), "name" | "tables" | "$schema"))
    {
        return Err(one(tr(
            "A service says \"is_mocked\" and a group its \"code\": this file says neither.",
            &[],
        )));
    } else {
        "Service"
    };
    // Before what the reading says: a misspelt key is often why another one is said to be missing.
    let unknown = keys::unknown(kind, &given);
    if !unknown.is_empty() {
        let said = unknown.iter().map(|at| tr("Unknown key: {0}.", &[at]));
        return Err(said.collect());
    }
    given::complete(kind, &mut given);
    let none = || Whole {
        version: None,
        services: Vec::new(),
        groups: Vec::new(),
        files: BTreeMap::new(),
    };
    let whole = match kind {
        "Configuration" => given::typed(given),
        "Group" => given::typed(given).map(|group| Whole {
            groups: vec![group],
            ..none()
        }),
        _ => given::typed(given).map(|service| Whole {
            services: vec![service],
            ..none()
        }),
    };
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
    let place = Place {
        data: data_dir.to_path_buf(),
        ..Place::in_env(directory.clone())
    };
    let mocks = tokio::task::spawn_blocking(move || read(&place));
    let mocks = mocks.await.map_err(|e| e.to_string())?;
    let mocks = mocks.map_err(|problems| listed(&problems))?;
    let store =
        MockStore::of_files(data_dir, directory, mocks.config).map_err(|e| e.to_string())?;
    keep(&store, mocks.files).await.map_err(|why| why.said())?;
    Ok(store)
}

/// The directory of `MOCKS_DIR`, none when it is unset or empty.
pub fn directory() -> Option<PathBuf> {
    let named = std::env::var_os("MOCKS_DIR")?;
    (!named.is_empty()).then(|| PathBuf::from(named))
}

/// Why the files that rules answer with could not be kept.
enum NotKept {
    Changed(String),
    Io(String),
}

impl NotKept {
    fn said(&self) -> String {
        match self {
            Self::Changed(name) => tr("The file {0} changed while it was read.", &[name]),
            Self::Io(why) => why.clone(),
        }
    }
}

/// Puts the files that rules answer with where the rules find them.
async fn keep(store: &MockStore, files: BTreeMap<String, Bytes>) -> Result<(), NotKept> {
    let wanted: HashSet<Digest> = files.keys().filter_map(|one| Digest::parse(one)).collect();
    let mut new = Vec::new();
    for (name, bytes) in files {
        if let Some(digest) = Digest::parse(&name)
            && store.stored_file(digest).await.is_some()
        {
            continue;
        }
        let bytes = match bytes {
            Bytes::Here(bytes) => bytes,
            Bytes::In(_, path) => {
                let read = move || bytes_of(&path, MAX_FILE_BYTES as u64);
                let read = tokio::task::spawn_blocking(read).await;
                let read = read.map_err(|e| NotKept::Io(e.to_string()))?;
                read.map_err(NotKept::Io)?
            }
        };
        if Digest::of(&bytes).to_string() != name {
            return Err(NotKept::Changed(name));
        }
        new.push(bytes.into());
    }
    let kept = store.keep_files_of_mocks(wanted, new).await;
    kept.map_err(|e| NotKept::Io(e.to_string()))
}

/// What is wrong with the files, in the language of the request.
pub fn problems_of(source: &FilesSource) -> Vec<FileProblem> {
    let problems = source.problems.lock().unwrap_or_else(|e| e.into_inner());
    problems.get(&current()).cloned().unwrap_or_default()
}

/// Reads the files again and gives what is wrong with them, in which case nothing changes. None when the configuration
/// does not come from files.
pub async fn reload(store: &MockStore) -> Option<Vec<FileProblem>> {
    store.source()?;
    // To its end, even when whoever asks for it leaves.
    let again = tokio::spawn(in_language(current(), read_again(store.clone())));
    match again.await {
        Ok(problems) => Some(problems),
        Err(e) => Some(vec![problem("", e.to_string())]),
    }
}

async fn read_again(store: MockStore) -> Vec<FileProblem> {
    let Some(source) = store.source() else {
        return Vec::new();
    };
    let mut watching = source.reading.lock().await;
    let place = Place::of(&store, &source.directory);
    let mut watch = watching.take();
    let read = tokio::task::spawn_blocking(move || {
        let watched = watch.as_mut().map(|watch| watch());
        // Whoever asks what is wrong reads it in their own language.
        let read = read(&place).map_err(|problems| {
            let each = Language::ALL.map(|language| {
                let said = work_in_language(language, || self::read(&place));
                (language, said.err().unwrap_or_else(|| problems.clone()))
            });
            BTreeMap::from(each)
        });
        (watch, watched, read)
    });
    let in_every = |file: &str, said: &dyn Fn() -> String| {
        let each = Language::ALL.map(|language| {
            let message = work_in_language(language, said);
            (language, vec![problem(file, message)])
        });
        BTreeMap::from(each)
    };
    let (watched, read) = match read.await {
        Ok((watch, watched, read)) => {
            *watching = watch;
            (watched, read)
        }
        Err(e) => (None, Err(in_every("", &|| e.to_string()))),
    };
    let followed = matches!(watched, Some(Ok(())));
    if let Some(Err(reason)) = &watched {
        tracing::warn!(%reason, "changes of the mock files are not all seen: POST /api/config/reload reads them again");
    }
    source.followed.store(followed, Ordering::Relaxed);
    let problems = match read {
        Err(problems) => problems,
        Ok(mocks) => match keep(&store, mocks.files).await {
            Err(why) => in_every(FILES, &|| why.said()),
            Ok(()) => {
                tracing::info!(
                    files = mocks.read,
                    services = mocks.config.services.len(),
                    "mocks read from their files"
                );
                store.follow(mocks.config).await;
                BTreeMap::new()
            }
        },
    };
    for one in problems.get(&Language::English).into_iter().flatten() {
        tracing::error!(file = %one.file, reason = %one.message, "mocks not read again: the ones of the last good reading stay");
    }
    *source.problems.lock().unwrap_or_else(|e| e.into_inner()) = problems;
    problems_of(source)
}

/// Follows the files of `store` until the process ends.
pub async fn follow(store: MockStore) {
    let Some(source) = store.source() else {
        return;
    };
    let (told, mut changes) = tokio::sync::mpsc::unbounded_channel();
    let tell = move || {
        let _ = told.send(());
    };
    match watch::Watching::new(tell) {
        Ok(mut watching) => {
            let place = Place::of(&store, &source.directory);
            let again: crate::store::Watch = Box::new(move || watching.again(&place));
            *source.reading.lock().await = Some(again);
        }
        Err(reason) => {
            tracing::warn!(%reason, "changes of the mock files are not seen: POST /api/config/reload reads them again");
        }
    }
    loop {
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

mod given;
mod keys;
#[cfg(test)]
mod schema_tests;
#[cfg(test)]
mod tests;
mod watch;
