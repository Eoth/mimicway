// The configuration schema, stored as YAML and exchanged as JSON by the API.
// MockConfig -> Service[] and Group[]
// Service -> Rule[] (first match wins)
// Rule -> method, sub_path, conditions, response, scripts
// A change here changes the stored files, the API and the UI at once.
use serde::{Deserialize, Serialize};

mod tables;
pub use tables::{Row, Table, Tables, TablesInReach};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MockConfig {
    pub services: Vec<Service>,
    pub groups: Vec<Group>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Group {
    pub name: String,
    pub code: String,
    #[serde(default)]
    pub admins: Vec<String>,
    #[serde(default)]
    pub members: Vec<String>,
    /// Read by the rules of all its services.
    #[serde(default, skip_serializing_if = "<[Table]>::is_empty")]
    pub tables: Tables,
    /// Scenarios of its rules that go together (`server::situations`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub situations: Vec<Situation>,
}

/// Several rules answer with a scenario of theirs at the same time: "the bank is down".
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Situation {
    pub name: String,
    #[serde(default)]
    pub answers: Vec<SituationAnswer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SituationAnswer {
    pub service: String,
    pub rule: String,
    pub scenario: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum WsdlMode {
    #[default]
    Auto,
    Proxy,
    Mock,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Service {
    pub name: String,
    #[serde(default)]
    pub listen_path: String,
    #[serde(default)]
    pub real_target_url: String,
    pub is_mocked: bool,
    // Read by no code: no response is ever rewritten from it (rules suggested from observed traffic are, see
    // `server::suggestion::links`, and relayed traffic never is). The service form stores its "SOAP" type in it.
    // Optional when read, so a configuration without it loads; still written, so a file saved now loads in a version
    // that requires it.
    #[serde(default)]
    pub rewrite_directory_urls: bool,
    pub group_name: Option<String>,
    #[serde(default)]
    pub wsdl_mode: WsdlMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fake_data_locale: Option<String>,
    /// The time its responses say it is, when that is not the time of the machine (`engine::clock`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<String>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// What the service keeps in memory and answers without a rule (`server::collections`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<Collection>,
    /// What its rules look a value of the request up in.
    #[serde(default, skip_serializing_if = "<[Table]>::is_empty")]
    pub tables: Tables,
    /// Set when automatic observation created this service (decision 4): which observation, and the fingerprint of
    /// what it wrote. Absent from a file that never used automatic mode, which loads and is written back unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic: Option<AutomaticMark>,
}

/// Items that calls create, read, change and delete: at `/orders/{id}`, their identifier is in the field `id`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Collection {
    pub path: String,
    /// A table in reach of the service, each row of which is an item the collection starts with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    /// The items the collection starts with, after those of its table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<serde_json::Map<String, serde_json::Value>>,
}

/// What automatic observation wrote (`server::automatic`): the service whose automatic observation wrote it, and the
/// fingerprint of what it wrote. Once the service or the rule differs from that fingerprint, a user changed it: automatic
/// mode never replaces it again, and undoing automatic mode keeps it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct AutomaticMark {
    pub observation: ObservationRef,
    pub fingerprint: String,
}

/// A service by its identity (group name, name), as the API names it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ObservationRef {
    pub name: String,
    pub group_name: Option<String>,
}

// Read through `RuleInput`, which also accepts the `pre_script` and `post_script` keys of earlier versions (see there).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(try_from = "RuleInput")]
pub struct Rule {
    pub name: String,
    pub method: String,
    pub sub_path: Option<String>,
    pub action: RuleAction,
    pub script: Option<String>,
    // For the editor only (matching and rendering never read it): which view of the rule form produced
    // `response.body` (json-paste, json-guided, xml-paste, xml-guided, text, advanced, empty), so that
    // RuleResponseSection.svelte reopens the same view instead of the advanced template. A missing key falls back to
    // guessing from the body's shape, never to a loading error.
    #[serde(default)]
    pub response_mode: Option<ResponseEditorMode>,
    pub conditions: ConditionGroup,
    pub response: MockResponse,
    /// The other answers of the rule, for the requests that name one (`server::scenarios`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenarios: Vec<Scenario>,
    /// The state the service must be in, and the one it goes to; absent from a rule that says neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<RuleState>,
    /// Set when automatic observation saved this rule (decision 4); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic: Option<AutomaticMark>,
}

/// An answer of a rule under a name: a refusal, a slow answer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Scenario {
    pub name: String,
    pub response: MockResponse,
}

