// Starts Mimicway: reads the environment, then serves the library's router (lib.rs holds the server itself).
// No unsafe Rust, tests included (lib.rs says why).
#![forbid(unsafe_code)]

use mimicway::auth::tokens::ApiTokens;
use mimicway::auth::{AuthConfig, SignIn};
use mimicway::engine::script::ScriptEngine;
use mimicway::engine::{AllowedTargets, ProxyClient};
use mimicway::server::browser_guard::BrowserGuard;
use mimicway::server::mock_files;
use mimicway::server::ping::PingCache;
use mimicway::server::request_log::RequestLog;
use mimicway::server::{AppState, build_router_with};
use std::io::Write;

// Counts the bytes each thread holds, which a script run reads to stop at its memory budget
// (engine/script_budget.rs). The system allocator underneath, unchanged.
#[global_allocator]
static ALLOCATOR: mimicway_alloc::Counting = mimicway_alloc::Counting;
use mimicway::store::{MockStore, audit};

// Reads the configuration from the environment, loads the stored mocks, builds the proxy, the client of the identity provider (when
// authentication is on) and the script engine, then serves HTTP until SIGTERM or Ctrl+C.
#[tokio::main]
async fn main() {
    match command(std::env::args_os().skip(1)) {
        Ok(Command::Serve) => {}
        Ok(Command::Report) => {
            match bind_address().and_then(mimicway::report::report) {
                Ok(report) => print!("{report}"),
                Err(message) => exit_with(&message),
            }
            return;
        }
        Ok(Command::Validate(directory)) => {
            match mock_files::read(&mock_files::Place::in_env(directory)) {
                Ok(mocks) => {
                    let (services, groups) =
                        (mocks.config.services.len(), mocks.config.groups.len());
                    println!(
                        "Valid. Files: {}; services: {services}; groups: {groups}.",
                        mocks.read
                    );
                    return;
                }
                Err(problems) => {
                    eprintln!("{}", mock_files::listed(&problems));
                    std::process::exit(1)
                }
            }
        }
        Ok(Command::Schema) => {
            print!("{}", mock_files::SCHEMA);
            return;
        }
        Err(usage) => {
            eprintln!("{usage}");
            std::process::exit(2)
        }
    }

    let (filter, legacy_log_filter) = log_filter(std::env::var("RUST_LOG").ok().as_deref());
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_new(&filter)
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(DEFAULT_LOG_FILTER)),
        )
        .init();
    if legacy_log_filter {
        tracing::warn!(
            "RUST_LOG names light_mock, the former name of this program: read as mimicway, please update it"
        );
    }

    let bind_ip = bind_address().unwrap_or_else(|message| exit_with(&message));

    let auth_config = AuthConfig::from_env().unwrap_or_else(|message| exit_with(&message));

    let allowed = AllowedTargets::from_setting(|name| std::env::var(name));
    let proxy = match allowed.unwrap_or_else(|message| exit_with(&message)) {
        Some(targets) => {
            tracing::info!(
                targets = %targets.describe(),
                "proxy targets restricted by PROXY_ALLOWED_TARGETS"
            );
            ProxyClient::restricted(targets)
        }
        None => {
            tracing::info!("proxy targets: any (PROXY_ALLOWED_TARGETS unset)");
            ProxyClient::new()
        }
    };

    let data_dir = MockStore::data_path();
    let store = match mock_files::directory() {
        Some(directory) => {
            let shown = directory.display().to_string();
            let read = mock_files::open(&data_dir, directory).await;
            let store = read.unwrap_or_else(|e| {
                exit_with(&format!(
                    "cannot use the mocks of {shown} (MOCKS_DIR):\n{e}"
                ))
            });
            tracing::info!(directory = %shown, "mocks read from files: they are changed there, not in the interface");
            store
        }
        None => MockStore::load_or_init(&data_dir)
            .await
            .unwrap_or_else(|e| {
                exit_with(&format!(
                    "cannot load the configuration from {} (DATA_PATH): {e}",
                    data_dir.display()
                ))
            }),
    };

    let ui = mimicway::server::ui_files::UiSource::from_env();

    let port = mimicway::server::listen_port();

    let sign_in =
        SignIn::open(&auth_config, &data_dir).unwrap_or_else(|message| exit_with(&message));
    match sign_in.as_deref() {
        None if AuthConfig::off_by_mistake() => tracing::warn!(
            "auth disabled, although the settings seem to want it: AUTH_ENABLED must be true. Whoever reaches this \
             server may change everything"
        ),
        None => tracing::info!("auth disabled"),
        Some(SignIn::Password(keycloak)) => tracing::warn!(
            realm = %keycloak.realm_url(),
            "auth enabled: people type their Keycloak password in Mimicway, a way of signing in that OAuth 2.1 drops; \
             OIDC_ISSUER sends them to the page of Keycloak instead"
        ),
        Some(SignIn::Redirect(openid)) => {
            let settings = openid.settings();
            tracing::info!(issuer = %settings.issuer, "auth enabled: people sign in on the page of their provider");
            if settings.sign_in_groups.is_empty() {
                tracing::warn!(
                    "OIDC_SIGN_IN_GROUPS is empty: whoever the provider lets in may sign in"
                );
            }
            let openid = openid.clone();
            tokio::spawn(async move { openid.check().await });
        }
    }
    // Read with authentication off too: the tokens follow the groups that change meanwhile.
    let config = store.snapshot().await;
    let api_tokens = ApiTokens::open(&data_dir, store.source().is_none().then_some(&config))
        .unwrap_or_else(|why| exit_with(&why));

    #[cfg(feature = "messaging-kafka")]
    let messaging = {
        let kafka_config = mimicway::messaging::KafkaConfig::from_env();
        let message_log = mimicway::messaging::message_log::MessageLog::new();
        let publisher = if kafka_config.enabled {
            tracing::info!(
                topic = %kafka_config.listen_topic,
                brokers = ?kafka_config.brokers,
                "messaging: Kafka enabled, starting consumer"
            );
            mimicway::messaging::consumer::spawn(
                kafka_config.clone(),
                store.clone(),
                message_log.clone(),
            )
        } else {
            tracing::info!("messaging: Kafka disabled (KAFKA_ENABLED=false)");
            mimicway::messaging::consumer::Publisher::None
        };
        mimicway::messaging::MessagingState {
            message_log,
            reply_topic: kafka_config.reply_topic,
            publisher,
        }
    };

    // Raw TCP mocks listen on their own ports, next to the HTTP server, and are reconfigured live through the API
    // (TcpRuntime::replace). Their tasks are detached: on shutdown only HTTP is drained, and open TCP connections are
    // cut, since a binary protocol has no generic way to end a session cleanly from the server side anyway.
    #[cfg(feature = "tcp-mock")]
    let tcp_runtime = mimicway::tcp::TcpRuntime::load_and_spawn(&data_dir, bind_ip).await;

    let state = AppState {
        store,
        proxy,
        sequences: Default::default(),
        request_log: RequestLog::new(),
        states: Default::default(),
        collections: Default::default(),
        situations: Default::default(),
        call_limits: Default::default(),
        callbacks: Default::default(),
        auth_config,
        sign_in,
        api_tokens,
        script_engine: ScriptEngine::new(),
        ping_cache: PingCache::new(),
        observation: mimicway::server::observation::ObservationState::new(),
        #[cfg(feature = "messaging-kafka")]
        messaging,
        #[cfg(feature = "tcp-mock")]
        tcp_runtime,
    };

    let store_for_shutdown = state.store.clone();
    let auth_enabled = state.auth_config.enabled;
    let guard = BrowserGuard::from_env().with_host_check(
        std::env::var("ALLOWED_HOSTS").ok().as_deref(),
        bind_ip.is_loopback(),
        auth_enabled,
    );
    log_host_check(guard.host_names(), bind_ip.is_loopback(), auth_enabled);
    tracing::info!(ui = %ui.describe(), "serving the UI");
    let limits =
        mimicway::server::limits::Limits::from_env().unwrap_or_else(|message| exit_with(&message));
    tracing::info!(limits = %limits.describe(), "bounds on clients");
    let app = build_router_with(state, ui, guard, limits.clone());
    // Once the router listens to the changes of the store.
    let (who, via) = (audit::Who::Server, "the files of MOCKS_DIR".into());
    let following = mock_files::follow(store_for_shutdown.clone());
    tokio::spawn(audit::acting(who, via, following));
    let addr = std::net::SocketAddr::new(bind_ip, port);

    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| {
            exit_with(&format!(
                "cannot listen on {addr}: {e} (another process may use the port; see PORT and BIND_ADDRESS)"
            ))
        });
    let addr = listener
        .local_addr()
        .unwrap_or_else(|e| exit_with(&format!("cannot read the listening address: {e}")));
    if bind_ip.is_loopback() {
        tracing::info!(
            addr = %addr,
            "Mimicway listening on this machine only (set BIND_ADDRESS=0.0.0.0 to accept remote connections)"
        );
    } else {
        tracing::info!(addr = %addr, "Mimicway listening");
    }
    // An output closed by whoever started the server stops nothing.
    let _ = writeln!(
        std::io::stdout(),
        "Open Mimicway in a browser: {}",
        interface_url(addr)
    );

    mimicway::server::limits::serve(listener, app, &limits, shutdown_signal()).await;

    // Changes are written to disk in the background: drain that queue before exiting, so a normal stop keeps the last
    // changes. A SIGKILL or a crash can still lose the writes still queued.
    tracing::info!("draining pending config writes before exit");
    store_for_shutdown.flush().await;
}

