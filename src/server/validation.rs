use crate::i18n::tr;
use crate::models::Service;

const RESERVED_NAMES: &[&str] = &[
    "api",
    "auth",
    "index.html",
    "assets",
    "favicon.ico",
    "runtime-config.json",
];
pub(crate) const VALID_METHODS: &[&str] =
    &["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "HEAD"];

const RESERVED_PATH_PREFIXES: &[&str] = &[
    "/api/",
    "/api",
    "/index.html",
    "/assets/",
    "/favicon.ico",
    "/runtime-config.json",
];

static NAME_CHARSET_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"^[A-Za-z0-9_-]+$").unwrap());

// The two names MockStore gives backups: "mock-config-{ts}-{seq}.yaml" (backups/) and "pre-reset-{ts}.yaml"
// (backups/protected/). The character set leaves out path separators and "..", so a name decoded from a URL
// segment cannot leave the backup directory.
static BACKUP_FILENAME_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"^[A-Za-z0-9_-]+\.yaml$").unwrap());

pub fn is_reserved_name(name: &str) -> bool {
    let normalized = name.trim().to_lowercase();
    RESERVED_NAMES.contains(&normalized.as_str())
}

pub fn is_internal_route(path: &str) -> bool {
    if path == "/" || path.is_empty() {
        return true;
    }
    let lower = path.to_lowercase();
    RESERVED_PATH_PREFIXES
        .iter()
        .any(|prefix| lower == *prefix || lower.starts_with(prefix))
}

/// True when a group with this URL code could never be reached: its services sit under `/{code}/`, and a path that
/// starts like an internal route (`/api…`, whatever the case) goes to Mimicway before any service is looked at.
pub fn is_internal_group_code(code: &str) -> bool {
    is_internal_route(&format!("/{code}/"))
}

/// True when `target` names the host the relay sends to, in its text and for the URL parser: `scheme://` then an
/// authority whose host is not empty. The relay appends the request's path to the target as text (`target_url`):
/// after `http:` or `http:/`, a path that starts with `//` would name the host itself. `http:///x` and `http:x`, which
/// the parser reads as host `x`, are refused too: their text names none. So is a target with spaces around it, which
/// the relay would send with its path behind a space (`http://svc /x`, or `/%20/x` after `http://svc/ `).
pub fn target_names_its_host(target: &str) -> bool {
    if target != target.trim() {
        return false;
    }
    let Some((_, rest)) = target.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    !authority.is_empty()
        && url::Url::parse(target)
            .is_ok_and(|url| url.host_str().is_some_and(|host| !host.is_empty()))
}

/// The schemes the relay speaks: its HTTP client refuses any other before sending anything, so a target in another
/// scheme never reached its backend.
const RELAYED_SCHEMES: [&str; 2] = ["http", "https"];

/// The scheme of `target` as the URL parser reads it (in lower case), when the relay cannot speak it: `ftp`, `ws`,
/// `file`, `foo`. `None` for `http`, `https` and a target the parser does not read, which `target_names_its_host`
/// refuses on its own.
pub fn unrelayed_scheme(target: &str) -> Option<String> {
    let url = url::Url::parse(target).ok()?;
    (!RELAYED_SCHEMES.contains(&url.scheme())).then(|| url.scheme().to_owned())
}

/// True for the management API (`/api` and everything under it, whatever the case), the only surface that
/// requires a token when authentication is enabled. Matched by path segment, so a service named `apis` or
/// `api-gateway` is not mistaken for it.
pub fn is_management_api_route(path: &str) -> bool {
    path.get(..4)
        .is_some_and(|start| start.eq_ignore_ascii_case("/api"))
        && matches!(path.as_bytes().get(4), None | Some(b'/'))
}

/// True when a segment of `path` is `.` or `..`, literally or percent-encoded (`%2e`, any case). Such a request
/// is refused before any proxying: URL parsing resolves those segments, so `/svc/../admin` would reach a path of
/// the real backend outside the base path configured for the service.
pub fn has_dot_segment(path: &str) -> bool {
    path.split('/').any(|segment| {
        let decoded = segment.to_ascii_lowercase().replace("%2e", ".");
        decoded == "." || decoded == ".."
    })
}

