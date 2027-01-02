//! `mimicway report`: what an instance started with this environment does, for whoever has to approve it. Its version
//! and the commit it was built from, where it listens, where it writes, every outbound flow and the limits in force.
//! It reads the environment and the configuration files, starts nothing, connects nowhere and writes nothing but its
//! answer.
//!
//! Its tests hold it to what the documentation says: the flows are the rows of "Every outbound network flow" in
//! docs/en/security.md, and the limits, without any setting, the numbers of the configuration table of README.md. Not
//! seen: a flow missing from both, which the system-call trace of the end-to-end job is there to catch
//! (scripts/syscall-trace.mjs).
use crate::auth::{AuthConfig, Provider};
use crate::engine::{AllowedTargets, ProxyClient};
use crate::models::MockConfig;
use crate::server::callbacks::written_origins;
use crate::server::{limits::Limits, mock_files, observation, request_log, suggestion};
use crate::store::{MockStore, saved};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;

/// The commit the binary was built from, given by the build as `MIMICWAY_COMMIT`: the release workflow and the
/// Dockerfile do. Reading it from .git instead would build the crate again after each commit.
const COMMIT: Option<&str> = option_env!("MIMICWAY_COMMIT");

/// One way out of the process: its name in the security model, and where it may lead with these settings.
struct Flow {
    name: &'static str,
    leads_to: String,
}

/// The report for a server that would listen on `bind_ip`, or why it would refuse to start.
pub fn report(bind_ip: IpAddr) -> Result<String, String> {
    let auth = AuthConfig::from_env()?;
    let allowed = AllowedTargets::from_setting(|name| std::env::var(name))?;
    let limits = Limits::from_env()?;
    let data_dir = MockStore::data_path();
    let mocks_dir = mock_files::directory();
    let config = match &mocks_dir {
        Some(directory) => Some(of_files(directory)?),
        None => stored(&data_dir)?,
    };
    let shown_dir = std::path::absolute(&data_dir).unwrap_or_else(|_| data_dir.clone());

    let mut out = String::new();
    let mut line = |text: String| {
        let _ = writeln!(out, "{text}");
    };
    line(format!("Mimicway {}", env!("CARGO_PKG_VERSION")));
    line(format!(
        "Commit: {}",
        COMMIT
            .filter(|commit| !commit.is_empty())
            .unwrap_or("not recorded by this build")
    ));
    line(format!("Optional features: {}", features()));
    line(String::new());
    line(format!(
        "Listens on: {}",
        SocketAddr::new(bind_ip, crate::settings::listen_port())
    ));
    #[cfg(feature = "tcp-mock")]
    for service in crate::tcp::config::TcpConfig::load(&data_dir).services {
        let address = SocketAddr::new(bind_ip, service.listen_port);
        line(format!(
            "Listens on: {address} (raw TCP mock {})",
            service.name
        ));
    }
    if let Some(directory) = &mocks_dir {
        let shown = std::path::absolute(directory).unwrap_or_else(|_| directory.clone());
        line(format!(
            "Reads its mocks from the files of: {}",
            shown.display()
        ));
    }
    line(format!("Writes under: {}", shown_dir.display()));
    line(format!(
        "Authentication: {}",
        if auth.enabled {
            "on"
        } else {
            "off, everyone who reaches it may change everything"
        }
    ));
    line(String::new());
    line("Outbound flows, no other one:".into());
    for flow in flows(&auth, allowed.as_ref(), config.as_ref()) {
        line(format!("- {}: {}", flow.name, flow.leads_to));
    }
    line(String::new());
    line("Limits in force (setting: value):".into());
    for (name, value) in limits_in_force(&limits) {
        line(format!("- {name}: {value}"));
    }
    Ok(out)
}