fn interface_url(addr: std::net::SocketAddr) -> String {
    if addr.ip().is_unspecified() {
        format!("http://localhost:{}/", addr.port())
    } else {
        format!("http://{addr}/")
    }
}

#[derive(Debug, PartialEq)]
enum Command {
    Serve,
    Report,
    /// Whether the files of a directory are mocks a server would load (`MOCKS_DIR`).
    Validate(std::path::PathBuf),
    /// The JSON Schema of these files.
    Schema,
}

/// What the arguments ask for. Anything else is refused: a server started by a misspelt argument would be taken for an
/// answer.
fn command(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<Command, &'static str> {
    match (args.next(), args.next(), args.next()) {
        (None, ..) => Ok(Command::Serve),
        (Some(name), None, _) if name == "report" => Ok(Command::Report),
        (Some(name), None, _) if name == "schema" => Ok(Command::Schema),
        (Some(name), Some(directory), None) if name == "validate" && !directory.is_empty() => {
            Ok(Command::Validate(directory.into()))
        }
        _ => Err(
            "Usage: mimicway                 starts the server, set through environment variables (README.md)\n       \
             mimicway report          prints what it would do with this environment, and starts nothing\n       \
             mimicway validate <dir>  checks the mocks written as files in a directory (MOCKS_DIR)\n       \
             mimicway schema          prints the JSON Schema of these files, for an editor",
        ),
    }
}

