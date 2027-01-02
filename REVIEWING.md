# Reviewing Mimicway

This guide is for the engineer asked to approve Mimicway before it runs in their company. It gives a reading order that follows the trust boundaries, the authorization matrix of the API, and commands that check each claim instead of taking it on trust. The security model itself (what is exposed, outbound flows, defaults) is described in [docs/en/security.md](docs/en/security.md), and how the parts fit together in [ARCHITECTURE.md](ARCHITECTURE.md).

## Facts that bound the review

- One Rust binary, no database, no code generation, and no `unsafe` code in the application, tests included (`#![forbid(unsafe_code)]` in `src/lib.rs` and `src/main.rs`). The one exception is [`alloc/`](alloc/README.md), the global allocator: one `impl GlobalAlloc` whose four methods call the system allocator unchanged and count the bytes each thread holds, which bounds the memory of a script run. Each of its `unsafe` blocks states why it is sound, and its tests run under Miri in CI. Its one build script, `build.rs`, lists the files of the built UI so that `include_bytes!` embeds them; it reads nothing else, downloads nothing and runs nothing.
- The UI is a static Svelte bundle embedded in the binary and served by `src/server/ui_files.rs`, which answers only the exact files of that bundle, compressed for a client that accepts gzip (`frontend/compress-assets.js` makes the copies at build time); its one runtime dependency is Svelte, whose runtime the compiler puts in the bundle; the rest of `frontend/package.json` is build and test tools.
- Optional features are off by default and not compiled unless requested: `messaging-kafka` (Kafka, pulls `rdkafka` and C code) and `tcp-mock` (raw TCP mocks, no extra dependency).
- Every dependency comes from crates.io or npm, is pinned by a committed lockfile and checked in CI for advisories and licenses.

## Reading order

Read along the path a request takes, from the outside in. Production code lives above the `#[cfg(test)]` line of each file; tests are below it or in a sibling `tests.rs`.

| Order | File | What to check |
|---|---|---|
| 1 | `src/main.rs`, `src/server/limits.rs` | Configuration from the environment, bind address (loopback by default), graceful shutdown on SIGTERM; the connection loop with its header read timeout, the body deadline, the limits of requests in flight and of bodies held in memory. `src/server/rate_limits.rs`: failed sign-ins and changes counted per client, and which address a client is (`TRUSTED_PROXIES`). |
| 2 | `src/server/mod.rs`, `src/server/ui_files.rs`, `build.rs` | Router and middleware order: CORS, admission, security headers, browser guard, authentication, service interception, API routes; the UI files embedded at build time and served by exact name. |
| 3 | `src/server/browser_guard.rs` | CORS per path, refusal of cross-site writes, DNS-rebinding guard, response headers. |
| 4 | `src/auth/middleware.rs`, `src/auth/openid.rs`, `src/auth/keys.rs`, `src/auth/sessions.rs`, `src/auth/accounts.rs`, `src/auth/keycloak.rs` | Which paths require a token; the sign-in on the page of a provider (state, nonce, PKCE, what is checked of its answers), the sessions it opens, whose a name is; local JWT validation (algorithms, issuer, expiry, client); key-set refresh limits. |
| 5 | `src/server/api.rs` | Authorization of each endpoint (matrix below); validation of every mutation, done under the store's write lock (`try_update`). |
| 6 | `src/server/validation.rs` | Names, reserved routes, dot segments, regular expressions, backup file names (path traversal). |
| 7 | `src/server/intercept.rs`, `src/server/callbacks.rs`, `src/engine/proxy.rs`, `src/engine/proxy/targets.rs` | Service traffic: matching, mock rendering, the calls a rule makes once it has answered, proxying (the only outbound HTTP), timeouts, hop-by-hop headers; where the proxy may connect (`PROXY_ALLOWED_TARGETS`, judged by the resolver handed to the HTTP client and before sending to an address, [decision 3](decisions/0003-where-the-proxy-may-connect.md)); `src/server/suggestion/links/relay.rs`, the one relay that changes a response, in automatic observation ([decision 4](decisions/0004-automatic-observation-rewrites-the-relayed-addresses.md)). |
| 8 | `src/engine/script.rs`, `src/engine/script_budget.rs`, `src/engine/script_json.rs`, `alloc/src/lib.rs` | Rhai sandbox: disabled module loading and `eval`, native functions; limits of a run (operations, time, memory, variables, size of each value), the functions that stop before building a value over them, and the allocator that counts what a run holds (the project's only `unsafe` code). |
| 9 | `src/engine/template.rs`, `src/engine/renderer.rs`, `src/engine/matcher.rs`, `src/engine/regex_cache.rs` | Response templates, chaos injection, condition evaluation on untrusted input. |
| 10 | `src/store/mod.rs` | Persistence: atomic writes, backups, restore. |
| 11 | `src/server/redaction.rs`, `src/server/request_log.rs`, `src/server/observation.rs`, `src/server/observation/calls.rs`, `src/server/suggestion.rs` | What is kept from traffic (observed exchanges, and failed relays with their request), how credentials are removed before anything is kept, and what the calls API hands back. |
| 12 | `src/tcp/`, `src/messaging/` | Only if you enable these features. |

## Authorization matrix

With `AUTH_ENABLED=false` every caller is an anonymous super-admin: this mode is meant for a single developer, which is why the binary listens on loopback by default. With authentication enabled:

| Endpoint | Allowed |
|---|---|
| `GET /api/health`, `GET /api/auth/status`, `POST /api/auth/login`, `POST /api/auth/validate` | Anyone (no token) |
| `GET /api/version`, `GET /api/auth/me`, `POST /api/script/validate`, `POST /api/rule-test`, `POST /api/rule-conflicts` | Any authenticated user (the last three are stateless) |
| `GET /api/config`, `GET /api/services`, `GET /api/logs`, `POST /api/verify`, `POST /api/runtime/reset`, `GET /api/observation/status` | Any authenticated user, filtered to what they can access |
| `PUT /api/config`, `DELETE /api/config/reset`, `GET /api/config/backups`, `POST /api/config/restore/{file}` | Super-admins |
| `POST /api/services` | Super-admins anywhere; group admins inside their group |
| `GET`, `PUT` a service; toggle, ping, reorder rules, observe, suggestions, linked backends, observed calls | Members and admins of the service's group, super-admins. Moving a service to another group also requires the right to create it there; so does observing in automatic mode (`{"mode": "automatic"}`), which changes what the relay answers and writes the configuration, and undoing it (`POST …/observe/undo`), which deletes only the services that observation created and nobody changed, marked by the server alone (a client's mark is never stored) |
| `DELETE` a service | Super-admins |
| `GET /api/groups` | Groups the user belongs to (all for super-admins) |
| `POST /api/groups` | Any authenticated user, who becomes its admin |
| `GET /api/groups/{name}` | Its members and admins, super-admins |
| `PUT`, `DELETE /api/groups/{name}`, `PUT /api/groups/{name}/members` | Its admins, super-admins |
| `/api/tcp/...` (feature `tcp-mock`) | Super-admins |
| `/api/messaging/...` (feature `messaging-kafka`) | Status: any authenticated user; log and simulation: super-admins |
| `/api/tokens`, `/api/tokens/{name}` | Super-admins in person, never a token |