#[derive(Debug)]
pub struct ValidationError {
    pub field: &'static str,
    pub message: String,
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

pub fn validate_service(service: &Service) -> Result<(), ValidationError> {
    let name = service.name.trim();
    let error = |field, message| Err(ValidationError { field, message });

    if let Some(code) = &service.fake_data_locale
        && crate::engine::fake::Locale::parse(code).is_none()
    {
        return error(
            "fake_data_locale",
            tr(
                "Unknown fake data locale. Choose one of {0}.",
                &[&"fr-FR, en-US, en-GB, de-DE, es-ES, it-IT"],
            ),
        );
    }
    if let Some(clock) = &service.clock
        && crate::engine::clock::Clock::parse(clock).is_none()
    {
        return error(
            "clock",
            tr(
                "The time of the service cannot be read. Write a date from 1970 to 9999, such as {0}, or a duration, such as {1} or {2}.",
                &[&"2026-12-31T10:00:00Z", &"+2d", &"-1h30m"],
            ),
        );
    }
    check_collections(&service.collections)?;
    check_tables(&service.tables)?;
    if name.is_empty() {
        return error("name", tr("The service name is required.", &[]));
    }
    if is_reserved_name(name) {
        return error(
            "name",
            tr(
                "The name \"{0}\" is reserved by Mimicway (forbidden names: {1}).",
                &[&name, &RESERVED_NAMES.join(", ")],
            ),
        );
    }
    if name.contains('/') || name.contains('\\') {
        return error(
            "name",
            tr(
                "A service name cannot contain a path separator (/ or \\).",
                &[],
            ),
        );
    }
    if !NAME_CHARSET_RE.is_match(name) {
        return error(
            "name",
            tr(
                "A service name can only contain letters, digits, dashes (-) and underscores (_).",
                &[],
            ),
        );
    }

    let effective = format!(
        "/{}/{}",
        name,
        service.listen_path.trim().trim_start_matches('/')
    );
    if is_internal_route(&effective) {
        return error(
            "listen_path",
            tr(
                "The resulting pattern \"{0}\" would conflict with an internal route of Mimicway.",
                &[&effective],
            ),
        );
    }

    // An empty real_target_url is how a purely mocked service is written, not an omission. A direct proxy
    // (is_mocked=false) without a target would forward every request to an empty URL: refused at the source.
    if !service.is_mocked && service.real_target_url.trim().is_empty() {
        return error(
            "real_target_url",
            tr(
                "A service without a target cannot be a direct proxy (is_mocked=false): switch the mock mode on or set a target.",
                &[],
            ),
        );
    }

    if !service.real_target_url.trim().is_empty()
        && !target_names_its_host(&service.real_target_url)
    {
        return error(
            "real_target_url",
            tr(
                "The target must be an absolute address that names its host, such as http://host:port/path: without one, the path of each request would choose where it goes.",
                &[],
            ),
        );
    }

    if let Some(scheme) = unrelayed_scheme(&service.real_target_url) {
        return error(
            "real_target_url",
            tr(
                "The relay speaks HTTP and HTTPS only: a target that starts with {0}:// would never be reached. Write it with http:// or https://.",
                &[&scheme],
            ),
        );
    }

    let mut seen_rules = std::collections::HashSet::new();
    for rule in &service.rules {
        let rn = rule.name.trim();
        if rn.is_empty() {
            return error("rules", tr("The rule name is required.", &[]));
        }
        let method_upper = rule.method.trim().to_uppercase();
        if !VALID_METHODS.contains(&method_upper.as_str()) {
            return error(
                "rules",
                tr(
                    "Invalid HTTP method \"{0}\" for the rule \"{1}\". Accepted values: {2}.",
                    &[&rule.method, &rn, &VALID_METHODS.join(", ")],
                ),
            );
        }
        // A pattern that does not compile would never match, silently: refuse it when it is saved.
        for condition in rule.conditions.all_of.iter().chain(&rule.conditions.any_of) {
            if let crate::models::Operator::Regex(pattern) = &condition.operator
                && let Err(reason) = crate::engine::regex_cache::check_text(pattern)
            {
                return error(
                    "rules",
                    tr(
                        "Rule \"{0}\": invalid regular expression \"{1}\": {2}",
                        &[&rn, pattern, &reason],
                    ),
                );
            }
        }
        check_scenarios(rn, &rule.scenarios)?;
        let others = rule.scenarios.iter().map(|one| &one.response);
        for response in others.chain([&rule.response]) {
            if let Some(stream) = &response.events {
                check_event_stream(rn, stream)?;
            }
            if let Some(file) = &response.file {
                check_file(rn, file, response)?;
            }
            if let Some(chaos) = &response.chaos {
                check_chaos(rn, chaos)?;
            }
            check_callbacks(rn, &response.callbacks)?;
        }
        if let Some(state) = &rule.state {
            for name in state.only_in.iter().chain(&state.go_to) {
                check_state_name(name)?;
            }
            if state
                .after
                .is_some_and(|after| state.go_to.is_none() || after == 0)
            {
                return error(
                    "rules",
                    tr(
                        "Rule \"{0}\": the number of answers before another state is 1 or more, and goes with that state.",
                        &[&rn],
                    ),
                );
            }
        }
        if !seen_rules.insert(rn.to_lowercase()) {
            return error(
                "rules",
                tr(
                    "The rule name \"{0}\" is used several times in this service. Each rule needs a unique name.",
                    &[&rn],
                ),
            );
        }
    }

    Ok(())
}

const MAX_SCENARIOS: usize = 20;

/// A name that a header, an address and a cookie carry as it is written.
fn is_plain_name(name: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    (1..=64).contains(&name.len()) && name.chars().all(is_plain)
}

const MAX_SITUATIONS: usize = 50;
const MAX_SITUATION_ANSWERS: usize = 500;

/// Of a group. An answer may name a rule that is not there any more: the interface says so, and it changes nothing.
pub fn check_situations(situations: &[crate::models::Situation]) -> Result<(), ValidationError> {
    let error = |message| {
        Err(ValidationError {
            field: "situations",
            message,
        })
    };
    let answers: usize = situations.iter().map(|one| one.answers.len()).sum();
    if situations.len() > MAX_SITUATIONS || answers > MAX_SITUATION_ANSWERS {
        return error(tr(
            "A group has at most {0} situations, and {1} rules in all of them.",
            &[&MAX_SITUATIONS, &MAX_SITUATION_ANSWERS],
        ));
    }
    let mut names = std::collections::HashSet::new();
    for situation in situations {
        let name = &situation.name;
        if !is_plain_name(name) {
            return error(tr(
                "The name of a situation has from 1 to 64 letters, digits, dots, hyphens or underscores: \"{0}\" does not.",
                &[name],
            ));
        }
        if !names.insert(name) {
            return error(tr("Two situations have the name \"{0}\".", &[name]));
        }
        let mut rules = std::collections::HashSet::new();
        for answer in &situation.answers {
            if !rules.insert((&answer.service, &answer.rule)) {
                return error(tr(
                    "The situation \"{0}\" gives two scenarios to the rule \"{1}\" of \"{2}\".",
                    &[name, &answer.rule, &answer.service],
                ));
            }
        }
    }
    Ok(())
}

fn check_scenarios(
    rule: &str,
    scenarios: &[crate::models::Scenario],
) -> Result<(), ValidationError> {
    let error = |message| {
        Err(ValidationError {
            field: "rules",
            message,
        })
    };
    if scenarios.len() > MAX_SCENARIOS {
        return error(tr(
            "Rule \"{0}\": at most {1} scenarios.",
            &[&rule, &MAX_SCENARIOS],
        ));
    }
    let mut names = std::collections::HashSet::new();
    for name in scenarios.iter().map(|one| one.name.as_str()) {
        if !is_plain_name(name) {
            return error(tr(
                "Rule \"{0}\": the name of a scenario has from 1 to 64 letters, digits, dots, hyphens or underscores: \"{1}\" does not.",
                &[&rule, &name],
            ));
        }
        if !names.insert(name) {
            return error(tr(
                "Rule \"{0}\": two scenarios have the name \"{1}\".",
                &[&rule, &name],
            ));
        }
    }
    Ok(())
}

const MAX_COLLECTIONS: usize = 50;
/// How deep the values of an example go. The file of the configuration, where they are further in, is read down to 128.
const MAX_ITEM_DEPTH: usize = 64;

/// Whether `value` holds lists and objects at most `depth` deep.
fn is_within(value: &serde_json::Value, depth: usize) -> bool {
    use serde_json::Value;
    match value {
        Value::Array(items) => depth > 0 && items.iter().all(|item| is_within(item, depth - 1)),
        Value::Object(members) => {
            depth > 0 && members.values().all(|item| is_within(item, depth - 1))
        }
        _ => true,
    }
}

/// What `server::collections` can answer: a path that ends with its only parameter, one collection at a path, and
/// examples that each have an identifier of their own or none.
fn check_collections(collections: &[crate::models::Collection]) -> Result<(), ValidationError> {
    use crate::server::collections::{
        MAX_BYTES, MAX_ITEM_BYTES, MAX_ITEMS, MAX_PATH_BYTES, id_text, json_with_id, parts_of,
    };
    let error = |message| {
        Err(ValidationError {
            field: "collections",
            message,
        })
    };
    if collections.len() > MAX_COLLECTIONS {
        return error(tr(
            "A service has at most {0} collections.",
            &[&MAX_COLLECTIONS],
        ));
    }
    let mut paths = std::collections::HashSet::new();
    for collection in collections {
        let path = &collection.path;
        let Some((base, field)) = parts_of(path) else {
            return error(tr(
                "The path of a collection ends with its only parameter, as /orders/{id} does: \"{0}\" does not.",
                &[path],
            ));
        };
        if path.len() > MAX_PATH_BYTES {
            return error(tr(
                "The path of a collection is at most {0} bytes long: an accented letter takes two.",
                &[&MAX_PATH_BYTES],
            ));
        }
        // A call is read segment by segment, once decoded.
        let unread = |s: &String| s.trim().is_empty() || s == "." || s == ".." || s.contains('/');
        if base.iter().any(unread) {
            return error(tr(
                "No call reaches the path \"{0}\": one of its segments is blank, \".\" or \"..\", or holds a slash.",
                &[path],
            ));
        }
        if !paths.insert(base) {
            return error(tr("Two collections have the path \"{0}\".", &[path]));
        }
        let mut ids = std::collections::HashSet::new();
        let mut bytes = 0;
        for item in &collection.items {
            if item.values().any(|value| !is_within(value, MAX_ITEM_DEPTH)) {
                return error(tr(
                    "An example of {0} holds lists or objects in one another more than {1} deep.",
                    &[path, &MAX_ITEM_DEPTH],
                ));
            }
            let id = item.get(&field).filter(|id| !id.is_null());
            let text = id.map(|id| id_text(id).ok_or(id)).transpose();
            match text {
                Err(id) => {
                    return error(tr(
                        "\"{0}\" is no identifier for an item of {1}: a whole number is, or a text without a slash.",
                        &[&id.to_string().chars().take(50).collect::<String>(), path],
                    ));
                }
                Ok(Some(text)) if !ids.insert(text.clone()) => {
                    return error(tr(
                        "Two items of {0} have the identifier \"{1}\".",
                        &[path, &text],
                    ));
                }
                _ => {}
            }
            let size = json_with_id(item, &field);
            bytes += size;
            if size > MAX_ITEM_BYTES || bytes > MAX_BYTES || collection.items.len() > MAX_ITEMS {
                return error(tr(
                    "The examples of {0} are too large: at most {1} items, 1 MiB each and 10 MiB together.",
                    &[path, &MAX_ITEMS],
                ));
            }
        }
    }
    Ok(())
}

const MAX_TABLES: usize = 20;
const MAX_COLUMNS: usize = 50;
const MAX_ROWS: usize = 10_000;
/// What the texts of the tables of a service, or of a group, weigh together. Written in the configuration, a cell weighs some ten bytes
/// more: many short cells meet its own bound first (MAX_CONFIG_BYTES, src/store/quotas.rs).
const MAX_TABLE_BYTES: usize = 1024 * 1024;

/// Of a service, or of a group.
pub fn check_tables(tables: &crate::models::Tables) -> Result<(), ValidationError> {
    let error = |message| {
        Err(ValidationError {
            field: "tables",
            message,
        })
    };
    if tables.len() > MAX_TABLES {
        return error(tr(
            "A service, or a group, has at most {0} tables.",
            &[&MAX_TABLES],
        ));
    }
    let mut names = std::collections::HashSet::new();
    let mut bytes = 0;
    for table in tables.iter() {
        let name = &table.name;
        if name.trim().is_empty() || name.trim() != name || name.contains(char::is_control) {
            return error(tr(
                "A table has a name, without a space at either end: \"{0}\".",
                &[name],
            ));
        }
        if !names.insert(name) {
            return error(tr("Two tables have the name \"{0}\".", &[name]));
        }
        if table.columns.is_empty() || table.columns.len() > MAX_COLUMNS {
            return error(tr(
                "The table {0} has from 1 to {1} columns.",
                &[name, &MAX_COLUMNS],
            ));
        }
        let mut columns = std::collections::HashSet::new();
        for column in &table.columns {
            if !columns.insert(column) {
                return error(tr(
                    "Two columns of the table {0} have the name \"{1}\".",
                    &[name, column],
                ));
            }
            if !is_read_by_a_template(column) {
                return error(tr(
                    "The table {0} has a column that no response could name: \"{1}\". A name has no space at either end, no quote, no brace and no vertical bar, and closes its parentheses.",
                    &[name, column],
                ));
            }
        }
        if let Some(at) = (table.rows.iter()).position(|row| row.len() > table.columns.len()) {
            return error(tr(
                "The row {1} of the table {0} has more cells than there are columns.",
                &[name, &(at + 1)],
            ));
        }
        let cells = table.rows.iter().flatten().chain(&table.columns);
        bytes += cells.map(String::len).sum::<usize>();
        if table.rows.len() > MAX_ROWS || bytes > MAX_TABLE_BYTES {
            return error(tr(
                "The table {0} is too large: at most {1} rows, and 1 MiB for all the tables of a service or of a group.",
                &[name, &MAX_ROWS],
            ));
        }
    }
    Ok(())
}

/// Whether `{{row.<column>}}` gives the cell of this column, as the engine reads a template.
fn is_read_by_a_template(column: &str) -> bool {
    let none = std::collections::HashMap::new();
    let table = crate::models::Table::new("t", vec![column.into()], vec![vec!["cell".into()]]);
    let context = crate::engine::TemplateContext {
        row: table.row(column, "cell"),
        state: crate::models::START,
        path_params: &none,
        query_params: &none,
        headers: &none,
        request_body: b"",
        request_path: "",
        seq_counter: 0,
        script_result: None,
    };
    let read = crate::engine::template::render_template(&format!("{{{{row.{column}}}}}"), &context);
    read == "cell"
        && column.trim() == column
        && !column.is_empty()
        && !column.contains(char::is_control)
}

const MAX_STATE_NAME: usize = 64;

/// A state is compared as it is written: a space at either end, which nobody sees, is refused.
pub fn check_state_name(name: &str) -> Result<(), ValidationError> {
    let length = name.chars().count();
    if (1..=MAX_STATE_NAME).contains(&length)
        && name.trim() == name
        && !name.contains(char::is_control)
    {
        return Ok(());
    }
    Err(ValidationError {
        field: "rules",
        message: tr(
            "The name of a state is 1 to {0} characters long, without a space at either end.",
            &[&MAX_STATE_NAME],
        ),
    })
}

fn check_chaos(rule: &str, chaos: &crate::models::ChaosConfig) -> Result<(), ValidationError> {
    let error = |message| {
        Err(ValidationError {
            field: "rules",
            message,
        })
    };
    if chaos.bytes_per_second == Some(0) {
        return error(tr(
            "Rule \"{0}\": a response is sent at 1 byte per second at least.",
            &[&rule],
        ));
    }
    if let Some(limit) = &chaos.limit
        && (limit.calls == 0 || !(1..=MAX_LIMIT_SECONDS).contains(&limit.seconds))
    {
        return error(tr(
            "Rule \"{0}\": a limit is of 1 call at least, over 1 to {1} seconds.",
            &[&rule, &MAX_LIMIT_SECONDS],
        ));
    }
    Ok(())
}

/// The bounds of `server::callbacks`. An address with a part that comes from the request is judged once it is whole,
/// when it is called.
fn check_callbacks(
    rule: &str,
    callbacks: &[crate::models::Callback],
) -> Result<(), ValidationError> {
    use crate::server::callbacks::{MAX_CALLBACK_DELAY_MS, MAX_CALLBACKS, may_be_written};
    let error = |message| {
        Err(ValidationError {
            field: "rules",
            message,
        })
    };
    if callbacks.len() > MAX_CALLBACKS {
        return error(tr(
            "Rule \"{0}\": {1} callbacks, more than the {2} a response may have.",
            &[&rule, &callbacks.len(), &MAX_CALLBACKS],
        ));
    }
    for (i, callback) in callbacks.iter().enumerate() {
        let number = i + 1;
        let url = callback.url.trim();
        let lower = url.to_ascii_lowercase();
        let starts_well = ["http://", "https://", "{{"]
            .iter()
            .any(|one| lower.starts_with(one));
        let whole = url.contains("{{") || url::Url::parse(url).is_ok();
        if !starts_well || !whole {
            return error(tr(
                "Rule \"{0}\": the address of callback {1} starts with http:// or https://, or is a template such as {2}.",
                &[&rule, &number, &"{{body.callback_url}}"],
            ));
        }
        if !VALID_METHODS.contains(&callback.method.as_str()) {
            return error(tr(
                "Rule \"{0}\": callback {1} has the method \"{2}\". Choose one of: {3}.",
                &[&rule, &number, &callback.method, &VALID_METHODS.join(", ")],
            ));
        }
        if callback.delay_ms > MAX_CALLBACK_DELAY_MS {
            return error(tr(
                "Rule \"{0}\": callback {1} waits {2} ms, more than the {3} ms it may wait.",
                &[&rule, &number, &callback.delay_ms, &MAX_CALLBACK_DELAY_MS],
            ));
        }
        for header in &callback.headers {
            let name = axum::http::HeaderName::from_bytes(header.name.trim().as_bytes());
            if !name.is_ok_and(|name| may_be_written(&name)) {
                return error(tr(
                    "Rule \"{0}\": callback {1} cannot send the header \"{2}\".",
                    &[&rule, &number, &header.name],
                ));
            }
        }
    }
    Ok(())
}

/// The longest name of a file that systems let one have.
const MAX_FILE_NAME: usize = 255;

fn check_file(
    rule: &str,
    file: &crate::models::BodyFile,
    response: &crate::models::MockResponse,
) -> Result<(), ValidationError> {
    let message = if crate::store::Digest::parse(&file.sha256).is_none() {
        tr(
            "Rule \"{0}\": \"{1}\" is not the SHA-256 of a file, 64 digits and letters from a to f.",
            &[&rule, &file.sha256],
        )
    } else if file.name.trim().is_empty() || file.name.len() > MAX_FILE_NAME {
        tr(
            "Rule \"{0}\": a file has a name, of at most {1} bytes.",
            &[&rule, &MAX_FILE_NAME],
        )
    } else if response.events.is_some() {
        tr(
            "Rule \"{0}\": a response is a file or an event stream, not both.",
            &[&rule],
        )
    } else if matches!(response.status, 100..=199 | 204 | 205 | 304) {
        tr(
            "Rule \"{0}\": a response with the status {1} has no body, and so no file.",
            &[&rule, &response.status],
        )
    } else {
        return Ok(());
    };
    Err(ValidationError {
        field: "rules",
        message,
    })
}

/// A day.
const MAX_LIMIT_SECONDS: u32 = 86_400;

/// The bounds of `server::event_stream`, checked when a rule is saved rather than found when it answers. Events are
/// numbered from 1 in the messages, as the rule form shows them.
fn check_event_stream(
    rule: &str,
    stream: &crate::models::EventStream,
) -> Result<(), ValidationError> {
    use crate::server::event_stream::{MAX_EVENT_DELAY_MS, MAX_EVENTS, MAX_STREAM_DURATION_MS};
    let error = |message| {
        Err(ValidationError {
            field: "rules",
            message,
        })
    };
    let count = stream.events.len();
    if count == 0 {
        return error(tr(
            "Rule \"{0}\": an event stream needs at least one event.",
            &[&rule],
        ));
    }
    if count > MAX_EVENTS {
        return error(tr(
            "Rule \"{0}\": {1} events, more than the {2} a stream may hold.",
            &[&rule, &count, &MAX_EVENTS],
        ));
    }
    let mut duration: u64 = 0;
    for (i, event) in stream.events.iter().enumerate() {
        let number = i + 1;
        if event
            .event
            .as_deref()
            .is_some_and(|name| name.contains(['\r', '\n']))
        {
            return error(tr(
                "Rule \"{0}\": the name of event {1} holds a line break, which an event name cannot carry.",
                &[&rule, &number],
            ));
        }
        if event.delay_ms > MAX_EVENT_DELAY_MS {
            return error(tr(
                "Rule \"{0}\": event {1} waits {2} ms, more than the {3} ms an event may wait.",
                &[&rule, &number, &event.delay_ms, &MAX_EVENT_DELAY_MS],
            ));
        }
        duration += event.delay_ms;
    }
    if duration > MAX_STREAM_DURATION_MS {
        return error(tr(
            "Rule \"{0}\": the delays of the stream add up to {1} ms, more than the {2} ms a stream may last.",
            &[&rule, &duration, &MAX_STREAM_DURATION_MS],
        ));
    }
    if let Some(at) = stream.cut_at
        && at >= count
    {
        return error(tr(
            "Rule \"{0}\": the stream is cut at event {1}, which it does not have.",
            &[&rule, &(at + 1)],
        ));
    }
    Ok(())
}

/// Validates a backup file name taken from a URL segment (`POST /api/config/restore/:filename`) before any disk
/// access. `..` and path separators are refused before the character set is checked, so that a traversal attempt
/// gets its own message rather than a mere "invalid format".
pub fn validate_backup_filename(filename: &str) -> Result<(), ValidationError> {
    let name = filename.trim();
    let error = |message| {
        Err(ValidationError {
            field: "filename",
            message,
        })
    };

    if name.is_empty() {
        return error(tr("The backup file name is required.", &[]));
    }
    if name.contains("..") || name.contains('/') || name.contains('\\') {
        return error(tr(
            "A file name cannot contain a path separator (/ or \\) nor \"..\".",
            &[],
        ));
    }
    if !BACKUP_FILENAME_RE.is_match(name) {
        return error(tr("Invalid backup file name.", &[]));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Service;

    use crate::models::{BodyFragment, MockResponse, Rule, RuleAction, WsdlMode};

    fn svc(name: &str, listen_path: &str) -> Service {
        Service {
            tables: Default::default(),
            collections: Vec::new(),
            name: name.into(),
            listen_path: listen_path.into(),
            real_target_url: "http://example.com".into(),
            is_mocked: false,
            rewrite_directory_urls: false,
            group_name: None,
            wsdl_mode: WsdlMode::default(),
            fake_data_locale: None,
            clock: None,
            rules: vec![],
            automatic: None,
        }
    }

    fn svc_with_rules(name: &str, rule_names: &[&str]) -> Service {
        let mut s = svc(name, "/v1/*");
        s.rules = rule_names
            .iter()
            .map(|rn| Rule {
                state: None,
                name: rn.to_string(),
                method: "GET".into(),
                sub_path: None,
                action: RuleAction::default(),
                script: None,
                response_mode: None,
                conditions: Default::default(),
                response: MockResponse {
                    status: 200,
                    headers: vec![],
                    body: vec![BodyFragment::Literal { value: "ok".into() }],
                    chaos: None,
                    events: None,
                    file: None,
                    callbacks: Vec::new(),
                },
                automatic: None,
                scenarios: Vec::new(),
            })
            .collect();
        s
    }

    /// What is accepted is read back from the file it is saved in.
    #[test]
    fn an_example_is_as_deep_as_its_file_can_hold() {
        let with_depth = |depth: usize| {
            let deep = (0..depth).fold(serde_json::json!("end"), |inside, at| {
                if at % 2 == 0 {
                    serde_json::json!([inside])
                } else {
                    serde_json::json!({"in": inside})
                }
            });
            let items = serde_json::json!([{"id": 1, "deep": deep}]);
            let mut service = svc("deep", "");
            service.collections =
                serde_json::from_value(serde_json::json!([{"path": "/deep/{id}", "items": items}]))
                    .unwrap();
            service
        };
        assert!(validate_service(&with_depth(MAX_ITEM_DEPTH + 1)).is_err());
        let deepest = with_depth(MAX_ITEM_DEPTH);
        validate_service(&deepest).unwrap();
        let config = crate::models::MockConfig {
            services: vec![deepest],
            groups: vec![],
        };
        let saved = crate::store::saved::text(&config).unwrap();
        assert_eq!(crate::store::saved::read(&saved).unwrap(), config);
    }

    #[test]
    fn reject_empty_name() {
        assert!(validate_service(&svc("", "/foo")).is_err());
        assert!(validate_service(&svc("  ", "/foo")).is_err());
    }

    #[test]
    fn reject_reserved_names() {
        assert!(validate_service(&svc("api", "/foo")).is_err());
        assert!(validate_service(&svc("API", "/foo")).is_err());
        assert!(validate_service(&svc("index.html", "/foo")).is_err());
        assert!(validate_service(&svc("assets", "/foo")).is_err());
        assert!(validate_service(&svc("favicon.ico", "/foo")).is_err());
        // The character set alone would refuse it; the reserved list states it anyway, as for index.html.
        assert!(validate_service(&svc("runtime-config.json", "/foo")).is_err());
    }

    #[test]
    fn reject_name_with_slashes() {
        assert!(validate_service(&svc("my/svc", "/foo")).is_err());
        assert!(validate_service(&svc("my\\svc", "/foo")).is_err());
    }

    #[test]
    fn reject_name_with_spaces() {
        assert!(validate_service(&svc("my svc", "/foo")).is_err());
    }

    #[test]
    fn reject_name_with_special_chars() {
        assert!(validate_service(&svc("svc@name", "/foo")).is_err());
        assert!(validate_service(&svc("svc.name", "/foo")).is_err());
        assert!(validate_service(&svc("100%svc", "/foo")).is_err());
        assert!(validate_service(&svc("caf\u{e9}-svc", "/foo")).is_err());
        assert!(validate_service(&svc("svc#1", "/foo")).is_err());
    }

    #[test]
    fn accept_name_with_underscore_and_digits() {
        assert!(validate_service(&svc("svc_v2-42", "/foo")).is_ok());
        assert!(validate_service(&svc("SVC_NAME", "/foo")).is_ok());
    }

    #[test]
    fn accept_empty_listen_path() {
        assert!(validate_service(&svc("my-svc", "")).is_ok());
        assert!(validate_service(&svc("my-svc", "  ")).is_ok());
        assert!(validate_service(&svc("my-svc", "/")).is_ok());
    }

    #[test]
    fn accept_root_wildcard() {
        assert!(validate_service(&svc("my-svc", "/*")).is_ok());
        assert!(validate_service(&svc("my-svc", "*")).is_ok());
    }

    #[test]
    fn accept_scoped_wildcard() {
        assert!(validate_service(&svc("my-svc", "/v1/*")).is_ok());
        assert!(validate_service(&svc("my-svc", "/users/{id}")).is_ok());
    }

    #[test]
    fn reject_effective_pattern_hitting_internal() {
        assert!(validate_service(&svc("api", "/config")).is_err());
    }

    #[test]
    fn accept_valid_service() {
        assert!(validate_service(&svc("insee", "/v4/sirene/{siret}")).is_ok());
        assert!(validate_service(&svc("users-api", "/v1/users/{id}")).is_ok());
    }

    /// The relay appends the request's path to the target as text: a target must name its host, in its text, for
    /// the path never to name one. Each refused form is one a user may type or a file may hold (the interface trims what is typed, the API and an import do not); the URL parser (the
    /// HTTP client's) reads a host in some of them (`http:///x`, `http:x`), which saving refuses all the same.
    #[test]
    fn a_target_is_saved_only_when_it_names_its_host() {
        for target in [
            "http:",
            "http:/",
            "https:",
            "http:///x",
            "http:x",
            "http:/x",
            "http://",
            "http://user@/x",
            "http://:8080/x",
            "//svc/x",
            "svc:8080",
            "/relative",
            "localhost:8080/x",
            "http://\\x",
            " http://svc/ ",
            "http://svc ",
        ] {
            assert!(!target_names_its_host(target), "{target}");
            let mut s = svc("relay", "/v1/*");
            s.real_target_url = target.into();
            let refused = validate_service(&s).unwrap_err();
            assert_eq!(refused.field, "real_target_url", "{target}");
            s.is_mocked = true;
            assert!(
                validate_service(&s).is_err(),
                "{target}: mocked, its target still relays proxy rules"
            );
        }
        for target in [
            "http://svc",
            "https://svc:8443/a/b",
            "http://127.0.0.1:8080",
            "http://[::1]:8080/x",
            "http://u:p@svc/x",
            "http://svc?x=1",
            "http://svc#f",
            "HTTP://SVC/",
        ] {
            assert!(target_names_its_host(target), "{target}");
            let mut s = svc("relay", "/v1/*");
            s.real_target_url = target.into();
            assert!(validate_service(&s).is_ok(), "{target}");
        }
    }

    /// The relay speaks HTTP and HTTPS only; a target in another scheme names its host but never reached it, and
    /// saving says which scheme is wrong. The rule against the HTTP client itself is judged in `engine::proxy`.
    #[test]
    fn a_target_is_saved_only_in_a_scheme_the_relay_speaks() {
        for (target, scheme) in [
            ("ftp://svc", "ftp"),
            ("ws://svc", "ws"),
            ("wss://svc:8443/x", "wss"),
            ("file://h/x", "file"),
            ("foo://svc", "foo"),
            ("FTP://svc/", "ftp"),
        ] {
            assert!(target_names_its_host(target), "{target}");
            assert_eq!(unrelayed_scheme(target).as_deref(), Some(scheme));
            let mut s = svc("relay", "/v1/*");
            s.real_target_url = target.into();
            let refused = validate_service(&s).unwrap_err();
            assert_eq!(refused.field, "real_target_url", "{target}");
            assert!(
                refused.message.contains(&format!("{scheme}://")),
                "{target}: {}",
                refused.message
            );
            s.is_mocked = true;
            assert!(
                validate_service(&s).is_err(),
                "{target}: mocked, its target still relays proxy rules"
            );
        }
        for target in ["HTTP://svc", "https://svc", "Https://svc:8443/a"] {
            assert_eq!(unrelayed_scheme(target), None, "{target}");
            let mut s = svc("relay", "/v1/*");
            s.real_target_url = target.into();
            assert!(validate_service(&s).is_ok(), "{target}");
        }
    }

    #[test]
    fn accept_empty_target_when_purely_mocked() {
        // A purely mocked service: no target is fine while the rules answer (is_mocked stays true).
        let mut s = svc("purely-mocked", "/v1/*");
        s.real_target_url = "".into();
        s.is_mocked = true;
        assert!(validate_service(&s).is_ok());
    }

    #[test]
    fn reject_empty_target_without_is_mocked() {
        // A pure proxy without a target would forward every request to an empty URL.
        let mut s = svc("broken", "/v1/*");
        s.real_target_url = "".into();
        s.is_mocked = false;
        let err = validate_service(&s).unwrap_err();
        assert_eq!(err.field, "real_target_url");
    }

    #[test]
    fn reject_whitespace_only_target_without_is_mocked() {
        let mut s = svc("broken2", "/v1/*");
        s.real_target_url = "   ".into();
        s.is_mocked = false;
        assert!(validate_service(&s).is_err());
    }

    #[test]
    fn is_internal_route_works() {
        assert!(is_internal_route("/"));
        assert!(is_internal_route(""));
        assert!(is_internal_route("/api/services"));
        assert!(is_internal_route("/api"));
        assert!(is_internal_route("/index.html"));
        assert!(is_internal_route("/assets/main.js"));
        assert!(is_internal_route("/runtime-config.json"));
        assert!(!is_internal_route("/my-svc/foo"));
        assert!(!is_internal_route("/insee/v4/sirene/123"));
    }

    #[test]
    fn dot_segments_are_detected_literal_or_encoded() {
        for path in [
            "/svc/../admin",
            "/svc/./x",
            "/svc/%2e%2e/admin",
            "/svc/%2E./admin",
            "/svc/.%2e",
            "/svc/..",
        ] {
            assert!(has_dot_segment(path), "{path}");
        }
        for path in [
            "/svc/...",
            "/svc/a..b",
            "/svc/.hidden",
            "/svc/v1.2/x",
            "/svc/%2e%2e%2e",
            "/",
        ] {
            assert!(!has_dot_segment(path), "{path}");
        }
    }

    #[test]
    fn management_api_route_covers_the_api_whatever_the_case() {
        assert!(is_management_api_route("/api"));
        assert!(is_management_api_route("/api/services"));
        assert!(is_management_api_route("/api/auth/me"));
        assert!(is_management_api_route("/API/services"));
        assert!(is_management_api_route("/api/../api/config"));
    }

    #[test]
    fn management_api_route_excludes_the_spa_shell_and_service_traffic() {
        for path in [
            "/",
            "",
            "/index.html",
            "/assets/main.js",
            "/favicon.ico",
            "/runtime-config.json",
            "/my-svc/foo",
            "/abcde/my-svc/foo",
            "/apis/x",
            "/api-gateway/x",
        ] {
            assert!(!is_management_api_route(path), "{path}");
        }
    }

    #[test]
    fn reject_a_rule_whose_regex_does_not_compile() {
        let mut service = svc_with_rules("svc", &["r1"]);
        service.rules[0]
            .conditions
            .any_of
            .push(crate::models::Condition {
                source: crate::models::ConditionSource::QueryParam("id".into()),
                operator: crate::models::Operator::Regex("([0-9]+".into()),
            });
        let error = validate_service(&service).unwrap_err();
        assert!(error.message.contains("([0-9]+"), "{}", error.message);
        service.rules[0].conditions.any_of[0].operator =
            crate::models::Operator::Regex("^[0-9]+$".into());
        assert!(validate_service(&service).is_ok());
    }

    fn streaming(events: serde_json::Value) -> Service {
        let mut service = svc_with_rules("feed", &["log"]);
        service.rules[0].response.events = Some(serde_json::from_value(events).unwrap());
        service
    }

    fn event(delay_ms: u64) -> serde_json::Value {
        serde_json::json!({"data": "line", "delay_ms": delay_ms})
    }

    #[test]
    fn an_event_stream_is_accepted_up_to_each_bound_and_refused_one_past_it() {
        use crate::server::event_stream::{MAX_EVENT_DELAY_MS, MAX_EVENTS, MAX_STREAM_DURATION_MS};
        let refused = |events: serde_json::Value, words: &str| {
            let message = validate_service(&streaming(events)).unwrap_err().message;
            assert!(message.contains(words), "{message}");
        };
        let accepted = |events: serde_json::Value| validate_service(&streaming(events)).unwrap();

        refused(serde_json::json!({"events": []}), "at least one event");
        accepted(serde_json::json!({"events": vec![event(0); MAX_EVENTS]}));
        refused(
            serde_json::json!({"events": vec![event(0); MAX_EVENTS + 1]}),
            "1001 events",
        );
        accepted(serde_json::json!({"events": [event(MAX_EVENT_DELAY_MS)]}));
        refused(
            serde_json::json!({"events": [event(0), event(MAX_EVENT_DELAY_MS + 1)]}),
            "event 2 waits",
        );
        let whole = (MAX_STREAM_DURATION_MS / MAX_EVENT_DELAY_MS) as usize;
        accepted(serde_json::json!({"events": vec![event(MAX_EVENT_DELAY_MS); whole]}));
        let mut longer = vec![event(MAX_EVENT_DELAY_MS); whole];
        longer.push(event(1));
        refused(serde_json::json!({"events": longer}), "add up to 600001 ms");
        accepted(serde_json::json!({"cut_at": 1, "events": [event(0), event(0)]}));
        refused(
            serde_json::json!({"cut_at": 2, "events": [event(0), event(0)]}),
            "cut at event 3",
        );
        refused(
            serde_json::json!({"events": [{"event": "end\nof", "data": "x"}]}),
            "line break",
        );
    }

    #[test]
    fn reject_duplicate_rule_names() {
        assert!(validate_service(&svc_with_rules("svc", &["r1", "r1"])).is_err());
    }

    #[test]
    fn reject_duplicate_rule_names_case_insensitive() {
        assert!(validate_service(&svc_with_rules("svc", &["Rule-A", "rule-a"])).is_err());
    }

    #[test]
    fn accept_unique_rule_names() {
        assert!(validate_service(&svc_with_rules("svc", &["r1", "r2", "r3"])).is_ok());
    }

    #[test]
    fn reject_empty_rule_name() {
        assert!(validate_service(&svc_with_rules("svc", &[""])).is_err());
    }

    #[test]
    fn accept_same_rule_name_across_services() {
        assert!(validate_service(&svc_with_rules("svc-a", &["shared-rule"])).is_ok());
        assert!(validate_service(&svc_with_rules("svc-b", &["shared-rule"])).is_ok());
    }

    #[test]
    fn accept_valid_backup_filenames() {
        assert!(validate_backup_filename("mock-config-1690000000000-000001.yaml").is_ok());
        assert!(validate_backup_filename("pre-reset-1690000000000.yaml").is_ok());
    }

    #[test]
    fn reject_empty_backup_filename() {
        assert!(validate_backup_filename("").is_err());
        assert!(validate_backup_filename("   ").is_err());
    }

    #[test]
    fn reject_backup_filename_path_traversal() {
        assert!(validate_backup_filename("../mock-config.yaml").is_err());
        assert!(validate_backup_filename("../../etc/passwd").is_err());
        assert!(validate_backup_filename("protected/../../mock-config.yaml").is_err());
        assert!(validate_backup_filename("..\\mock-config.yaml").is_err());
    }

    #[test]
    fn reject_backup_filename_with_path_separators() {
        assert!(validate_backup_filename("protected/pre-reset-1.yaml").is_err());
        assert!(validate_backup_filename("subdir\\mock-config.yaml").is_err());
        assert!(validate_backup_filename("/etc/passwd").is_err());
    }

    #[test]
    fn reject_backup_filename_wrong_extension_or_charset() {
        assert!(validate_backup_filename("mock-config.txt").is_err());
        assert!(validate_backup_filename("mock config.yaml").is_err());
        assert!(validate_backup_filename("mock-config.yaml.bak").is_err());
        assert!(validate_backup_filename("caf\u{e9}.yaml").is_err());
    }

    #[test]
    fn only_known_fake_data_locales_round_trip() {
        let mut service = svc("orders", "");
        assert!(
            !yaml_serde::to_string(&service)
                .unwrap()
                .contains("fake_data_locale")
        );
        for code in [
            "xx", "", "fr", "it-IT", "fr-FR", "de-DE", "es-ES", "en-US", "en-GB",
        ] {
            service.fake_data_locale = Some(code.into());
            let result = validate_service(&service);
            if matches!(code, "xx" | "" | "fr") {
                assert_eq!(result.unwrap_err().field, "fake_data_locale");
            } else {
                result.unwrap();
                let yaml = yaml_serde::to_string(&service).unwrap();
                assert_eq!(yaml_serde::from_str::<Service>(&yaml).unwrap(), service);
            }
        }
    }
}