/// The state of every service until a rule moves it (`server::states`).
pub const START: &str = "start";

/// What a rule says of the state of its service (`server::states`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct RuleState {
    /// The rule answers in this state only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_in: Option<String>,
    /// The state the service goes to once the rule has answered `after` times in the state it is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub go_to: Option<String>,
    /// 1 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u32>,
}

impl RuleState {
    /// The state it goes to, and after how many answers.
    pub fn next(&self) -> Option<(&str, u32)> {
        let go_to = self.go_to.as_deref()?;
        Some((go_to, self.after.unwrap_or(1)))
    }
}

impl Rule {
    /// The only state of the service it answers in, when it asks for one.
    pub fn only_in(&self) -> Option<&str> {
        self.state.as_ref()?.only_in.as_deref()
    }
}

/// A rule as a configuration file or the API gives it. Earlier versions had two more script blocks, `pre_script` and
/// `post_script`, run at the same moment as `script`, on the same request, without seeing each other's result. A file
/// written then still holds their keys: an empty block loads, while a block with code is refused with a message that
/// names it, because dropping it would change what the mock returns without anyone seeing it. The other fields are
/// those of `Rule`, with the same defaults.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct RuleInput {
    name: String,
    method: String,
    sub_path: Option<String>,
    #[serde(default)]
    action: RuleAction,
    /// Removed: refused when it holds code.
    pre_script: Option<String>,
    script: Option<String>,
    /// Removed: refused when it holds code.
    post_script: Option<String>,
    #[serde(default)]
    response_mode: Option<ResponseEditorMode>,
    #[serde(default)]
    conditions: ConditionGroup,
    response: MockResponse,
    #[serde(default)]
    scenarios: Vec<Scenario>,
    #[serde(default)]
    state: Option<RuleState>,
    #[serde(default)]
    automatic: Option<AutomaticMark>,
}

impl TryFrom<RuleInput> for Rule {
    type Error = String;

    fn try_from(input: RuleInput) -> Result<Self, String> {
        for (block, code) in [
            ("pre_script", &input.pre_script),
            ("post_script", &input.post_script),
        ] {
            if code.as_deref().is_some_and(|c| !c.trim().is_empty()) {
                return Err(removed_block_message(&input.name, block));
            }
        }
        Ok(Rule {
            name: input.name,
            method: input.method,
            sub_path: input.sub_path,
            action: input.action,
            script: input.script,
            response_mode: input.response_mode,
            conditions: input.conditions,
            response: input.response,
            scenarios: input.scenarios,
            state: input.state.filter(|state| *state != RuleState::default()),
            automatic: input.automatic,
        })
    }
}