An API token (`src/auth/tokens.rs`) has the rights of a member of its groups, for reading alone (`read`), of an admin of its groups (`write`) or of a super-admin (`admin`), less what the second table of [the reviewer's page](docs/en/security-review.md#who-may-call-what) names. A `read` token is held to `GET` in one place, `auth_middleware`, with the list of the `POST` routes that change nothing: a route added is refused to it until it is in that list.

The tests in `src/server/api/authz_tests.rs` exercise this matrix through the real router with real signed tokens.

## Checking the claims yourself

```bash
# Everything the CI runs (see .github/workflows/ci.yml)
cargo fmt --check
cargo clippy --all-targets --features tcp-mock -- -D warnings
cargo test --features tcp-mock
cargo deny check                       # advisories, licenses, sources
(cd frontend && npm ci && npm test)
node scripts/npm-audit.mjs frontend       # npm audit, failing from high on, but for the dated exceptions of frontend/osv-scanner.toml

# Where can the process open an outbound connection?
grep -rn "reqwest::Client\|Client::builder\|TcpStream::connect\|rdkafka" src --include=*.rs

# What does this instance do: version, features, address, directory, outbound flows, limits?
mimicway report                        # with the environment of the server; nothing is started

# What does it ask of the system while it runs? (Linux, strace; stop the server before judging)
mkdir /tmp/trace && DATA_PATH=$(mktemp -d) scripts/traced.sh /tmp/trace ./target/debug/mimicway
node scripts/syscall-trace.mjs /tmp/trace

# Where does it touch the file system?
grep -rn "std::fs::\|tokio::fs::" src --include=*.rs

# Any unsafe code, tests included? (in src/, the attributes that forbid it, comments and a CSP keyword match; the
# blocks of the allocator in alloc/, each with its SAFETY comment)
grep -rn "unsafe" src alloc --include=*.rs

# Which environment variables does it read?
grep -rhn "env::var(\"" src --include=*.rs | grep -o "\"[A-Z_]*\"" | sort -u
```

## Direct dependencies and why

| Crate | Purpose |
|---|---|
| `axum`, `tower-http`, `http`, `http-body-util`, `tower`, `tokio`, `futures-util` | HTTP server, middleware (CORS, static files), async runtime |
| `reqwest` (rustls, no OpenSSL) | Proxy and identity provider client |
| `jsonwebtoken` | Access token validation; its cryptography is AWS-LC (C and assembly), through `aws-lc-rs` |
| `serde`, `serde_json`, `yaml_serde` | API payloads and configuration file |
| `quick-xml` | XPath-like conditions and XML helpers on request bodies |
| `regex` | Regex conditions (linear-time engine, no catastrophic backtracking) |
| `rhai` | Sandboxed rule scripts |
| `fastrand`, `uuid` | Fake data, sequence and request ids |
| `url` | URL parsing and form decoding |
| `ring` | SHA-256 fingerprint of what automatic observation writes in the configuration (already in the graph through rustls) |
| `tracing`, `tracing-subscriber` | Logs |
| `rdkafka` (optional) | Kafka |

Development only: `proptest` (property tests of the rule engine and the suggestions, each drawing from a seed written beside it, `src/test_seed.rs`), and `base64` (with `ring`, signing tokens for the fake Keycloak realm of the tests).

## Out of scope of the code

TLS termination, rate limiting of the mocked services (the management API has its own limits, `src/server/rate_limits.rs`) and network egress control are left to the deployment (ingress, service mesh, network policies); [docs/en/security.md](docs/en/security.md) lists what to configure.