fn features() -> String {
    let compiled: Vec<&str> = [
        ("messaging-kafka", cfg!(feature = "messaging-kafka")),
        ("tcp-mock", cfg!(feature = "tcp-mock")),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
    .collect();
    if compiled.is_empty() {
        "none".into()
    } else {
        compiled.join(", ")
    }
}

/// The configuration of the files of `MOCKS_DIR`. What is wrong with them is for `mimicway validate` to say: it quotes
/// what they hold.
fn of_files(directory: &Path) -> Result<MockConfig, String> {
    let read =
        mock_files::read(&mock_files::Place::in_env(directory.to_path_buf())).map_err(|_| {
            let shown = directory.display();
            format!("the mocks of {shown} (MOCKS_DIR) cannot be used, `mimicway validate` says why")
        });
    read.map(|mocks| mocks.config)
}

/// The stored configuration, or none. A file that cannot be read stops the server at start: the report says so, and
/// where in the file, but not the words of the parser, which quote what the file holds.
fn stored(data_dir: &Path) -> Result<Option<MockConfig>, String> {
    let file = MockStore::config_file(data_dir);
    let content = match std::fs::read_to_string(&file) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(e) => return Err(format!("{} cannot be read: {e}", file.display())),
    };
    if let Some(why) = saved::newer(&content) {
        return Err(format!("{}: {why}", file.display()));
    }
    yaml_serde::from_str(&content).map(Some).map_err(|e| {
        let place = e
            .location()
            .map(|at| format!(" (line {}, column {})", at.line(), at.column()))
            .unwrap_or_default();
        format!("{} is not a configuration{place}", file.display())
    })
}

/// Where the services lead: scheme, host and port, without the credentials or the path a target may hold.
fn targets(config: Option<&MockConfig>) -> String {
    let Some(config) = config else {
        return "none yet, no configuration is stored".into();
    };
    let origins: BTreeSet<String> = config
        .services
        .iter()
        .filter(|service| !service.real_target_url.is_empty())
        .map(|service| {
            url::Url::parse(&service.real_target_url)
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
                .map_or_else(
                    || format!("nowhere for {}, its target being refused", service.name),
                    |url| url.origin().ascii_serialization(),
                )
        })
        .collect();
    listed(origins)
}

/// The addresses that rules call back whatever the request.
fn called_back(config: Option<&MockConfig>) -> String {
    let services = config.into_iter().flat_map(|config| &config.services);
    listed(services.flat_map(written_origins).collect())
}

fn listed(origins: BTreeSet<String>) -> String {
    if origins.is_empty() {
        return "none now".into();
    }
    origins.into_iter().collect::<Vec<_>>().join(", ")
}

fn flows(
    auth: &AuthConfig,
    allowed: Option<&AllowedTargets>,
    config: Option<&MockConfig>,
) -> Vec<Flow> {
    let targets = targets(config);
    let within = match allowed {
        Some(list) => format!("within PROXY_ALLOWED_TARGETS ({})", list.describe()),
        None => "wherever an editor points a service, PROXY_ALLOWED_TARGETS being unset".into(),
    };
    let through = if allowed.is_none()
        && ["http", "https"]
            .into_iter()
            .any(crate::settings::http_proxy_named)
    {
        ", through the HTTP proxy the environment names"
    } else {
        ""
    };
    vec![
        Flow {
            name: "Availability ping",
            leads_to: format!("the targets of its services, {within}; now: {targets}"),
        },
        Flow {
            name: "Proxy",
            leads_to: format!("the targets of its services, {within}{through}; now: {targets}"),
        },
        Flow {
            name: "Comparison",
            leads_to: format!(
                "the targets of its mocked services, when someone asks to compare, {within}{through}; now: {targets}"
            ),
        },
        Flow {
            name: "Callbacks",
            leads_to: format!(
                "the addresses its rules call once they have answered, or that the requests give them, {}; now: {}",
                match allowed {
                    Some(list) => format!("within PROXY_ALLOWED_TARGETS ({})", list.describe()),
                    None if crate::settings::listens_on_this_machine_only() => {
                        "wherever they lead but link-local and cloud metadata addresses, PROXY_ALLOWED_TARGETS being \
                         unset"
                            .into()
                    }
                    None => "wherever they lead but link-local and cloud metadata addresses, and loopback ones when a \
                             request gives them, PROXY_ALLOWED_TARGETS being unset"
                        .into(),
                },
                called_back(config)
            ),
        },
        Flow {
            name: "Target lookup",
            leads_to: match allowed {
                Some(_) => "the system's DNS resolver, when a target is saved and for the addresses that a service \
                            observed in automatic mode names"
                    .into(),
                None => "the system's DNS resolver, only for the addresses that a service observed in automatic mode \
                         names"
                    .into(),
            },
        },
        Flow {
            name: "Identity provider",
            leads_to: match auth.provider.as_deref() {
                Some(Provider::Keycloak(keycloak)) => origin_of(&keycloak.url, "KEYCLOAK_URL"),
                Some(Provider::OpenId(openid)) => format!(
                    "{}, and the addresses its discovery document names",
                    origin_of(&openid.issuer, "OIDC_ISSUER")
                ),
                None => "never, AUTH_ENABLED being off".into(),
            },
        },
        Flow {
            name: "Kafka",
            leads_to: kafka(),
        },
    ]
}