fn removed_block_message(rule: &str, block: &str) -> String {
    format!(
        "the rule \"{rule}\" has code in its {block} block, which Mimicway no longer runs: move that code into the \
         rule's script (MIGRATING.md explains how), then load the configuration again"
    )
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ResponseEditorMode {
    JsonPaste,
    JsonGuided,
    XmlPaste,
    XmlGuided,
    Text,
    Advanced,
    Empty,
    Events,
    File,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    #[default]
    Mock,
    Proxy,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ConditionGroup {
    #[serde(default)]
    pub all_of: Vec<Condition>,
    #[serde(default)]
    pub any_of: Vec<Condition>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Condition {
    pub source: ConditionSource,
    pub operator: Operator,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", content = "key")]
pub enum ConditionSource {
    QueryParam(String),
    Header(String),
    JsonPointer(String),
    XPath(String),
    FormField(String),
    PathParam(String),
    BodyRaw,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", content = "value")]
pub enum Operator {
    Eq(String),
    Contains(String),
    Regex(String),
    Exists,
    /// The value is in a column of a table of the service: the rule answers with its row.
    InTable {
        table: String,
        column: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MockResponse {
    #[serde(default = "default_status")]
    pub status: u16,
    #[serde(default)]
    pub headers: Vec<HeaderEntry>,
    #[serde(default)]
    pub body: Vec<BodyFragment>,
    #[serde(default)]
    pub chaos: Option<ChaosConfig>,
    /// When set, the response is this sequence of server-sent events instead of `body`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<EventStream>,
    /// When set, the response is this file instead of `body`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<BodyFile>,
    /// Calls sent once this response is, one after the other (`server::callbacks`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callbacks: Vec<Callback>,
}

/// A call that a rule makes once it has answered, as the server it stands for would: a webhook. Its address, the values
/// of its headers and its body are templates, rendered with the request that was answered.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Callback {
    pub url: String,
    #[serde(default = "default_callback_method")]
    pub method: String,
    /// Milliseconds to wait before it, counted from the end of the response, or of the callback before it.
    #[serde(default)]
    pub delay_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<HeaderEntry>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
}

fn default_callback_method() -> String {
    "POST".into()
}

/// A file kept by `store::files`, sent byte for byte. Its content type is the header of the response.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct BodyFile {
    /// What the file is found by: the SHA-256 of its bytes, in lower-case hexadecimal.
    pub sha256: String,
    /// The name it had when it was chosen, for the form and the messages.
    pub name: String,
}

/// A response sent as server-sent events (`text/event-stream`): each event after its delay, then the end of the
/// response, or the connection dropped at `cut_at` for a client that must survive a stream cut in the middle.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EventStream {
    pub events: Vec<StreamEvent>,
    /// Index of the event replaced by the cut: the events before it are sent, then, after its delay, the connection
    /// is dropped with no end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_at: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct StreamEvent {
    /// The `event:` field; none sends a plain message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// A template, rendered like a body; each of its lines becomes a `data:` line.
    #[serde(default)]
    pub data: String,
    /// Milliseconds to wait before the event, counted from the previous one (from the response headers for the
    /// first).
    #[serde(default)]
    pub delay_ms: u64,
}

fn default_status() -> u16 {
    200
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct HeaderEntry {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type")]
pub enum BodyFragment {
    Literal {
        value: String,
    },
    PickFrom {
        values: Vec<String>,
    },
    FakeData {
        kind: FakeKind,
        /// The same seed always gives the same value; none draws one at each answer.
        #[serde(
            default,
            deserialize_with = "seed_text",
            skip_serializing_if = "Option::is_none"
        )]
        #[cfg_attr(test, schemars(with = "Option<SeedAsWritten>"))]
        seed: Option<String>,
    },
    Uuid,
    PathSegment {
        index: usize,
    },
    Template {
        template: String,
    },
}

/// A seed written by hand as a number (`seed: 42`) is the text of that number, as in a script: refused, it would have
/// the whole configuration refused with it.
fn seed_text<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Ok(
        Option::<SeedAsWritten>::deserialize(from)?.map(|seed| match seed {
            SeedAsWritten::Text(text) => text,
            SeedAsWritten::Number(number) => number.to_string(),
        }),
    )
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
enum SeedAsWritten {
    Text(String),
    Number(i64),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type")]
pub enum FakeKind {
    FirstName,
    LastName,
    Email,
    PhoneNumber,
    PhoneNumberFR,
    Integer { min: i64, max: i64 },
    CompanyName,
    StreetName,
    City,
    CityFR,
    Postcode,
    PostcodeFR,
    Siren,
    Siret,
    FullAddress,
    FullAddressFR,
    DatePast,
    DateFuture,
    TimestampMs,
    BoolRandom,
    LoremSentence,
    CountryFR,
    Iban,
    IbanFR,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ChaosConfig {
    #[serde(default)]
    pub delay_ms: Option<u64>,
    #[serde(default)]
    pub delay_min_ms: Option<u64>,
    #[serde(default)]
    pub delay_max_ms: Option<u64>,
    #[serde(default)]
    pub error_rate: Option<f64>,
    #[serde(default = "default_chaos_status")]
    pub error_status: u16,
    /// What an injected error is, in place of an answer of `error_status`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<Fault>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_per_second: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<CallLimit>,
}

/// Where the connection is closed (`server::faults`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum Fault {
    NoResponse,
    AfterHeaders,
    MidBody,
}

/// At most `calls` calls every `seconds`; the others get 429.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct CallLimit {
    pub calls: u32,
    pub seconds: u32,
}

fn default_chaos_status() -> u16 {
    500
}

impl MockConfig {
    pub fn empty() -> Self {
        Self {
            services: vec![],
            groups: vec![],
        }
    }

    /// `(service, group)` for every service whose `group_name` names no group of the configuration. Such a
    /// service has no group code, so its URL and its permissions silently fall back to the ungrouped ones.
    #[cfg(test)]
    pub fn unknown_group_references(&self) -> Vec<(&str, &str)> {
        self.services
            .iter()
            .filter_map(|s| {
                let group = s.group_name.as_deref()?;
                (!self.groups.iter().any(|g| g.name == group)).then_some((s.name.as_str(), group))
            })
            .collect()
    }

    /// Gives every service after the first of its (group, name) slot a free name, `name-2`, `name-3`..., and returns
    /// `(group, old name, new name)` for each. Versions before 0.2.0 could save two services in one slot: routing only
    /// ever reached the first (so no served URL changes), and the interface, which lists services by name within their
    /// group, failed to render. The suffix keeps the name valid: same characters, and a dash no group code has.
    pub fn rename_duplicate_services(&mut self) -> Vec<(Option<String>, String, String)> {
        let mut taken: std::collections::HashSet<(Option<String>, String)> = self
            .services
            .iter()
            .map(|s| (s.group_name.clone(), s.name.clone()))
            .collect();
        let mut seen = std::collections::HashSet::new();
        let mut renamed = Vec::new();
        for service in &mut self.services {
            if seen.insert((service.group_name.clone(), service.name.clone())) {
                continue;
            }
            let free = (2u64..)
                .map(|n| format!("{}-{n}", service.name))
                .find(|candidate| !taken.contains(&(service.group_name.clone(), candidate.clone())))
                .unwrap_or_default();
            taken.insert((service.group_name.clone(), free.clone()));
            seen.insert((service.group_name.clone(), free.clone()));
            let old = std::mem::replace(&mut service.name, free.clone());
            renamed.push((service.group_name.clone(), old, free));
        }
        renamed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> MockConfig {
        MockConfig {
            services: vec![Service {
                tables: Default::default(),
                collections: Vec::new(),
                name: "service-a".into(),

                listen_path: "/service-a/*".into(),
                real_target_url: "http://service-a.default.svc:8080".into(),
                is_mocked: true,
                rewrite_directory_urls: false,
                group_name: None,
                wsdl_mode: WsdlMode::default(),
                fake_data_locale: None,
                clock: None,
                rules: vec![Rule {
                    state: None,
                    name: "rule-login-ok".into(),
                    method: "GET".into(),
                    sub_path: None,
                    action: RuleAction::default(),
                    script: None,
                    response_mode: None,
                    conditions: ConditionGroup {
                        all_of: vec![
                            Condition {
                                source: ConditionSource::Header("x-env".into()),
                                operator: Operator::Eq("staging".into()),
                            },
                            Condition {
                                source: ConditionSource::JsonPointer("/user/role".into()),
                                operator: Operator::Contains("admin".into()),
                            },
                        ],
                        any_of: vec![Condition {
                            source: ConditionSource::QueryParam("debug".into()),
                            operator: Operator::Exists,
                        }],
                    },
                    response: MockResponse {
                        status: 200,
                        headers: vec![HeaderEntry {
                            name: "Content-Type".into(),
                            value: "application/json".into(),
                        }],
                        body: vec![
                            BodyFragment::Literal {
                                value: r#"{"id":""#.into(),
                            },
                            BodyFragment::Uuid,
                            BodyFragment::Literal {
                                value: r#"","name":""#.into(),
                            },
                            BodyFragment::FakeData {
                                kind: FakeKind::FirstName,
                                seed: None,
                            },
                            BodyFragment::Literal {
                                value: r#"","status":""#.into(),
                            },
                            BodyFragment::PickFrom {
                                values: vec!["active".into(), "pending".into()],
                            },
                            BodyFragment::Literal {
                                value: r#""}"#.into(),
                            },
                        ],
                        chaos: Some(ChaosConfig {
                            delay_ms: Some(150),
                            delay_min_ms: None,
                            delay_max_ms: None,
                            error_rate: Some(0.1),
                            error_status: 503,
                            fault: None,
                            bytes_per_second: None,
                            limit: None,
                        }),
                        events: None,
                        file: None,
                        callbacks: Vec::new(),
                    },
                    automatic: None,
                    scenarios: Vec::new(),
                }],
                automatic: None,
            }],
            groups: vec![],
        }
    }

    fn named(name: &str, group: Option<&str>) -> Service {
        let mut service = sample_config().services.remove(0);
        service.name = name.into();
        service.group_name = group.map(str::to_string);
        service
    }

    fn slots(config: &MockConfig) -> Vec<(Option<&str>, &str)> {
        config
            .services
            .iter()
            .map(|s| (s.group_name.as_deref(), s.name.as_str()))
            .collect()
    }

    #[test]
    fn duplicate_services_get_a_free_name_and_the_first_keeps_its_own() {
        let mut config = MockConfig {
            services: vec![
                named("users", None),
                named("users", None),
                named("users-2", None),
                named("users", Some("team-a")),
                named("users", None),
            ],
            groups: vec![],
        };
        let renamed = config.rename_duplicate_services();
        assert_eq!(
            slots(&config),
            vec![
                (None, "users"),
                (None, "users-3"),
                (None, "users-2"),
                (Some("team-a"), "users"),
                (None, "users-4"),
            ],
            "a suffix never takes the name of a later service, and namesakes of other groups stay as they are"
        );
        assert_eq!(
            renamed,
            vec![
                (None, "users".to_string(), "users-3".to_string()),
                (None, "users".to_string(), "users-4".to_string())
            ]
        );
        for service in &config.services {
            assert!(crate::server::validation::validate_service(service).is_ok());
        }
    }

    #[test]
    fn a_configuration_without_duplicates_is_left_alone() {
        let mut config = MockConfig {
            services: vec![named("users", None), named("users", Some("team-a"))],
            groups: vec![],
        };
        let before = config.clone();
        assert!(config.rename_duplicate_services().is_empty());
        assert_eq!(config, before);
    }

    #[test]
    fn roundtrip_yaml_serialization() {
        let config = sample_config();
        let yaml = yaml_serde::to_string(&config).expect("serialize");
        let parsed: MockConfig = yaml_serde::from_str(&yaml).expect("deserialize");
        assert_eq!(config, parsed);
    }

    #[test]
    fn deserialize_minimal_service() {
        let yaml = r#"
services:
  - name: svc
    listen_path: /svc/*
    real_target_url: http://svc:80
    is_mocked: false
    rewrite_directory_urls: false
    group_name: ~
    wsdl_mode: auto
    rules: []
groups: []
"#;
        let config: MockConfig = yaml_serde::from_str(yaml).expect("deserialize");
        assert_eq!(config.services.len(), 1);
        assert!(config.services[0].rules.is_empty());
        assert!(!config.services[0].is_mocked);
    }

    #[test]
    fn deserialize_rule_without_response_mode_defaults_to_none() {
        // response_mode only drives the editor: a configuration written without it must still load. This YAML leaves the
        // key out on purpose.
        let yaml = r#"
services:
  - name: svc
    listen_path: /svc/*
    real_target_url: http://svc:80
    is_mocked: true
    rewrite_directory_urls: false
    group_name: ~
    wsdl_mode: auto
    rules:
      - name: legacy-rule
        method: GET
        sub_path: ~
        action: mock
        pre_script: ~
        script: ~
        post_script: ~
        conditions:
          all_of: []
          any_of: []
        response:
          status: 200
          body:
            - type: Literal
              value: ok
groups: []
"#;
        let config: MockConfig = yaml_serde::from_str(yaml).expect("deserialize");
        assert_eq!(config.services[0].rules[0].response_mode, None);
    }

    /// A configuration of one rule whose `pre_script` and `post_script` keys hold `pre` and `post`, as YAML.
    fn rule_with_removed_blocks(pre: &str, post: &str) -> String {
        format!(
            r#"
services:
  - name: svc
    listen_path: /svc/*
    real_target_url: http://svc:80
    is_mocked: true
    group_name: ~
    wsdl_mode: auto
    rules:
      - name: old-rule
        method: GET
        sub_path: ~
        action: mock
        pre_script: {pre}
        script: '"kept"'
        post_script: {post}
        conditions: {{ all_of: [], any_of: [] }}
        response: {{ body: [] }}
groups: []
"#
        )
    }

    #[test]
    fn empty_removed_script_blocks_load_and_are_not_written_back() {
        for (pre, post) in [("~", "~"), ("''", "'   '"), ("~", "''")] {
            let config: MockConfig = yaml_serde::from_str(&rule_with_removed_blocks(pre, post))
                .unwrap_or_else(|e| panic!("{pre} / {post}: {e}"));
            assert_eq!(
                config.services[0].rules[0].script.as_deref(),
                Some("\"kept\"")
            );
            let written = yaml_serde::to_string(&config).unwrap();
            assert!(
                !written.contains("pre_script") && !written.contains("post_script"),
                "{written}"
            );
        }
    }

    #[test]
    fn a_removed_script_block_with_code_is_refused_with_its_rule_and_name() {
        for (pre, post, block) in [
            ("'40 + 2'", "~", "pre_script"),
            ("~", "'#{ a: 1 }'", "post_script"),
        ] {
            let error = yaml_serde::from_str::<MockConfig>(&rule_with_removed_blocks(pre, post))
                .expect_err("a block with code must not be dropped")
                .to_string();
            assert!(
                error.contains("\"old-rule\"") && error.contains(block),
                "{error}"
            );
        }
        // The API reads the same type from JSON.
        let error = serde_json::from_str::<Rule>(
            r#"{"name":"r","method":"GET","sub_path":null,"action":"mock","post_script":"1",
                "conditions":{"all_of":[],"any_of":[]},"response":{"body":[]}}"#,
        )
        .expect_err("refused from JSON too")
        .to_string();
        assert!(error.contains("post_script"), "{error}");
    }

    #[test]
    fn response_mode_roundtrip_through_yaml() {
        let mut config = sample_config();
        config.services[0].rules[0].response_mode = Some(ResponseEditorMode::JsonPaste);
        let yaml = yaml_serde::to_string(&config).expect("serialize");
        assert!(yaml.contains("response_mode: json-paste"));
        let parsed: MockConfig = yaml_serde::from_str(&yaml).expect("deserialize");
        assert_eq!(
            parsed.services[0].rules[0].response_mode,
            Some(ResponseEditorMode::JsonPaste)
        );
    }

    #[test]
    fn deserialize_all_condition_sources() {
        let yaml = r#"
services:
  - name: test
    listen_path: /t/*
    real_target_url: http://t:80
    is_mocked: true
    rewrite_directory_urls: false
    group_name: ~
    wsdl_mode: auto
    rules:
      - name: all-sources
        method: ANY
        sub_path: ~
        action: mock
        pre_script: ~
        script: ~
        post_script: ~
        conditions:
          all_of:
            - source: { type: QueryParam, key: q }
              operator: { type: Eq, value: "1" }
            - source: { type: Header, key: x-test }
              operator: { type: Contains, value: foo }
            - source: { type: JsonPointer, key: "/a/b" }
              operator: { type: Regex, value: "^ok$" }
            - source: { type: XPath, key: "Envelope/Body/id" }
              operator: { type: Exists }
            - source: { type: FormField, key: username }
              operator: { type: Eq, value: admin }
            - source: { type: BodyRaw }
              operator: { type: Contains, value: hello }
          any_of: []
        response:
          status: 201
          body:
            - type: Literal
              value: ok
groups: []
"#;
        let config: MockConfig = yaml_serde::from_str(yaml).expect("deserialize");
        let rule = &config.services[0].rules[0];
        assert_eq!(rule.conditions.all_of.len(), 6);
        assert_eq!(rule.response.status, 201);
    }

    #[test]
    fn deserialize_all_body_fragments() {
        let yaml = r#"
services:
  - name: frag
    listen_path: /f/*
    real_target_url: http://f:80
    is_mocked: true
    rewrite_directory_urls: false
    group_name: ~
    wsdl_mode: auto
    rules:
      - name: fragments
        method: ANY
        sub_path: ~
        action: mock
        pre_script: ~
        script: ~
        post_script: ~
        conditions: {}
        response:
          body:
            - type: Literal
              value: "start"
            - type: Uuid
            - type: PickFrom
              values: [a, b, c]
            - type: FakeData
              kind: { type: FirstName }
            - type: FakeData
              kind: { type: LastName }
            - type: FakeData
              kind: { type: Email }
            - type: FakeData
              kind: { type: PhoneNumberFR }
            - type: FakeData
              kind: { type: Integer, min: 1, max: 100 }
            - type: PathSegment
              index: 2
groups: []
"#;
        let config: MockConfig = yaml_serde::from_str(yaml).expect("deserialize");
        let body = &config.services[0].rules[0].response.body;
        assert_eq!(body.len(), 9);
        assert_eq!(body[8], BodyFragment::PathSegment { index: 2 });
    }

    #[test]
    fn deserialize_chaos_config() {
        let yaml = r#"
services:
  - name: chaos
    listen_path: /c/*
    real_target_url: http://c:80
    is_mocked: true
    rewrite_directory_urls: false
    group_name: ~
    wsdl_mode: auto
    rules:
      - name: chaos-rule
        method: ANY
        sub_path: ~
        action: mock
        pre_script: ~
        script: ~
        post_script: ~
        conditions: {}
        response:
          body:
            - type: Literal
              value: err
          chaos:
            delay_ms: 500
            error_rate: 0.25
            error_status: 502
groups: []
"#;
        let config: MockConfig = yaml_serde::from_str(yaml).expect("deserialize");
        let chaos = config.services[0].rules[0]
            .response
            .chaos
            .as_ref()
            .expect("chaos present");
        assert_eq!(chaos.delay_ms, Some(500));
        assert_eq!(chaos.error_rate, Some(0.25));
        assert_eq!(chaos.error_status, 502);
    }

    #[test]
    fn chaos_defaults() {
        let yaml = r#"
services:
  - name: def
    listen_path: /d/*
    real_target_url: http://d:80
    is_mocked: true
    rewrite_directory_urls: false
    group_name: ~
    wsdl_mode: auto
    rules:
      - name: no-chaos
        method: ANY
        sub_path: ~
        action: mock
        pre_script: ~
        script: ~
        post_script: ~
        conditions: {}
        response:
          body:
            - type: Literal
              value: ok
groups: []
"#;
        let config: MockConfig = yaml_serde::from_str(yaml).expect("deserialize");
        assert!(config.services[0].rules[0].response.chaos.is_none());
    }

    #[test]
    fn empty_config() {
        let config = MockConfig::empty();
        assert!(config.services.is_empty());
        let yaml = yaml_serde::to_string(&config).expect("serialize");
        let parsed: MockConfig = yaml_serde::from_str(&yaml).expect("deserialize");
        assert_eq!(config, parsed);
    }

    #[test]
    fn status_defaults_to_200() {
        let yaml = r#"
services:
  - name: s
    listen_path: /s/*
    real_target_url: http://s:80
    is_mocked: true
    rewrite_directory_urls: false
    group_name: ~
    wsdl_mode: auto
    rules:
      - name: r
        method: GET
        sub_path: ~
        action: mock
        pre_script: ~
        script: ~
        post_script: ~
        conditions: {}
        response:
          body:
            - type: Literal
              value: hi
groups: []
"#;
        let config: MockConfig = yaml_serde::from_str(yaml).expect("deserialize");
        assert_eq!(config.services[0].rules[0].response.status, 200);
    }

    #[test]
    fn rule_action_proxy_roundtrip() {
        let yaml = r#"
services:
  - name: s
    listen_path: /s/*
    real_target_url: http://s:80
    is_mocked: true
    rewrite_directory_urls: false
    group_name: ~
    wsdl_mode: auto
    rules:
      - name: proxy-rule
        method: ANY
        sub_path: ~
        action: proxy
        pre_script: ~
        script: ~
        post_script: ~
        conditions: {}
        response:
          body:
            - type: Literal
              value: unused
      - name: mock-rule
        method: ANY
        sub_path: ~
        action: mock
        pre_script: ~
        script: ~
        post_script: ~
        conditions: {}
        response:
          body:
            - type: Literal
              value: mocked
groups: []
"#;
        let config: MockConfig = yaml_serde::from_str(yaml).expect("deserialize");
        assert_eq!(config.services[0].rules[0].action, RuleAction::Proxy);
        assert_eq!(config.services[0].rules[1].action, RuleAction::Mock);

        let re_yaml = yaml_serde::to_string(&config).expect("serialize");
        let re_parsed: MockConfig = yaml_serde::from_str(&re_yaml).expect("re-deserialize");
        assert_eq!(config, re_parsed);
    }

    #[test]
    fn deserialize_config_with_groups() {
        let yaml = r#"
services:
  - name: svc
    listen_path: /svc/*
    real_target_url: http://svc:80
    is_mocked: true
    rewrite_directory_urls: false
    group_name: team-a
    wsdl_mode: auto
    rules: []
groups:
  - name: team-a
    code: tma01
    admins:
      - lead
    members:
      - dev1
      - dev2
"#;
        let config: MockConfig = yaml_serde::from_str(yaml).expect("deserialize");
        assert_eq!(config.groups.len(), 1);
        assert_eq!(config.groups[0].name, "team-a");
        assert_eq!(config.groups[0].admins, vec!["lead"]);
        assert_eq!(config.groups[0].members, vec!["dev1", "dev2"]);
        assert_eq!(config.services[0].group_name.as_deref(), Some("team-a"));
    }

    #[test]
    fn groups_roundtrip_serialization() {
        let config = MockConfig {
            services: vec![],
            groups: vec![Group {
                name: "team-x".into(),
                code: "tmx01".into(),
                admins: vec!["admin1".into()],
                members: vec!["user1".into(), "user2".into()],
                tables: Default::default(),
                situations: Vec::new(),
            }],
        };
        let yaml = yaml_serde::to_string(&config).expect("serialize");
        let parsed: MockConfig = yaml_serde::from_str(&yaml).expect("deserialize");
        assert_eq!(config, parsed);
    }

    #[test]
    fn wsdl_mode_mock_roundtrip() {
        let yaml = r#"
services:
  - name: svc
    listen_path: /svc/*
    real_target_url: http://svc:80
    is_mocked: true
    rewrite_directory_urls: false
    group_name: ~
    wsdl_mode: mock
    rules: []
groups: []
"#;
        let config: MockConfig = yaml_serde::from_str(yaml).expect("deserialize");
        assert_eq!(config.services[0].wsdl_mode, WsdlMode::Mock);
        let re_yaml = yaml_serde::to_string(&config).expect("serialize");
        let re_parsed: MockConfig = yaml_serde::from_str(&re_yaml).expect("re-deserialize");
        assert_eq!(re_parsed.services[0].wsdl_mode, WsdlMode::Mock);
    }

    #[test]
    fn the_directory_rewriting_flag_may_be_missing_or_set_and_changes_nothing() {
        let yaml = |flag: &str| {
            format!(
                "services:\n  - name: svc\n    listen_path: /svc/*\n    real_target_url: http://svc:80\n    \
                 is_mocked: false\n{flag}    group_name: ~\n    wsdl_mode: auto\n    rules: []\ngroups: []\n"
            )
        };
        let missing: MockConfig = yaml_serde::from_str(&yaml("")).expect("without the flag");
        assert!(!missing.services[0].rewrite_directory_urls);
        let set: MockConfig = yaml_serde::from_str(&yaml("    rewrite_directory_urls: true\n"))
            .expect("with the flag");
        assert!(set.services[0].rewrite_directory_urls);
    }

    /// The files written by the YAML library Mimicway used up to 0.5.3, over strings that YAML has to quote, fold or
    /// escape: read as what they held, and written back to the byte, so that a diff between two backups shows what a
    /// user changed and nothing else.
    #[test]
    fn a_configuration_file_reads_and_writes_as_in_the_versions_before() {
        let held: MockConfig =
            serde_json::from_str(include_str!("golden/strings.json")).expect("the configuration");
        let file = include_str!("golden/strings.yaml");
        assert_eq!(
            yaml_serde::from_str::<MockConfig>(file).expect("read"),
            held
        );
        assert_eq!(yaml_serde::to_string(&held).expect("written"), file);
    }
}