const DEFAULT_LOG_FILTER: &str = "mimicway=info";

/// The log filter: `RUST_LOG`, else Mimicway's informational messages. A filter written for the former name of the
/// program (`light_mock=debug`) keeps working after the rename; the flag says it was translated, to report it.
fn log_filter(rust_log: Option<&str>) -> (String, bool) {
    match rust_log.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) if value.contains("light_mock") => {
            (value.replace("light_mock", "mimicway"), true)
        }
        Some(value) => (value.to_string(), false),
        None => (DEFAULT_LOG_FILTER.to_string(), false),
    }
}

/// Stops the start with a message meant for whoever configures the process, instead of a panic and its trace.
fn exit_with(message: &str) -> ! {
    eprintln!("Mimicway cannot start: {message}");
    std::process::exit(2)
}

// Beyond loopback without authentication, the host names the management API answers to are what stands between a web
// page and the configuration (DNS rebinding): say which ones, and warn when it answers any.
fn log_host_check(names: Option<&[String]>, loopback_only: bool, auth_enabled: bool) {
    match names {
        None if !auth_enabled => tracing::warn!(
            "ALLOWED_HOSTS=* without authentication: a web page opened by anyone who reaches this Mimicway can drive \
             its management API through DNS rebinding"
        ),
        Some(names) if !loopback_only => tracing::info!(
            other_names = ?names,
            "the management API answers requests addressed to localhost or to an IP address, and to the names of \
             ALLOWED_HOSTS"
        ),
        _ => {}
    }
}

// Loopback by default: without authentication (the default), a server reachable from the network lets anyone on it
// rewrite the mocks and use the proxy rules. Containers set BIND_ADDRESS=0.0.0.0, the network being theirs.
fn bind_address() -> Result<std::net::IpAddr, String> {
    let raw = std::env::var("BIND_ADDRESS").unwrap_or_default();
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(std::net::Ipv4Addr::LOCALHOST.into());
    }
    raw.parse().map_err(|_| {
        format!(
            "BIND_ADDRESS must be an IP address such as 127.0.0.1, 0.0.0.0 or ::, got \"{raw}\""
        )
    })
}

// Kubernetes, Docker and systemd stop a process with SIGTERM, not SIGINT: listening to Ctrl+C alone let every
// pod stop kill the process before the write-behind drain above, losing the last queued configuration writes.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %e, "cannot listen for Ctrl+C");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sigterm) => {
                sigterm.recv().await;
            }
            Err(e) => {
                tracing::error!(error = %e, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
    tracing::info!("shutdown signal received");
}

// The crate root resolves `mod tests;` to src/tests.rs; the tests of this file sit next to it instead.
#[cfg(test)]
#[path = "main/tests.rs"]
mod tests;
