[Français](README.fr.md)

# Mimicway

[![CI](https://github.com/Eoth/mimicway/actions/workflows/ci.yml/badge.svg)](https://github.com/Eoth/mimicway/actions/workflows/ci.yml) [![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/Eoth/mimicway/badge)](https://scorecard.dev/viewer/?uri=github.com/Eoth/mimicway) [![XERJ Corpus Hub contributor](https://hub.xerj.org/contributors/Eoth/badge.svg)](https://hub.xerj.org/contributors/Eoth)

Mock or proxy any HTTP API, one rule at a time, from a web UI. A single self-contained binary: no database, no agent, no cloud account. [Try it in your browser](https://eoth.github.io/mimicway/).

![How Mimicway works: your app calls Mimicway instead of the real API; a rule answers with a mock, another forwards to the real API, and the request log records each call](docs/en/screenshots/how-it-works.svg)

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/en/screenshots/home-service-list.png">
  <img src="docs/en/screenshots/demo-tour.webp" width="960" alt="A first mock in seven screens: the list of services, mocked or real; the URL your app calls instead of the real API; a condition on the query; the rule tested on a call the app really made; an example answer whose name and city become fake data; a rule switched to forwarding to the real API; the request log with the rule that answered each call.">
</picture>

Mimicway sits between the application you test and the services it calls. Each service you declare gets its own URL namespace on Mimicway; every request that reaches it is either answered by a rule you wrote (fixed, templated or scripted response, optional latency and errors) or forwarded to the real backend. Everything is changed live from the UI or the REST API, without restarting anything.

- **Mock and proxy side by side**: a whole service, or a single rule, can switch between a mocked answer and the real backend. Mock only the calls you need; let the rest through.
- **Rules that read the request**: conditions on path parameters, query, headers, JSON body, XML body (XPath, SOAP) and form fields, combined with AND/OR.
- **Responses that look real**: templates with request values and fake data, a visual JSON/XML builder, optional Rhai scripts for computed or deterministic values, chaos mode for latency and errors.
- **From real traffic to mocks**: record a session with the real service and replay it without that service, or observe what a proxied service actually returns and accept suggested rules instead of writing them by hand, then follow the services its responses point to.
- **Built to be audited**: no telemetry, four documented outbound flows, local-only by default, no `unsafe` code but the 100-line allocator that bounds script memory, dependencies checked in CI. See [Trust at a glance](#trust-at-a-glance).

> Mimicway was called lightMock until version 0.1. Upgrading keeps your data, URLs and settings; [MIGRATING.md](MIGRATING.md) lists the few names to update.

The interface is available in English and French; adding a language is one file (see [Translations](#translations)).

## Trust at a glance

Mimicway is meant for corporate networks where every outbound flow has to be justified. The short version:

| Question | Answer |
|---|---|
| Does it phone home? | No. There is no telemetry, no update check and no vendor server. |
| What does it connect to? | Only what you configure: the backend of a proxied service, the TCP check of that backend when you click "Test", your identity provider if authentication is on, your Kafka brokers if that feature is compiled in and enabled. While automatic observation is on for a service, also the addresses its responses name. |
| Can I check it on my instance? | Yes. `mimicway report` lists its outbound flows, the directory it writes in and its limits, without starting it. The CI runs every instance of its end-to-end tests under a system-call trace, and fails if one changes a file outside its data directory, reaches a host it was not given or starts a program. |
| Who can reach it? | By default it listens on `127.0.0.1` only. Containers opt in to every interface with `BIND_ADDRESS=0.0.0.0`. |
| Can a web page drive it? | No. The management API refuses cross-site writes, foreign CORS origins and, without authentication, requests addressed to a name other than `localhost`, an IP address or the names of `ALLOWED_HOSTS` (DNS rebinding). |
| Does it keep secrets from the traffic? | No. `Authorization`, cookies and API-key headers are replaced by `[redacted]` in logs, observation and suggestions; URLs lose their credentials. |
| Can a script escape? | Rhai scripts have no file, network or `eval` access and are bounded in operations, time, memory, variables, size of each value and depth. |
| Unsafe code? | `#![forbid(unsafe_code)]` in the application, tests included. One exception: the global allocator that counts the memory of script runs ([`alloc/`](alloc/README.md), checked under Miri). |
| Supply chain? | `Cargo.lock` and `package-lock.json` committed, CI actions and base images pinned by digest; `cargo-deny` (advisories, licenses, sources), `npm audit`, Trivy and gitleaks run in CI. Releases ship SBOMs, build provenance attestations, a signed image and a signed Helm chart. |

To approve it: [the security reviewer's file](docs/en/security-review.md), the usual questions on one page, each with its answer and its proof. Details, with the code that backs each claim: [security model](docs/en/security.md). A guided path through the code for a reviewer, with commands to check the claims yourself: [REVIEWING.md](REVIEWING.md). Reporting a vulnerability: [SECURITY.md](SECURITY.md).

## Quick start

### With Docker

```bash
docker run --rm -p 127.0.0.1:7342:7342 -v mimicway-data:/data ghcr.io/eoth/mimicway
```

The port is published on this machine only: without [authentication](docs/en/authentication.md), anyone who reaches it can change every mock and make Mimicway call any host its network reaches. Publish it on every interface (`-p 7342:7342`) only on a network you trust, or with authentication on.

The image is published for amd64 and arm64 with each release, signed and with its build provenance ([verifying a release](SECURITY.md#verifying-a-release)). To build it yourself instead: `docker build -t mimicway .`.

### Download a release

Each [release](https://github.com/Eoth/mimicway/releases) ships one single-file binary per platform, with the UI inside:

| Platform | Archive |
| --- | --- |
| Linux x86_64 (static) | `mimicway-<version>-x86_64-unknown-linux-musl.tar.gz` |
| Linux arm64 (static) | `mimicway-<version>-aarch64-unknown-linux-musl.tar.gz` |
| macOS Intel | `mimicway-<version>-x86_64-apple-darwin.tar.gz` |
| macOS Apple Silicon | `mimicway-<version>-aarch64-apple-darwin.tar.gz` |
| Windows x86_64 | `mimicway-<version>-x86_64-pc-windows-msvc.zip` |

```bash
tar xzf mimicway-0.6.0-x86_64-unknown-linux-musl.tar.gz    # unzip the .zip on Windows
cd mimicway-0.6.0-x86_64-unknown-linux-musl && ./mimicway   # mimicway.exe on Windows
```

Each archive holds the binary, the license, this README and the changelog. The release also carries, for every archive, its checksum (`SHA256SUMS`), its signature (`.sigstore.json`) and its build provenance (`.intoto.jsonl`), and the two SBOMs: [verifying a release](SECURITY.md#verifying-a-release) shows how to check them before running anything. The macOS binaries are not notarized: a copy downloaded by a browser is quarantined, and `xattr -d com.apple.quarantine mimicway` lets it run; one downloaded with `curl` is not.

Open the link Mimicway prints when it starts, <http://localhost:7342> by default. If your browser offers to install the web app, you can keep the interface in its own window; Mimicway must still be running. The interface needs Chrome or Edge 111, Firefox 114, Safari 16.4 or later (browsers from March 2023 on).

### From source

Requirements: Rust 1.85+ (edition 2024), Node.js 22.12+ with npm. Bootstrap scripts build everything: the [Windows](scripts/bootstrap-windows.ps1) one first installs Rust and Node.js with winget when they are missing; the [Linux/macOS](scripts/bootstrap-linux.sh) one checks their versions and, when one is missing or too old, says where to install it, without downloading anything itself.

```bash
cd frontend && npm ci && npm run build && cd ..
cargo build --release
./target/release/mimicway          # mimicway.exe on Windows
```

Building the UI first embeds it in the binary: `target/release/mimicway` is then complete on its own, and keeps its data in `./data` by default (see [Configuration](#configuration)).

### Your first mock

Open <http://localhost:7342>. On an empty instance, **Start the tutorial** walks through a first mock in five steps, on a demo service of its own: create it, call it, add a rule with a condition, see the answer change, read the request log. The **Load an example** button creates a `users-api` service to try (`GET /users-api/users/42`); the demo at the top of this page shows the same screens. For a fuller picture, import [examples/devops-toolchain.json](examples/devops-toolchain.json) (GitLab, Jenkins, Wiki.js and Keycloak mocks) from the UI's Import button. To do the same from a script or a CI job, [the API in six steps](docs/en/api-tour.md) shows it with `curl`.

## Concepts

**Service.** A named entry point. It is exposed under `/{name}/{listen_path}`, or `/{group_code}/{name}/{listen_path}` when it belongs to a group. An empty `listen_path` catches everything under `/{name}/`. When a request is forwarded, the `/{group_code}/{name}` prefix is removed and the rest is appended to `real_target_url`.

**Rule.** A service holds an ordered list of rules. Each rule has its own HTTP method, an optional `sub_path`, conditions, and an action: answer with a mock, or forward to the backend. The first matching rule wins; when none matches, Mimicway answers 404 and the request log records it.

**Mock / proxy switch.** With `is_mocked` off, a service forwards every request to `real_target_url` and its rules wait. With it on, the rules answer; `action: proxy` on a rule forwards only the requests that rule matches (partial mock). A service without a target is purely mocked.

| Service | listen_path | Rule | URL to call |
|---|---|---|---|
| `insee` | `/v4/sirene/{siret}` | `GET` | `GET /insee/v4/sirene/44306184100047` |
| `accounts` | `/login` | `POST` | `POST /accounts/login` |
| `users` | *(empty)* | `GET`, sub_path `/{id}` | `GET /users/42` |

**Group.** Services can be gathered in a group: shown together in the UI, prefixed by the group's 5-character code in URLs, and, when authentication is on, managed by the group's admins and members.

## Features

The top bar keeps Logs and Groups in reach. Open **Configuration** for import, export and backups. On narrow screens, use **Menu** for these actions, language and theme.

| Area | What you get | Guide |
|---|---|---|
| Services and routing | URL namespace per service, REST or SOAP (WSDL requests can bypass the mock) | [Services](docs/en/services.md) |
| Groups | Shared URL prefix, per-group admins and members | [Groups](docs/en/groups.md) |
| Matching rules | Method, sub-path, conditions on path, query, headers, JSON, XML/XPath, form; AND/OR | [Matching rules](docs/en/matching-rules.md) |
| Answers that change from one call to the next | A service in a named state, moved by its rules: "in progress" for two calls, then "finished" | [State of a service](docs/en/service-state.md) |
| A service that keeps what is created in it | Create, then read: orders or customers kept in memory, changed and deleted by the calls, with no rule | [Collections](docs/en/collections.md) |
| Answers from a table of test data | Twenty customers in a spreadsheet, one rule: it answers with the row the request asks for | [Data tables](docs/en/data-tables.md) |
| Scenarios chosen by the request | One rule, several named answers: a test asks for "refused" or "timeout" by a header, a parameter or a cookie, without disturbing the others | [Scenarios](docs/en/scenarios.md) |
| Callbacks (webhooks) | A rule answers "accepted", then calls back the address the request gave, after a delay, with the values of the request | [Callbacks](docs/en/callbacks.md) |
| A mock language model | Streamed chat answers, the same for the same question, with rate limit, slow first token and cut stream on demand: a pack to import | [Language model](docs/en/language-model.md) |
| Frozen or shifted time | A request says `X-Mimicway-Time: 2026-12-31`, or a service has its own time: the dates of the responses follow | [Frozen time](docs/en/frozen-time.md) |
| Situations | "The bank is down": one click switches the rules of several services, and each run of tests may name its own | [Situations](docs/en/situations.md) |
| Responses | Templates in bodies and headers, visual JSON/XML builder, fake data, chaos mode (latency, error rate), server-sent events (delays, end marker, cut stream) | [Responses and templates](docs/en/responses-and-templates.md) |
| Scripts | A sandboxed Rhai script per rule, keyboard completion, deterministic values per seed, dates, JSON/XML helpers | [Rhai scripts](docs/en/rhai-scripts.md) |
| Rule tester and conflicts | Replay a draft rule against a captured request with a per-condition verdict; warning when a new rule overlaps another | [Rule tester](docs/en/rule-tester-and-conflicts.md) |
| Request log | The last 200 requests: mode, matching rule (or none), status, and the captured request for the rule tester | [Request log](docs/en/request-log.md) |
| Checked calls | A test asserts that the application made a call, how many times and with what, in Java or JavaScript | [Check the calls](docs/en/verify-calls.md) |
| Record and replay | Record what a proxied service answers, then answer the same requests without it | [Record and replay](docs/en/record-and-replay.md) |
| Traffic observation | Watch a proxied service and turn what it really returns into rules | [Traffic observation](docs/en/traffic-observation.md) |
| Availability check | A TCP connection test to the backend, never an HTTP request | [Availability check](docs/en/availability-check.md) |
| Backups | Automatic rotation before every change, one-click restore | [Backups](docs/en/backups-and-restore.md) |
| Audit log | Who changed which mock, and when, with the lines that differ; exported as JSON lines | [Who changed what](docs/en/audit-log.md) |
| Mocks as files | Mocks reviewed and versioned with the application: read from a directory, followed when it changes, checked in CI | [Mocks written as files](docs/en/mocks-as-files.md) |
| Administration | Import, export, reset, dark mode | [Administration](docs/en/administration.md) |
| Authentication | Optional sign-in through your identity provider (Keycloak, Entra ID, Okta, Google, GitLab…), roles per group, super-admins, API tokens for scripts and CI | [Authentication](docs/en/authentication.md) |
| Kafka (optional) | The same rules applied to Kafka messages, with a message log and a simulator | [Kafka](docs/en/kafka-messaging.md) |
| Import of an API description | An OpenAPI 3 or Swagger 2 document, or the WSDL of a SOAP service, becomes a service: one rule per operation and status, with a body made from its example or its schema | [API description](docs/en/api-description.md) |
| Raw TCP (optional) | Fixed answers to binary protocols matched by prefix or regex | [Raw TCP](docs/en/raw-tcp.md) |

All guides: [docs/en/index.md](docs/en/index.md).

## Configuration

Everything is set through environment variables; none is required.

| Variable | Default | Purpose |
|---|---|---|
| `PORT` | `7342` | HTTP port. |
| `BIND_ADDRESS` | `127.0.0.1` | Interface to listen on. `0.0.0.0` (or `::`) accepts remote connections; the container image sets it. |
| `ALLOWED_HOSTS` | *(empty)* | Comma-separated host names the management API answers to, besides `localhost` and IP addresses, which it always answers; `*` for any name. Empty, it answers no other name, except when listening beyond loopback with authentication on, where it answers any. This is what stops a web page from reaching the API through a name of its own (DNS rebinding). The host of `API_BASE_URL` is always answered. |
| `DATA_PATH` | `./data` | Directory of `mock-config.yaml`, its `backups/`, its `audit/` log and the `files/` that rules answer with. |
| `MOCKS_DIR` | *(empty)* | Directory of [mocks written as files](docs/en/mocks-as-files.md), read in place of the configuration of `DATA_PATH`; the interface and the API then change none. |
| `DISPOSABLE_DATA` | `false` | `true` reports in `/api/health` that the data of this server may be wiped: the end-to-end suite refuses any server that does not, so that it never resets a configuration someone keeps. Never set it on an instance whose data matters. |
| `STATIC_DIR` | *(the UI embedded in the binary)* | A directory to serve the UI from instead, for UI development or a customized UI. A binary built without the UI reads `./frontend/dist`. |
| `RUST_LOG` | `mimicway=info` | Log filter, for example `mimicway=debug`. |
| `BACKUP_MAX_COUNT` | `5` | Backups kept in `{DATA_PATH}/backups/` before rotation. |
| `BACKUP_MIN_INTERVAL_SECS` | `60` | Changes coming within this many seconds of the last backup share it; `0` backs up every change. |
| `MAX_CONFIG_BYTES` | `2097152` | Bytes the configuration may grow to, both in its file and as the API gives it (2 MiB): 17 copies of it (the file, its temporary copy, 5 backups, 10 protected ones) fit in the 64 MiB volume of the Kubernetes manifests, and an export comes back in one import, whose body the API bounds at 2 MiB. |
| `MAX_SERVICES_PER_GROUP` | `100` | Services a group may hold; the services outside any group count together. |
| `MAX_RULES_PER_GROUP` | `1000` | Rules of all the services of a group together (about 400 KB, a fifth of `MAX_CONFIG_BYTES`). |
| `MAX_GROUPS_PER_USER` | `20` | Groups one user may administer; whoever creates a group is its first admin. |
| `PROTECTED_BACKUP_MAX_COUNT` | `10` | Copies kept in `{DATA_PATH}/backups/protected/` by full resets, the oldest removed first. |
| `MAX_FILES_BYTES` | `20971520` | Bytes of the files that rules answer with (20 MiB), each of 10 MiB at most; one that neither a rule nor a backup names any more goes when the room is needed. |
| `AUDIT_MAX_BYTES` | `4194304` | Bytes of the [audit log](docs/en/audit-log.md), kept in `{DATA_PATH}/audit/` (4 MiB): the oldest entries go first; `0` keeps none, and 64 KiB is the least. |
| `API_BASE_URL` | *(empty)* | Where the UI calls the API when they are served from different origins; see [Split UI and API](#split-ui-and-api). |
| `CORS_ALLOWED_ORIGINS` | *(empty)* | Comma-separated origins allowed to call the management API from a browser, besides the UI's own origin. Needed only with `API_BASE_URL`. Mocked services always answer any origin. |
| `MAX_REQUESTS_IN_FLIGHT` | `1024` | Requests handled at once; the next one gets 503 with `Retry-After: 1` at once instead of waiting. `/api/health` is never refused. |
| `MAX_OPEN_STREAMS` | `256` | Responses sent as server-sent events, or slowly by the chaos mode, open at once; each holds its connection until its end (ten minutes at most). The next one gets 503 with `Retry-After: 1`. |
| `MAX_BUFFERED_BODY_SIZE` | `50331648` | Bytes of request bodies held in memory at once (48 MiB) by mocked services, which read up to 10 MiB to evaluate their conditions, and by the management API; past it, 503 at once. A request proxied to its backend is streamed and counts nothing. Leave the process about three times this value of memory (a request with a script holds its body more than once), plus 20 MiB; the Kubernetes manifests give it 256 MiB. |
| `LOGIN_FAILURES_PER_MINUTE` | `10` | Failed sign-ins one address may make at once, given back evenly over a minute; the next attempt gets 429 with `Retry-After`. A sign-in counts while the provider judges it, then no longer if it succeeds. `0`: no limit. |
| `API_WRITES_PER_MINUTE` | `1200` | Management API calls other than reads that one signed-in user (one address without authentication) may make at once, given back evenly over a minute; the next one gets 429 with `Retry-After`. Mocked and proxied services are never limited. `0`: no limit. |
| `TRUSTED_PROXIES` | *(empty)* | Addresses and ranges, comma-separated, of the reverse proxies whose `X-Forwarded-For` is believed, for these two limits. Set it behind an ingress or a reverse proxy: otherwise everyone behind it shares one limit on failed sign-ins. Name the proxies only, never a range clients connect from: whoever is in this list chooses the address it is counted as. |
| `PROXY_ALLOWED_TARGETS` | *(unset)* | Where proxies may connect: comma-separated host names (`api.example.com`), subdomains (`*.example.com`), addresses (`10.0.0.5`) and ranges (`10.0.0.0/8`), checked on the addresses each relay and availability check really connects to, after DNS, and when a target is saved. Link-local addresses and cloud metadata endpoints need an entry of their own. Unset, any target is allowed; set but empty, none. See the [security model](docs/en/security.md#where-the-proxy-may-connect). |
| `PROXY_READ_TIMEOUT_SECS` | `120` | Longest silence accepted from a proxied backend between two reads; past it the client gets 504. |
| `REDACT_HEADERS` | *(empty)* | Extra header names (comma-separated) whose values are hidden in logs, observation and suggestions, on top of `Authorization`, `Proxy-Authorization`, `Cookie`, `Set-Cookie`, `X-Api-Key`, `X-Auth-Token`, `X-Amz-Security-Token`. |
| `REQUEST_LOG_MAX_BODY_SIZE` | `16384` | Bytes of each body kept in the request log. |
| `REQUEST_LOG_MAX_ENTRIES` | `200` | Entries kept in the request log, 10,000 at most. |
| `TRAFFIC_OBSERVATION_MAX_BODY_SIZE` | `16384` | Bytes of each body kept by traffic observation. |
| `TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE` | `10485760` | Largest request or response body (by its `Content-Length`) that traffic observation buffers to capture an exchange; larger or unsized bodies are streamed and not observed. |
| `TRAFFIC_OBSERVATION_MAX_FAILED_CALLS` | `100` | Relays of observed services that failed (backend unreachable, timeout, target refused) kept with their request, across all observed services, apart from the exchanges; the oldest makes room. One service keeps 20 of them at most, its oldest making room, so that the failures of one never push out another's. |
| `TRAFFIC_OBSERVATION_MAX_KEYS` | `200` | Distinct paths (method and path, and SOAP operation) followed at once, across all observed services; the least recently called makes room. |
| `TRAFFIC_OBSERVATION_SAMPLES_PER_KEY` | `8` | Exchanges kept per path (per operation for a SOAP address). |
| `TRAFFIC_OBSERVATION_MIN_SAMPLES` | `3` | Exchanges of a route (the paths grouped under one pattern) needed before a rule is suggested. |
| `AUTH_ENABLED` | `false` | Turns [authentication](docs/en/authentication.md) on. People sign in on the page of an OpenID Connect provider (`OIDC_ISSUER`, `OIDC_CLIENT_ID` and `OIDC_REDIRECT_URI`), or type a password that Keycloak judges (`KEYCLOAK_URL`, `KEYCLOAK_REALM` and `KEYCLOAK_CLIENT_ID`). The server refuses to start with neither, with both, or with a part of one. |
| `OIDC_ISSUER` | *(empty)* | Address of the provider, over `https`, exactly as its discovery document names it. |
| `OIDC_CLIENT_ID` | *(empty)* | Client declared for Mimicway at the provider. |
| `OIDC_CLIENT_SECRET` | *(empty)* | Its secret, when the provider gives one. Without it, the provider must announce PKCE (`S256`). |
| `OIDC_REDIRECT_URI` | *(empty)* | Address of the interface as browsers open it, over `https` (`https://mimicway.example.com/`). Declare the same one at the provider. |
| `OIDC_SCOPES` | `openid profile` | Scopes asked for, separated by spaces. `email` is one of them by default when it names the person. |
| `OIDC_USERNAME_CLAIM` | `preferred_username` | Claim that names a person in the groups and in `SUPER_ADMINS`. `email` is accepted only when the provider says that the address is verified. |
| `OIDC_GROUPS_CLAIM` | `groups` | Claim that holds the groups or roles of a person at the provider. One that starts with `/` is a path inside the claims (`/realm_access/roles`). |
| `OIDC_SIGN_IN_GROUPS` | *(empty)* | Comma-separated values of that claim, one of which is needed to sign in. Empty, whoever the provider lets in may sign in. |
| `OIDC_ADMIN_GROUPS` | *(empty)* | Comma-separated values of that claim that give full rights, besides `SUPER_ADMINS`. |
| `OIDC_CA_FILE` | *(empty)* | PEM file of the authority that signed the provider's certificate, when it is not a public one. |
| `OIDC_FORMER_ISSUER` | *(empty)* | The issuer that `OIDC_ISSUER` replaces, needed when it changes: the names in your groups may be those of other people at the new provider, so look at them first. |
| `KEYCLOAK_URL` | *(empty)* | Base URL Mimicway uses to reach Keycloak. |
| `KEYCLOAK_REALM` | *(empty)* | Realm. |
| `KEYCLOAK_CLIENT_ID` | *(empty)* | Client the tokens must be issued for (`azp` or `aud`). |
| `KEYCLOAK_ISSUER` | *(realm URL)* | Expected `iss` of tokens, when Keycloak issues them under another URL than `KEYCLOAK_URL` (behind a proxy, for instance). |
| `SUPER_ADMINS` | *(empty)* | Comma-separated user names with full rights, including reset and restore. |
| `SHOW_RESET_BUTTON` | `false` | Shows the reset button when authentication is off. Display only: the server decides who may reset. |
| `KAFKA_ENABLED` | `false` | Starts the Kafka consumer (binary built with `messaging-kafka`). |
| `KAFKA_BROKERS` | *(empty)* | Comma-separated brokers. |
| `KAFKA_CONSUMER_GROUP` | `mimicway` | Consumer group. |
| `KAFKA_LISTEN_TOPIC` | *(empty)* | Topic consumed. |
| `KAFKA_REPLY_TOPIC` | *(empty)* | Topic the mocked reply is published to; nothing is published when empty. |
| `MESSAGE_LOG_TTL_MS` | `86400000` | Retention of the Kafka message log. |
| `MESSAGE_LOG_MAX_BODY_SIZE` | `16384` | Bytes of each message kept in that log. |
| `TCP_MOCK_MAX_MESSAGE_SIZE` | `16384` | Largest message read by a raw TCP mock (binary built with `tcp-mock`). |

An invalid value (a malformed `BIND_ADDRESS`, authentication on without its settings) stops the server at startup with a message saying which variable to fix, and exit code 2.

## Management API

All under `/api`, JSON in and out. Error messages follow the request's `Accept-Language` (English by default, French available). With authentication on, every route except `/api/health`, `/api/auth/status`, `/api/auth/login` and `/api/auth/validate` needs a bearer token, of a person or an [API token](docs/en/authentication.md#api-tokens); see [REVIEWING.md](REVIEWING.md#authorization-matrix) for who may call what.

| Method | Path | Purpose |
|---|---|---|
| GET | `/api/health` | Liveness probe. |
| GET | `/api/version` | Version of the running server. |
| GET, PUT | `/api/config` | Whole configuration: read (filtered to what the caller may see), replace. |
| POST | `/api/config/compare` | What a configuration file, whole or partial, would change here, group by group and service by service; nothing changes. |
| DELETE | `/api/config/reset` | Remove every service and group (super-admin; a protected backup is kept). |
| GET | `/api/config/backups` | List backups (super-admin). |
| POST | `/api/config/restore/{file}` | Restore a backup (super-admin). |
| GET | `/api/audit`, `/api/audit/export` | The [audit log](docs/en/audit-log.md) (super-admin): a page, the latest first (`?limit=50&before={seq}`), or all of it as JSON lines. |
| GET | `/api/config/source` | Whether the mocks come from [files](docs/en/mocks-as-files.md), and, for a super-admin, what is wrong with them. |
| POST | `/api/config/reload` | Read these files again (super-admin). |
| GET, POST | `/api/services` | List, create ungrouped services. |
| GET, PUT, DELETE | `/api/services/{name}` | Read, replace, delete an ungrouped service. |
| GET, PUT, DELETE | `/api/groups/{group}/services/{name}` | The same for a service of a group. |
| PUT | `…/{name}/toggle` | Switch mock / proxy. |
| POST | `…/{name}/ping` | TCP availability check of the backend. |
| PUT | `…/{name}/rules/reorder` | Reorder rules. |
| POST, DELETE | `…/{name}/observe` | Start, stop traffic observation. |
| GET, POST, DELETE | `…/{name}/recording` | What a recording holds and the rules it would become; start it, discard it. |
| PUT | `…/{name}/recording/fields` | What the values of a field become: a kind of fake data, `kept` or `detected`. |
| POST | `…/{name}/recording/save` | Save a recording as rules: `replace` those of the service, `mock` to answer with them. |
| POST | `…/{name}/drift` | Compare its rules with [its real service](docs/en/request-log.md#are-the-rules-still-right): status, fields, types. |
| GET | `…/{name}/suggestions` | Rules suggested from observed traffic. |
| GET | `…/{name}/linked-backends` | Backends the observed responses point to, and who serves them. |
| GET | `…/{name}/hits` | How many requests each rule took, and how many none did, since the log was cleared. |
| GET, PUT | `…/{name}/state` | The [state](docs/en/service-state.md) the service is in, and those its rules name; set it: `{"state": "start"}`. |
| GET | `…/{name}/collections` | How many items each [collection](docs/en/collections.md) of the service holds; `POST …/collections/reset` puts those of the start back. |
| GET | `…/{name}/observed-calls` | Calls kept by observation, failed relays included, the most recent first. |
| GET | `…/{name}/observed-calls/{id}` | One call kept: its request, and its response or why none came. |
| GET | `/api/observation/status` | Services under observation. |
| POST | `/api/rule-test` | Test a draft rule against a captured request. |
| POST | `/api/import/openapi` | Read an OpenAPI or Swagger document into a draft service; nothing is created. |
| POST | `/api/import/wsdl` | Read a WSDL 1.1, with the files it imports, into a draft service; nothing is created. |
| POST | `/api/files` | Keep a file for a rule to answer with: its bytes are the body, and the answer names it, `{"sha256": "…"}`. `GET /api/files/{sha256}` gives it back. |
| POST | `/api/rule-conflicts` | Overlaps between a draft rule and the service's other rules. |
| POST | `/api/script/validate` | Compile a Rhai script. |
| GET | `/api/logs` | Request log (`?limit=`, filtered to what the caller may see). |
| DELETE | `/api/logs` | Clears the log and the counts of `…/hits`, for the services the caller may see. |
| POST | `/api/runtime/reset` | [Between two tests](docs/en/verify-calls.md#start-again-between-two-tests): the services the caller may see are as before their first call (log, counts, states, collections, call limits, `{{seq}}`, situations). |
| POST | `/api/verify` | Compares the logged calls with an expected number, for a test: [Check what the application called](docs/en/verify-calls.md). |
| GET, POST | `/api/groups` | List, create groups. |
| GET, PUT, DELETE | `/api/groups/{name}` | Read, update, delete a group. An update keeps what it does not say: admins, members, tables, situations. |
| PUT | `/api/groups/{name}/members` | Set a group's admins and members. |
| PUT | `/api/groups/{name}/tables` | Set the [data tables](docs/en/data-tables.md) of a group: `{"tables": [...]}`. |
| PUT | `/api/groups/{name}/situations` | Set the [situations](docs/en/situations.md) of a group: `{"situations": [...]}`. |
| PUT | `/api/groups/{name}/situation` | Turn one on, or none: `{"situation": "bank-down"}`, `{"situation": null}`. |
| GET | `/api/situations` | The situation that is on, by group. |
| POST | `/api/auth/start`, `/api/auth/finish` | Sign-in on the page of the provider: the address to go to, then the session of whoever comes back. |
| POST | `/api/auth/login`, `/api/auth/validate` | Sign-in with a Keycloak password, token check. |
| POST | `/api/auth/logout` | End the session of the caller. |
| GET | `/api/auth/me`, `/api/auth/status` | Current user, whether authentication is on. |
| GET, POST | `/api/tokens` | The [API tokens](docs/en/authentication.md#api-tokens): list, create with `{"name": "ci", "scope": "write", "groups": ["orders"], "expires_in_days": 90}`; the answer holds the `secret`, once (super-admin in person). |
| DELETE | `/api/tokens/{name}` | Revoke one (super-admin in person). |
| GET, POST | `/api/messaging/status`, `/api/messaging/logs`, `/api/messaging/simulate` | Kafka (feature `messaging-kafka`; log and simulation: super-admin). |
| GET, POST, PUT, DELETE | `/api/tcp/status`, `/api/tcp/services[/{name}]` | Raw TCP mocks (feature `tcp-mock`; super-admin). |

`…/{name}` stands for `/api/services/{name}` or `/api/groups/{group}/services/{name}`. A service of a group is only reachable through the second form.

## Templates and scripts

A response body is made of fragments. In a `Template` fragment, single braces are literal (plain JSON or XML), and `{{ }}` holds an expression; a response header value with `{{` is a template too, and so is the data of each server-sent event:

| Expression | Example result |
|---|---|
| `{{path.siret}}`, `{{query.page}}`, `{{header.x-request-id}}` | Values from the request |
| `{{body.customer/id}}`, `{{xpath.Envelope/Body/order/id}}` | A value of a JSON body (JSON pointer) or of an XML/SOAP body (path without namespace prefixes) |
| `{{path.siret \| first(9)}}` | `443061841` |
| `{{fake.Email}}` | Fake data |
| `{{uuid}}`, `{{now_ms}}`, `{{now_iso}}`, `{{now_epoch}}`, `{{seq}}` | Generated values |
| `{{self_url}}` | The address of the request, without its query |
| `{{state}}` | The [state](docs/en/service-state.md) the service answers in |
| `{{row.name}}` | The cell of the row found in a [data table](docs/en/data-tables.md) |
| `{{script.total}}` | A value returned by the rule's script |
| `{{"2026-12-31T10:00:00Z" \| epoch_seconds}}`, `{{now_iso \| date("yyyy-MM-dd")}}` | `1798711200`, today's date: an ISO date, written in the template or taken from the request, in another unit or format |

Pipes: `lower`, `upper`, `trim`, `capitalize`, `first(n)`, `last(n)`, `substr(start, len)`, `default("x")`, `replace("a", "b")`, `prepend("x")`, `append("x")`, `length`, for an ISO 8601 date `epoch_ms`, `epoch_seconds`, `epoch_minutes`, `date("dd/MM/yyyy HH:mm")`, and for a value written inside a document `xml_text`, `xml_attr`, `cdata`, `json_string`, `json_value`. `{{path.id | fake(LastName)}}` gives fake data that is always the same for the same value.

The [fake data locale of a service](docs/en/services.md) sets the format of `FirstName`, `LastName`, `StreetName`, `City`, `Postcode`, `FullAddress`, `PhoneNumber`, `Iban`. Fake data kinds: `Email`, `CompanyName`, `DatePast`, `DateFuture`, `TimestampMs`, `BoolRandom`, `LoremSentence`, and French formats (`PhoneNumberFR`, `CityFR`, `PostcodeFR`, `FullAddressFR`, `CountryFR`, `IbanFR`, `Siren`, `Siret`). The visual builder adds integers in a range (`Integer{min,max}`).

A rule can also run a [Rhai](https://rhai.rs) script that reads the request and returns a value or a map used by the template. Besides the language itself it gets `random_int`, `seeded_int`, `seeded_pick` (same input, same answer), `uuid`, `fake`, `now_ms`, `now_iso`, `year`, `date_now`, `date_past`, `date_future`, `parse_date`, `parse_json`, `to_json`, `parse_xml_items`, `xml_element`, and `xml_text`, `xml_attr`, `cdata`, `json_string` to escape a value for where it lands. Scripts run in a sandbox: no file or network access, no `eval`; a run gets at most 10,000 operations, 500 ms, 16 MiB of memory, 64 variables at once and 32 call levels, and each value at most 1 MiB of text, 1,000 array items and 500 map entries. A script that reaches a limit stops with an error that names it. Full reference with examples: [Rhai scripts](docs/en/rhai-scripts.md).

## Deployment

### Container

The [Dockerfile](Dockerfile) builds the UI, embeds it in the binary, and copies that single file into an otherwise empty image (`scratch`: no operating system, no shell), running as an unprivileged user (uid 1000). The image listens on every interface (`BIND_ADDRESS=0.0.0.0`) and keeps its data in `/data`: mount a volume there.

[compose.yaml](compose.yaml) starts it with Docker Compose, on this machine only, with a volume for its data, a file system it cannot write to otherwise, no Linux capability and bounds of memory and processor. In a directory that holds this file:

```bash
docker compose up --detach   # then http://localhost:7342
```

### Kubernetes

The Helm chart ([charts/mimicway](charts/mimicway/values.yaml)) is published with each release, signed as the image is, and installs that image:

```bash
helm install mimicway oci://ghcr.io/eoth/charts/mimicway --version 0.6.0 --namespace mimicway --create-namespace \
  --set auth.openid.issuer=https://keycloak.example.com/realms/my-realm \
  --set auth.openid.clientId=mimicway --set auth.openid.redirectUri=https://mimicway.example.com/
```

Authentication is on, and the pod may connect to nothing but name resolution: `networkPolicy.egress` opens the way to your identity provider and to the backends you proxy, `ingress` the route to the interface, over TLS. On a cluster of your own, `--set auth.enabled=false` is enough. [k8s/README.md](k8s/README.md#with-helm) has an example of each.

Without Helm, [k8s/](k8s/) holds a Kustomize base (a single-replica Deployment with a read-only root file system, no privilege escalation, every capability dropped and no service account token, a PersistentVolumeClaim, a Service, a NetworkPolicy that refuses outbound traffic but name resolution) and three overlays: a standard `Ingress` or Gloo Edge, both over TLS, and `local`, without routing nor authentication, for a cluster of one's own. The base turns authentication on: fill in the settings of your identity provider first, or Mimicway refuses to start. See [k8s/README.md](k8s/README.md).

```bash
cd k8s/ingress
kustomize edit set image mimicway=<registry>/mimicway:<version>
kubectl create namespace mimicway
kubectl -n mimicway create secret tls mimicway-tls --cert=tls.crt --key=tls.key
kubectl apply -k .
```

Mimicway must be served from the root of a host, and by a single replica: the configuration lives in one file on one volume.

### Split UI and API

By default the UI calls the API on its own origin (`/api/...`), which works whenever one Mimicway serves both. If your ingress routes the API to another origin, set on the instance that serves the UI:

```bash
API_BASE_URL=https://mimicway-api.example.com
```

and on the instance that serves the API:

```bash
CORS_ALLOWED_ORIGINS=https://mimicway.example.com
```

The UI reads `API_BASE_URL` at startup from `GET /runtime-config.json`, so one image serves every environment without a rebuild. Check it with `curl https://mimicway.example.com/runtime-config.json`.

### Behind a proxy

Mimicway does not terminate TLS; put it behind your usual reverse proxy or ingress. When authentication is on, use HTTPS end to end for the UI, since it sends passwords to `/api/auth/login`.

## Backups

Before a change, the previous `mock-config.yaml` is copied to `{DATA_PATH}/backups/` (the last `BACKUP_MAX_COUNT` are kept). Changes coming in a burst share one copy, taken before the first of them: a change backs up only when the last backup is `BACKUP_MIN_INTERVAL_SECS` old (60 by default), so that an action sending several requests, such as merging an import, does not push the older copies out. Replacing the whole configuration (restore, import that replaces) always backs up first. A change that leaves the configuration as it is writes nothing, and a copy identical to the newest one is not made again. A full reset instead writes its copy to `backups/protected/`, kept 30 days whatever the rotation; the newest `PROTECTED_BACKUP_MAX_COUNT` are kept. A change that would grow the configuration past a cap (`MAX_CONFIG_BYTES`, `MAX_SERVICES_PER_GROUP`, `MAX_RULES_PER_GROUP`, `MAX_GROUPS_PER_USER`) is refused with 409 and a message that names the cap; a configuration already past one can still be edited and shrunk, and restoring a backup is never refused. Changes apply in memory at once and reach the disk in the background; on `SIGTERM` or Ctrl+C the server finishes writing before it exits.

Restore from the UI (Backups button, super-admins), or by hand: stop Mimicway, copy a backup over `mock-config.yaml`, start it again.

## Optional features

Both are compiled out by default: their code and dependencies are not in the standard binary.

- **Kafka** (`cargo build --release --features messaging-kafka`, needs cmake, a C toolchain and, on Linux, the libcurl headers (`libcurl4-openssl-dev`) to build librdkafka): consumes `KAFKA_LISTEN_TOPIC`, matches each message with the same rules and templates as HTTP (scripts excepted), optionally publishes the reply, keeps a message log and offers a simulator in the UI. See [Kafka](docs/en/kafka-messaging.md).
- **Raw TCP** (`--features tcp-mock`): listens on the ports you declare, on the same interface as HTTP (`BIND_ADDRESS`), and answers each message with fixed bytes, chosen by hexadecimal prefix or regex. No relay mode: a TCP mock never connects anywhere. Configuration lives in `{DATA_PATH}/tcp-config.yaml`. With authentication on, only super-admins see and change TCP mocks: they belong to no group. See [Raw TCP](docs/en/raw-tcp.md).

## Development

```bash
cargo test                               # Rust unit and integration tests
cargo test --features tcp-mock
cargo clippy --all-targets -- -D warnings
cd frontend && npm test                  # Vitest
cd frontend && npm run test:e2e          # Playwright, against a running Mimicway on :7342
bash scripts/check-api-tour.sh           # the API in six steps, against target/debug/mimicway on a free port
cd frontend && npm run docs:demo         # the demo at the top of this page, from a Mimicway on :7342 (needs Pillow)
```

For UI work with hot reload, run the binary, then `cd frontend && npm run dev` and open <http://localhost:5173>. `build.rs` embeds `frontend/dist` when it exists; `cargo build` without a built UI gives a binary that serves `STATIC_DIR` (`./frontend/dist` by default).

CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)) runs formatting, clippy and tests with each feature, the UI tests and build, the end-to-end suite against the real binary, `cargo-deny`, `npm audit`, an image build scanned by Trivy, and a secret scan; each job runs when a file it checks changes, and a change to the documentation runs the documentation checks and the secret scan only, plus the Rust job for [the API in six steps](docs/en/api-tour.md), whose commands it runs.

Code map ([ARCHITECTURE.md](ARCHITECTURE.md) says how the parts work together):

```
src/
  main.rs       startup, configuration errors, graceful shutdown
  lib.rs        the modules below, as a library for the binary and the fuzz targets
  server/       Axum router, management API, interception, browser guard, logs, observation, suggestions
  engine/       matcher, proxy, template renderer, Rhai sandbox
  auth/         sign-in (OpenID Connect, Keycloak password), sessions, API tokens, middleware, roles
  store/        YAML persistence, write-behind, backups
  models/       configuration schema
  settings.rs   settings read from environment variables
  i18n.rs       server message catalogues
  messaging/    Kafka (feature messaging-kafka)
  tcp/          raw TCP mocks (feature tcp-mock)
frontend/       Svelte 5 UI, Vitest and Playwright tests
k8s/            Kubernetes manifests
examples/       configurations and packs ready to import
```

### Translations

English is the source language: every message is written once, in English, in the code. Each other language is one catalogue keyed by the English text: [frontend/src/locales/fr.json](frontend/src/locales/fr.json) for the UI, [src/locales/fr.json](src/locales/fr.json) for API messages. Tests extract every message from the code and fail when a catalogue misses one, keeps an unused one or loses a placeholder; a pseudo-locale run fails on any text left untranslated in the UI. To add a language, add both catalogues and register the language in `frontend/src/lib/i18n.svelte.js` and `src/i18n.rs`. The documentation exists in English (`docs/en/`, `README.md`) and French (`docs/fr/`, `README.fr.md`), with the same pages, headings and screenshots in each language; CI checks it.

## Troubleshooting

| Symptom | Fix |
|---|---|
| A mock answers 404 | The URL must start with the service name (`/{name}/...`), and with the group code for a grouped service. The service page shows the exact URL. |
| The form refuses a name starting with `api` | Choose a [service name](docs/en/services.md) such as `orders`. The listen path can still start with `/api`. |
| A method or sub-path is not mocked | Methods belong to rules: add a rule for that method and sub-path. |
| The UI shows a blank page | The binary was built before the UI: build the UI, then the binary again, or point `STATIC_DIR` to `frontend/dist` (an absolute path on Windows). The startup log says where the UI comes from. |
| Port 7342 already in use | Set `PORT`, or stop the other process. |
| Other machines cannot reach Mimicway | It listens on `127.0.0.1` by default: set `BIND_ADDRESS=0.0.0.0` (and turn authentication on, unless the network is trusted). |
| 403 "Cross-site request refused" | The UI is served from another origin: add it to `CORS_ALLOWED_ORIGINS`. |
| 503 "Mimicway is handling too many requests at once" | `MAX_REQUESTS_IN_FLIGHT`, `MAX_BUFFERED_BODY_SIZE` or `MAX_OPEN_STREAMS` is reached (the log says which, at most every 10 seconds): retry, or raise the limit with the memory it needs. |
| 429 "Too many failed sign-ins" or "Too many changes in a short time" | `LOGIN_FAILURES_PER_MINUTE` or `API_WRITES_PER_MINUTE` is reached: wait for the seconds given, or raise the limit. If it happens to people who did nothing, they share the address of a reverse proxy: name it in `TRUSTED_PROXIES` (the log says when that seems to be the case). |
| 408 "The request body arrived too slowly" | A request body must arrive at 16 KiB/s on average after 10 seconds; request headers within 10 seconds. These bounds stop a client from holding connections by sending slowly. |
| 403 "this Mimicway does not answer to the name …" | Call it through `localhost` or an IP address, or add that name to `ALLOWED_HOSTS`. |
| Nobody can sign in: "Authentication service unavailable" | The server log says why the provider cannot be used: its address names another issuer (a final slash is enough), the client secret is wrong, its certificate comes from an authority to give in `OIDC_CA_FILE`, or the network stops the server on its way there. |
| Login refused although the password is right | Keycloak issues tokens under another URL than `KEYCLOAK_URL`, or for another client: set `KEYCLOAK_ISSUER`, check `KEYCLOAK_CLIENT_ID` (the server log names the cause). |
| `link.exe not found` on Windows | Install the Visual Studio Build Tools with the C++ workload. |
| Kafka build fails on Windows with a path length error | Set `CARGO_TARGET_DIR` to a short path such as `C:\lm-target`. |

## Project

- [ROADMAP.md](ROADMAP.md): what is planned, and in which order.
- [ARCHITECTURE.md](ARCHITECTURE.md): how Mimicway is built.
- [MIGRATING.md](MIGRATING.md): upgrading an installation, from lightMock or past a change that needs something from you.
- [CHANGELOG.md](CHANGELOG.md): changes by release.
- [SECURITY.md](SECURITY.md): supported versions and private vulnerability reporting.
- [CONTRIBUTING.md](CONTRIBUTING.md): how to propose a change, run the checks and add a language; [code of conduct](CODE_OF_CONDUCT.md).
- [GOVERNANCE.md](GOVERNANCE.md): who decides what, and how.
- License: [MIT](LICENSE).