fn origin_of(address: &str, setting: &str) -> String {
    url::Url::parse(address).map_or_else(
        |_| format!("nowhere, {setting} cannot be read"),
        |url| {
            let origin = url.origin().ascii_serialization();
            if crate::settings::http_proxy_named(url.scheme()) {
                format!("{origin}, through the HTTP proxy the environment names")
            } else {
                origin
            }
        },
    )
}

#[cfg(feature = "messaging-kafka")]
fn kafka() -> String {
    let config = crate::messaging::KafkaConfig::from_env();
    if config.enabled {
        format!(
            "{} (KAFKA_BROKERS), and the brokers their cluster names",
            config.brokers.join(", ")
        )
    } else {
        "never, KAFKA_ENABLED being off".into()
    }
}

#[cfg(not(feature = "messaging-kafka"))]
fn kafka() -> String {
    "never, not compiled in".into()
}

/// Every setting that is a number, and its value: the ones the server reads, by the functions that read them.
fn limits_in_force(limits: &Limits) -> Vec<(&'static str, String)> {
    let mut all = limits.in_force();
    all.extend(MockStore::limits_in_force());
    let numbers = [
        ("PROXY_READ_TIMEOUT_SECS", ProxyClient::read_timeout_secs()),
        (
            "REQUEST_LOG_MAX_BODY_SIZE",
            request_log::max_body_size() as u64,
        ),
        ("REQUEST_LOG_MAX_ENTRIES", request_log::max_entries() as u64),
        (
            "TRAFFIC_OBSERVATION_MAX_BODY_SIZE",
            observation::max_body_size() as u64,
        ),
        (
            "TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE",
            observation::max_buffer_size() as u64,
        ),
        (
            "TRAFFIC_OBSERVATION_MAX_FAILED_CALLS",
            observation::max_failed_calls() as u64,
        ),
        (
            "TRAFFIC_OBSERVATION_MAX_KEYS",
            observation::max_keys() as u64,
        ),
        (
            "TRAFFIC_OBSERVATION_SAMPLES_PER_KEY",
            observation::samples_per_key() as u64,
        ),
        (
            "TRAFFIC_OBSERVATION_MIN_SAMPLES",
            suggestion::min_samples() as u64,
        ),
        #[cfg(feature = "messaging-kafka")]
        (
            "MESSAGE_LOG_TTL_MS",
            crate::messaging::message_log::ttl_ms(),
        ),
        #[cfg(feature = "messaging-kafka")]
        (
            "MESSAGE_LOG_MAX_BODY_SIZE",
            crate::messaging::message_log::max_body_size() as u64,
        ),
        #[cfg(feature = "tcp-mock")]
        (
            "TCP_MOCK_MAX_MESSAGE_SIZE",
            crate::tcp::listener::max_message_size() as u64,
        ),
    ];
    all.extend(numbers.map(|(name, value)| (name, value.to_string())));
    all
}
