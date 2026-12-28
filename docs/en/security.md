[Français](../fr/security.md)

# Security model

This page is meant for whoever has to decide whether Mimicway may run in their environment: what it exposes, what it talks to, what it trusts, what it protects and what it leaves to the deployment. Every statement below is enforced by code and covered by tests; the file and test names are given so that each one can be checked.

## In one paragraph

Mimicway is a single process with no database, no telemetry and no outbound traffic of its own. It listens on one HTTP port (and optionally on raw TCP ports you configure), serves its UI and management API there, and answers the traffic of the services you define: from rules (mock) or by forwarding to the backend you configured (proxy). It only calls out to that backend, to Keycloak if you enable authentication, and to Kafka if you build and enable it.

## What it exposes

| Surface | Path or port | Who is expected to call it |
|---|---|---|
| Management API | `/api/...` | The UI and your automation. Protected by Keycloak tokens when `AUTH_ENABLED=true`. |
| UI shell | `/`, `/index.html`, `/assets/...`, `/runtime-config.json` | Browsers. Public on purpose: it shows the login screen. |
| Service traffic | `/{service}/...`, `/{group code}/{service}/...` | The applications under test. Never requires a Mimicway token: it carries the applications' own credentials. |
| Raw TCP mocks | ports you configure, on the `BIND_ADDRESS` interface (`tcp-mock` feature, off by default) | Clients of binary protocols. |

By default the binary listens on `127.0.0.1` only (`BIND_ADDRESS`). The container image sets `0.0.0.0`, the container network being the boundary there; the documented `docker run` publishes the port on the host's loopback only (`-p 127.0.0.1:7342:7342`).

## Every outbound network flow

There is no other one: no telemetry, no update check, no hard-coded host. Outbound calls are made in `src/engine/proxy.rs` (proxy, callbacks and ping), `src/auth/keycloak.rs` (Keycloak) and `src/messaging/` (Kafka, feature-gated); `src/tcp/` only listens.

| Flow | Trigger | Destination | Bounds |
|---|---|---|---|
| Availability ping | A user clicks "test the target" | `real_target_url` of that service, within `PROXY_ALLOWED_TARGETS` when set | TCP connection only, no HTTP request, no TLS handshake; none at all to a target the relay refuses; 3 s timeout; result cached 2 minutes, a refusal excepted |
| Proxy | A request matches a service in proxy mode, or a rule with `action: proxy` | `real_target_url` of that service, never another host, within `PROXY_ALLOWED_TARGETS` when set; with that list unset, through the HTTP proxy that `HTTP_PROXY`, `HTTPS_PROXY` or `ALL_PROXY` names, if the operator sets one | 10 s to connect, 120 s of silence at most (`PROXY_READ_TIMEOUT_SECS`); redirects are not followed; paths with `.`/`..` segments are refused before forwarding |
| Callbacks | A mocked rule that has [callbacks](callbacks.md) has answered | The address written in the rule, or given by the request it answered, within `PROXY_ALLOWED_TARGETS` when set; with that list unset, anywhere but link-local and cloud metadata addresses, and, for an address the request gives, but loopback ones while Mimicway listens beyond its machine; never through an HTTP proxy | 5 callbacks per response, 1 MiB each with an address of 8 KiB, 32 MiB waiting in all (8 KiB at least each), 10 minutes of delay at most; 10 s overall; the answer is not read; redirects are not followed; refused by the management API of any Mimicway; three in a chain at most |
| Target lookup | Saving a new or changed proxy target while `PROXY_ALLOWED_TARGETS` is set; in automatic observation, a response that names an address no service reaches, before a service is created in front of it | The system's DNS resolver, for the target's name | 5 s; no connection to the target |
| Keycloak | `AUTH_ENABLED=true` only | `KEYCLOAK_URL`, never another host; through the HTTP proxy that `HTTP_PROXY`, `HTTPS_PROXY` or `ALL_PROXY` names, if the operator sets one | Login, token refresh, realm key set (cached 5 minutes); 5 s to connect, 10 s overall; redirects are not followed |
| Kafka | Built with `--features messaging-kafka` **and** `KAFKA_ENABLED=true` | `KAFKA_BROKERS`, and the brokers their cluster names | Consumer and producer on the configured topics |

`mimicway report` prints what an instance does with the settings and the data it is given, without starting it: its version, the commit and the optional features it was built with, the address it listens on, the directory it writes in, each flow of this table with where it leads now, and the limits in force. Run it with the environment of the server, in its container for instance; it prints no secret, and `tests/report.rs` holds its flows to this table.

The end-to-end tests of the CI run every instance under a system-call trace (`scripts/traced.sh`), and `scripts/syscall-trace.mjs` fails them if one of them changed a file outside its data directory, listened elsewhere than on its address, looked up or connected to a host other than its configured targets, or started a program. The trace sees Linux only, and only what those tests make the server do.

## Where the proxy may connect

`PROXY_ALLOWED_TARGETS` lists the targets the proxies and the [callbacks](callbacks.md) may reach, separated by commas: a host name (`api.example.com`), its subdomains (`*.example.com`: any depth, not `example.com` itself), an address (`10.0.0.5`, `::1`) or a range (`10.0.0.0/8`, `fd00::/8`). Ports are not restricted. **Unset, nothing changes: every target is allowed**, as before the setting existed. Set but empty, no target is allowed. A value that cannot be read (not UTF-8, a port, a scheme, a path, a `*` elsewhere than a leading `*.`, a range with bits set past its prefix) stops the server at start and names the entry: a misspelt list never falls back to allowing everything.

The list applies to the addresses a connection really uses ([decision 3](../../decisions/0003-where-the-proxy-may-connect.md), `src/engine/proxy/targets.rs`). The relay's HTTP client resolves a target's name through Mimicway's own resolver, which hands it only the addresses the list admits: a name that resolves elsewhere, or elsewhere a moment later, cannot lead the connection outside. A target written as an address, in any spelling the URL standard reads (`2130706433`, `0x7f.1`, `[::ffff:127.0.0.1]`), is judged before anything is sent. The same judgement serves the three relays (a service in proxy mode, an observed service, a rule with `action: proxy`), the WSDL requests let through, and the availability check.

- A name that a name or subdomains entry matches may connect to the addresses it resolves to; a name that no entry matches, only to those an address or range entry holds.
- Link-local addresses (`169.254.0.0/16`, where most clouds serve their metadata, and `fe80::/10`), unspecified ones (`0.0.0.0`, which Linux connects to the machine itself, and `::`) and the metadata endpoints of AWS over IPv6 (`fd00:ec2::254`) and of Alibaba Cloud (`100.100.100.200`) are admitted only by an entry inside their own range (`169.254.169.254`, `169.254.0.0/16`, `fd00:ec2::254`): a listed name that resolves there is refused, and `0.0.0.0/0` or `fd00::/8` does not open them. It does admit loopback addresses (`127.0.0.1`, the machine's own services): list narrower ranges to keep those out.
- An IPv4 address written in IPv6 (`::ffff:a.b.c.d`) is judged as that IPv4 address.
- A refused relay answers 502 with a sentence that names `PROXY_ALLOWED_TARGETS`, and is written in the request log; a refused availability check says "Refused", with the reason.
- Saving refuses a new or changed target outside the list (creating a service, changing its target, importing a configuration), and says why, once the editor's right to save the service is checked (a user without it learns nothing of where a name resolves); a name that no entry matches and that does not resolve is refused too, since nothing proves it inside. A target already stored is judged at each connection, not when its service is saved again.
- With the list set, the relay connects directly: `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` are ignored, so that the address judged is the address connected. Redirects are never followed.

Tests: `src/engine/proxy/targets/tests.rs` resolves real names and sends spellings of loopback and unspecified addresses to real sockets, through each relay, the availability check and saving. Not seen: IPv6 addresses that embed an IPv4 address other than in the mapped form (NAT64, 6to4) are judged as IPv6 addresses; a listed name is trusted with every address its DNS gives outside the special ranges; a cloud metadata endpoint outside link-local other than the two named is an ordinary address.

## Who is trusted with what

**The operator** (environment variables, container, network) is fully trusted.

**Configuration editors** (UI and API users) define responses, proxy targets and scripts. Without authentication, anyone who can reach the management API is an editor with every right: that is the intended mode for a developer's machine, which is why the binary only listens on loopback by default. With `AUTH_ENABLED=true`, editors are Keycloak users and rights follow groups: a group admin manages the group's services and members, a member edits its services, and only super-admins (`SUPER_ADMINS`) manage ungrouped services and the raw TCP mocks, read the Kafka message log or simulate messages, reset the configuration or restore backups. These boundaries are checked on every endpoint, including moves between groups, the full configuration export and the request log (`src/server/api.rs`, tests in `src/server/api/authz_tests.rs`).

Because an editor chooses proxy targets, Mimicway sends HTTP requests to any host an editor configures, unless the operator lists the allowed ones in `PROXY_ALLOWED_TARGETS` ([above](#where-the-proxy-may-connect)). Decide who may edit (authentication), set that list, and keep a network policy as the outer fence.

**Rule scripts** (Rhai) are written by editors and run on every matching request, in a sandbox: at most 10,000 operations, 500 ms, 16 MiB of memory (counted by the allocator, whatever holds it) and 64 variables per run, bounded call depth, string, array and map sizes (the native functions, `replace` and `split` stop before building a value over those sizes), no file access (`import` resolves nothing), no `eval`, no network, and output of `print`/`debug` sent to the debug log. The native functions never panic, whatever their arguments (`src/engine/script.rs`, tests next to it).

**Service traffic** (paths, headers, bodies sent by the applications under test) is untrusted input: bodies are limited to 10 MiB, JSON conditions and `{{body.…}}` variables read the value they point to without building the document, XML is parsed without DTDs or entity expansion and read no further than 1,024 nested elements, regular expressions of the rules are compiled once with a size limit, and path parameters are decoded as UTF-8.

**Every client** is bounded in time and memory (`src/server/limits.rs`): request headers within 10 seconds (which also closes a keep-alive connection idle that long), request bodies at 16 KiB/s on average after 10 seconds of grace (else 408), at most `MAX_REQUESTS_IN_FLIGHT` requests at once (1,024) and `MAX_BUFFERED_BODY_SIZE` bytes of request bodies held in memory (48 MiB); past either, 503 at once rather than a queue. A response sent as server-sent events keeps its connection after its request is done, for ten minutes at most (the bounds of a stream are checked when its rule is saved), with at most 1 MiB of rendered events and no request body: at most `MAX_OPEN_STREAMS` streams are open at once (256), and the next one gets 503 at once too. A body that the chaos mode sends slowly takes ten minutes at most (eleven for a client that reads late) and holds the same places, one more for each 256 KiB of it: 64 MiB for them all. A client that takes nothing more of what is written to it for 60 seconds is disconnected, as reverse proxies do, whatever it asked for. One that reads only a few KB/s, with much already waiting on its side, may look the same: the system tells the sender only once a good part of it is read. A server asked to stop gives the responses in progress 8 seconds, then writes its configuration and ends. Measured with 10 MiB bodies sent in parallel to a mocked service whose rule has a JSON condition, a script and a `{{body.…}}` variable: the process peaks at 130 MB, within the 256 MiB of the Kubernetes manifests (it reached 2.5 GB for ten such requests before these bounds).

**Repeated calls to the management API** are slowed down per client (`src/server/rate_limits.rs`): 10 failed sign-ins at once per address, then one every 6 seconds (`LOGIN_FAILURES_PER_MINUTE`), and 1,200 calls that change something per signed-in user, or per address without authentication, then 20 a second (`API_WRITES_PER_MINUTE`); past either, 429 with the seconds to wait in `Retry-After`. Guesses sent together are refused past the limit like those sent one by one, and a sign-in that succeeds gives its place back. The address is the one of the connection, or, when that is one of the `TRUSTED_PROXIES`, the last one a trusted proxy wrote in `X-Forwarded-For`: what a client writes there itself is not read, unless its own address is in that list, which must therefore hold the proxies and no client. Mocked and proxied services are never limited. These limits slow one address down; many addresses guessing the password of one account are for Keycloak to stop (its brute force detection, off by default in a realm).

**What users create and keep** is capped too (`src/store/quotas.rs`), so that one signed-in user cannot grow the configuration, the disk and the time of every write: 2 MiB of configuration (`MAX_CONFIG_BYTES`), 100 services and 1,000 rules per group (`MAX_SERVICES_PER_GROUP`, `MAX_RULES_PER_GROUP`), 20 groups administered per user (`MAX_GROUPS_PER_USER`), 10 copies kept by full resets (`PROTECTED_BACKUP_MAX_COUNT`), 20 MiB of files that rules answer with (`MAX_FILES_BYTES`), 10 MiB each. Such a file is read from the disk 64 KiB at a time, so that a slow client holds no more of it in memory, and the management API gives it back as a download only, never as a page of the interface. A change past a cap is refused with 409 and a message that names it.

**Proxied backends** are untrusted too: their responses are streamed back as they come; only traffic observation and recording, when a user enables them for a service, keep bounded copies. While a service is recorded, its relay asks the backend for an uncompressed answer and, on a `GET` or a `HEAD`, drops `If-None-Match` and `If-Modified-Since`; the answer reaches the caller unchanged. One relay changes what it relays: a service observed in automatic mode, turned on by someone who may create a service in its group, replaces in the responses it relays the addresses that a service in proxy mode of the same group reaches by that service's address, and marks such a response not to be stored ([decision 4](../../decisions/0004-automatic-observation-rewrites-the-relayed-addresses.md)). It writes nothing the backend did not send but Mimicway's address, from the request's `Host` as the URL parser writes it, and the service's path; it rewrites only a body it already holds for observation, never into a larger one than that bound, and opens no connection: the application's next call goes to a service whose target was judged like any other. Automatic mode also writes the configuration: before rewriting, it creates in the same group a proxy service in front of each address of the response that no service reaches (30 per observation at most), through the checks of the service form, `PROXY_ALLOWED_TARGETS` and the configuration's caps included, with the rights of whoever turned it on read again each time; and it saves the suggested rules (100 per service at most), never over a rule a user wrote or changed. Mimicway thus connects to an address a backend named only when a call reaches the service created for it: the application's, which would have called that address directly, or anyone's who reaches the service port, as for any proxy service. That address, and every address its name resolves to when the service is created, is never a loopback address on Mimicway's port, a link-local or metadata address, nor, while Mimicway listens beyond its machine, any loopback address, nor a name Mimicway cannot resolve; Mimicway's own address on another network (a container's, a Kubernetes service name) is not recognised; what a name resolves to later is judged by `PROXY_ALLOWED_TARGETS` only, at each connection: set it where backends are not trusted.

**Other websites open in a browser** must not be able to drive a Mimicway reachable from that browser (`src/server/browser_guard.rs`):
- the management API answers cross-origin calls only for the origins listed in `CORS_ALLOWED_ORIGINS` (none by default);
- state-changing API requests that the browser marks as cross-site are refused unless their origin is listed; a browser that does not mark them (`Sec-Fetch-Site`: Safari before 16.4, older Firefox) is judged by the `Origin` it sends, refused when it is neither the address called nor listed (`null` included);
- without authentication, on any interface, the API answers only requests addressed to `localhost`, `*.localhost`, an IP address or a name listed in `ALLOWED_HOSTS` (and the host of `API_BASE_URL`), which defeats DNS rebinding: a page can make its own domain name resolve to Mimicway's address, but not change the name the browser sends. With authentication on and listening beyond loopback, any name is answered unless `ALLOWED_HOSTS` lists them: a rebound page cannot obtain a user's token. HTTP/2's `:authority` is checked like `Host`, and a request naming no host is refused;
- the UI and the API are served with a content security policy (no inline script, no framing), `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`. Responses of mocked and proxied services keep their headers and body, plus `Content-Security-Policy: sandbox …` without `allow-same-origin`: opened in a browser, such a page runs in an opaque origin of its own, so that a script written by an editor, sent by a backend or reflected from a request value by a template can neither read the interface's token nor call the management API as the interface ([decision 1](../../decisions/0001-service-responses-in-an-opaque-origin.md)).

## Authentication

When enabled, Mimicway validates Keycloak access tokens locally against the realm's published keys: asymmetric signature (RSA, RSA-PSS, ECDSA, EdDSA; never HMAC or `none`), issuer (`KEYCLOAK_ISSUER` if tokens carry another URL than `KEYCLOAK_URL`), expiry, and the client the token was issued to (`azp` or `aud` must name `KEYCLOAK_CLIENT_ID`). Keycloak is never asked to validate a token on Mimicway's behalf. An unknown key id refreshes the key set at most once every 30 seconds. Error responses carry no internal detail. Tests run against a fake realm signing real tokens (`src/auth/keycloak/tests.rs`).

Scripts use [API tokens](authentication.md#api-tokens) (`src/auth/tokens.rs`, [decision 7](../../decisions/0007-api-tokens.md)): 256 random bits, of which the server keeps only the SHA-256, in `api-tokens.json` (readable by its own account alone); a scope, groups, and an end that is mandatory. Mimicway checks them itself, and never sends one to Keycloak. A token never does more than a person with the same rights, and `src/server/api/access_tests.rs` tries every route of the API with each kind.

The login form uses Keycloak's password grant. Replacing it with the authorization code flow with PKCE, and supporting any OpenID Connect provider, are planned (see [ROADMAP.md](../../ROADMAP.md)).

## Data

- **Configuration**: one YAML file in `DATA_PATH` (`mock-config.yaml`), written atomically, with rotated backups in `backups/` and a protected backup before each reset (kept 30 days). The files that rules answer with are in `files/`, the API tokens, as SHA-256 hashes, in `api-tokens.json`. It holds what editors type: avoid putting real credentials in mock responses or scripts. With `MOCKS_DIR`, the mocks are [files](mocks-as-files.md) that Mimicway reads and never writes: who may change them is for the file system and the repository to say.
- **Request log**: the last 200 requests, in memory only, bodies truncated to 16 KiB. Credential headers (`Authorization`, `Proxy-Authorization`, `Cookie`, `Set-Cookie`, `X-Api-Key`, `X-Auth-Token`, `X-Amz-Security-Token`, plus `REDACT_HEADERS`) are stored as `[redacted]`, and the same applies to traffic observation; suggested rules never copy them. With authentication, users only see the entries of the services they can access.
- **[Collections](collections.md)**: what the applications under test create in the collections of a service, in memory only, credentials and personal values as they were sent; bounded (1 MiB for an item, 10,000 items and 10 MiB for a collection, 128 MiB for the instance, 24 MiB a service and 48 MiB in all for the answers clients have not read yet); forgotten when the service changes, when its collections are reset, when the whole configuration is replaced and on a restart. Every client of the service reads them. The items at the start are part of the configuration.
- **Traffic observation**: only for a service a user chose to observe, or, in automatic mode, for a service that mode created as part of the observation a user turned on; in memory only, never written to disk, except what automatic mode saves into the configuration (and so into its backups): the services it creates and the rules it saves, built from the observed responses like the rules a user accepts by a click, the personal values and the tokens recognised replaced as in a recording (below); bounded (the `TRAFFIC_OBSERVATION_*` settings: bytes of each body, endpoints followed, exchanges per endpoint, failed relays kept); forgotten when observation stops, whenever the identity of the service changes (renamed, moved, deleted, its group renamed or deleted), when the whole configuration is replaced (import, restore, full reset) and on a restart, whatever route makes the change; a relay still running then keeps nothing. Each call keeps 16 KiB at most outside its bodies on each side, cut and shown as cut beyond; the worst case at the default settings is about 136 MiB. It keeps each exchange relayed (request and response) and each relay that got no response (backend unreachable, timeout, target refused), with its request. Credential headers are replaced by `[redacted]` before anything is kept, so that the calls read back through `GET …/observed-calls` and the `curl` command the interface builds from one hold `[redacted]`, never the secret. That command never lets a value of the traffic name a file for curl to read (the body goes with `--data-raw`) and holds no control character a terminal acts on when it is pasted (such a body is read from the downloaded file). Reading the calls of a service asks for the right to read its suggestions. **Not redacted**, here as in the request log: a credential carried in the query string (`?api_key=…`) or in a body (a password in a SOAP envelope), and a header that holds one under a name the list does not know: add that name to `REDACT_HEADERS`. Answers of the API carry no cache instruction (`Cache-Control`), like the request log.
- **Recording** ([decision 5](../../decisions/0005-a-recording-says-what-the-requests-said.md)): only for a service in proxy mode that someone who may change it chose to record; each exchange is held whole, in memory, within 1,000 requests and 2 MiB per service and 8 MiB in all, and forgotten when the recording is saved or discarded, when the identity of the service changes, when the whole configuration is replaced and on a restart. The credential headers of the requests are never read. Saving writes rules into the configuration, and so into its backups: a field of a query or of a body recognised as a credential, by its name, that of what holds it or its form, becomes a condition on its presence, never on its value; the personal values and the tokens recognised, in the requests and in the answers, are replaced before anything is written ([decision 6](../../decisions/0006-personal-values-are-replaced-where-they-stand.md)): by fake data whose seed is a keyed hash of the value, under a key drawn for the recording, held in memory and never written, so that the value cannot be found again from the file; a condition asks for the shape of such a value or for its presence. **What is not recognised is written**: a personal detail in a sentence, or under a name of the application's own, is then on disk ([what is recognised](record-and-replay.md#passwords-and-personal-data)); the panel shows the conditions before anything is saved. Record with test data. What the panel shows (`GET …/recording`) are the conditions of these rules, never the bodies.
- **Logs** (stdout): no request bodies, no credentials; proxy URLs lose their `user:password@` part and their query.

## Supply chain and build

- `Cargo.lock` and `frontend/package-lock.json` are committed: builds resolve exactly the same dependency graph.
- CI fails on any known vulnerability of a locked dependency (RustSec through cargo deny, and OSV, which also holds GitHub's advisories, for every lock file), on a yanked crate, on a license outside a permissive allow-list and on a dependency from outside crates.io ([deny.toml](../../deny.toml)), on npm advisories (high severity and above, build and test tools included), on critical or high vulnerabilities of the container image (Trivy) and on committed secrets (gitleaks).
- The server's parsers and matchers of untrusted input (request conditions, sub-paths, XML paths, templates, raw TCP hexadecimal, configuration imports) are fuzzed by ClusterFuzzLite, five minutes on each pull request that changes them and an hour every week; the UI's own parsers have property tests.
- CodeQL analyses the server (Rust), the interface (JavaScript) and the CI workflows whenever they change, the workflows on every pull request, and all three weekly; its alerts are listed in the repository's Security tab.
- The CI's third-party actions are pinned to commit SHAs, and Dependabot proposes their updates along with those of the crates, npm packages and base images.
- The application contains no `unsafe` Rust, tests included (`#![forbid(unsafe_code)]`). The one exception is the global allocator ([`alloc/`](../../alloc/README.md)), which calls the system allocator unchanged and counts the bytes each thread holds, so that a script run stops at its memory budget; its tests run under Miri.
- The image holds the static binary and its data directory, nothing else (`FROM scratch`): no operating system, shell or system package, so nothing in it but Mimicway's own code for a vulnerability to sit in. It runs as a non-root user (uid 1000); the Kubernetes manifests add a read-only root filesystem, no privilege escalation and no Linux capability.
- Releases are built from the tagged commit by `.github/workflows/release.yml`, and published only once a maintainer approves the deployment to the protected `release` environment; no checkout keeps the job's token. Every archive and SBOM is published with its keyless signature and the build provenance of all of them (Sigstore, the workflow's identity, no long-lived key), the release carries a CycloneDX SBOM for the Rust crates and one for the UI's shipped packages, and the image is signed and attested the same way. [SECURITY.md](../../SECURITY.md#verifying-a-release) gives the verification commands.
- The Linux binaries and their archives are reproducible: the release workflow builds each one twice, on two machines, and publishes nothing unless both give the same bytes, and anyone can rebuild them from the tag to compare ([SECURITY.md](../../SECURITY.md#rebuilding-a-release)).
- The base images of both Dockerfiles are pinned by digest.

## Hardening checklist

1. Shared instance: set `AUTH_ENABLED=true` with Keycloak and list `SUPER_ADMINS`.
2. Keep the default loopback binding on workstations; in a cluster, expose Mimicway through your ingress with TLS (Mimicway itself serves plain HTTP).
3. List the backends you actually proxy in `PROXY_ALLOWED_TARGETS`, and restrict egress (Kubernetes `NetworkPolicy`, firewall) to them and to Keycloak. The Kubernetes base refuses everything but name resolution: add a policy of your own for those ([k8s/README.md](../../k8s/README.md#network-policy)).
4. Set `CORS_ALLOWED_ORIGINS` only if the UI is served from another origin than the API.
5. Add your own credential header names to `REDACT_HEADERS`.
6. Use the provided image and manifests, or reproduce their restrictions (non-root, read-only root filesystem, no capabilities).
7. Behind an ingress or a reverse proxy, name it (its own addresses, never a range clients connect from) in `TRUSTED_PROXIES`, so that failed sign-ins are counted for the client that made them, and turn on the brute force detection of the Keycloak realm.

## Known limits

- No built-in TLS or audit trail of configuration changes (the backups keep previous versions; an audit log is planned).
- Without authentication, every user is a super-admin. This is intended for local use only.
- Authentication supports Keycloak only for now.

## Why these guarantees hold

The sections above state the facts. This one ties them into an argument, the project's assurance case: what Mimicway promises, against whom, where trust changes hands, and why its design and its code keep each promise.

### Security requirements

1. Mimicway opens no connection that its operator or an editor did not configure.
2. Without authentication, only the local machine reaches the management API.
3. With authentication, a user reaches only the services and groups their roles allow, on every endpoint.
4. A web page open in a browser cannot drive a Mimicway that this browser can reach.
5. The traffic of the applications under test and the answers of proxied backends cannot crash the server, exhaust its memory, run code or reach its files.
6. Credentials seen in traffic are not kept in logs, observations or suggestions.
7. An accepted change of configuration is never lost, and the previous configuration can be restored.

### Threat model

| Who | What they could try | What stops them |
|---|---|---|
| A website that a developer visits while Mimicway runs on their machine | Cross-site requests to the management API, DNS rebinding | The browser guard: CORS allow-list, refusal of cross-site writes, host name check without authentication |
| Anyone on a network the port is exposed to | Reading or changing the mocks | Loopback by default; authentication with Keycloak; TLS at the ingress |
| An authenticated user, or an API token | Reaching another group's services, or administration | Authorization on every endpoint, tested through the real router with signed tokens |
| An editor, trusted to configure | Pointing a proxy at internal services or the cloud metadata endpoint | `PROXY_ALLOWED_TARGETS`, judged on the addresses connected, after DNS; link-local addresses only when listed on their own; an egress policy |
| Whoever calls a service whose rule calls back the address that the request gives | Making Mimicway send that call to an internal service, or to itself | `PROXY_ALLOWED_TARGETS`; without it, no link-local nor metadata address, no loopback one once Mimicway listens beyond its machine, and a management API that refuses every callback; the method, the headers and the body are those the editor wrote; the caller learns nothing of the answer; an egress policy |
| An editor, trusted to configure | Escaping from a rule script | The Rhai sandbox: no file, network, `import` or `eval`, bounded operations, sizes and depth |
| The applications under test, a proxied backend | Oversized or malformed input, path traversal, resource exhaustion | Body limit, typed parsing, XML without DTD, size-limited regular expressions, dot segments refused, timeouts, fuzzed parsers |
| A proxied backend observed in automatic mode | Making Mimicway create services towards targets of its choosing, or many of them | Turned on by a group admin only; a service only in front of an address the response names with a path, in the observed group, 30 per observation, through the service form's checks and `PROXY_ALLOWED_TARGETS`; no connection to it before the application calls it through Mimicway |
| A compromised dependency or CI action | Malicious code or a known vulnerability in the build | Lock files, actions and images pinned by digest, cargo deny, OSV, npm audit, Trivy, Dependabot, CodeQL |

The operator (environment, container, network) is trusted. Editors are trusted to choose proxy targets: forwarding to the host an editor configured is what a proxy does. An admin who turns automatic observation on lets the observed backend choose, among the addresses its responses name, the targets of the services that observation creates (30 at most), never a loopback address on Mimicway's port, a link-local or metadata address, nor, while Mimicway listens beyond its machine, any loopback address, judged on the address as written and on what its name resolves to when the service is created. The deployment bounds that choice, with `PROXY_ALLOWED_TARGETS` and with an egress policy (point 3 of the hardening checklist).

### Trust boundaries

- **The HTTP port.** Everything that crosses it is untrusted: management requests are authenticated and authorized when authentication is on, and service traffic is data for the rules, never an instruction to Mimicway.
- **The browser's origin.** The management API answers another origin only when `CORS_ALLOWED_ORIGINS` lists it.
- **Roles.** Anonymous caller, authenticated user, group member, group admin, super-admin; the [authorization matrix](../../REVIEWING.md#authorization-matrix) says which one each endpoint needs.
- **The script sandbox.** Rhai code written by editors runs inside the process, without access to anything outside its sandbox.
- **Outbound answers.** Proxied backends and Keycloak are untrusted: their answers are streamed back or parsed as data, within timeouts.
- **The file system.** Mimicway writes under `DATA_PATH` only, to file names it generates or checks against their pattern.

### Secure design principles

| Principle | How it applies |
|---|---|
| Economy of mechanism | One process, no database, one module for every outbound HTTP call, one store for the configuration. |
| Fail-safe defaults | Loopback only, no CORS origin, redirects not followed. With `AUTH_ENABLED=true` but its Keycloak settings missing, Mimicway refuses to start; when Keycloak cannot be reached, protected routes refuse the request. |
| Complete mediation | Every management endpoint but the four public ones checks the caller's right on each request, moves between groups and the full configuration export included. |
| Open design | The code and this model are public; protection rests on Keycloak's keys and on the network policy, not on secrecy. |
| Separation of privilege | Resetting, restoring backups and managing ungrouped services or raw TCP mocks, like reading the Kafka message log and simulating messages, need the super-admin role; a group admin manages their own group only. |
| Least privilege | The image runs as a non-root user, on a read-only root filesystem, without Linux capabilities; CI jobs get read-only tokens, and write access only where a job needs it. |
| Least common mechanism | State kept per service (sequence counters, observations), and shared views (configuration, request log) filtered per user. |
| Psychological acceptability | The safe setup needs no configuration on a workstation; refusals say why, in the user's language. |
| Limited attack surface | One port, no telemetry, optional features not compiled unless asked for, interface files served by exact name. |
| Input validation with allowlists | Names match `[A-Za-z0-9_-]+` and avoid reserved routes, HTTP methods come from a fixed list, backup file names must match the pattern the server generates, and request and configuration bodies are parsed into typed structures. |

### Common weaknesses countered

| Weakness (OWASP Top 10 2021, CWE) | Countered by |
|---|---|
| Broken access control (A01, CWE-862, CWE-863) | The authorization matrix, enforced in each handler and tested with real tokens (`src/server/api/authz_tests.rs`). |
| Cryptographic failures (A02) | No cryptography of its own; asymmetric token signatures only, never HMAC or `none`; outbound TLS by rustls, certificates verified. |
| Injection and cross-site scripting (A03, CWE-79, CWE-94) | No SQL and no shell; templates insert request values without evaluating them; scripts run in the sandbox without `eval`; the interface escapes every value (no raw HTML) under a content security policy that forbids inline scripts; service responses, which share the interface's origin, are rendered in an opaque origin (`sandbox`), and the interface keeps its token in memory only. |
| Insecure design (A04) | This model, the [reviewer guide](../../REVIEWING.md) and the fuzzed parsers. |
| Security misconfiguration (A05) | Safe defaults, the hardening checklist and manifests that apply it. |
| Vulnerable and outdated components (A06, CWE-1104) | Lock files, advisories checked on every change of a manifest and weekly, Dependabot updates. |
| Identification and authentication failures (A07, CWE-287) | Delegated to Keycloak; tokens checked locally for signature, issuer, expiry and client. |
| Software and data integrity failures (A08, CWE-502) | Typed deserialization only; actions and base images pinned; releases signed, with their provenance; configuration written atomically, with backups. |
| Security logging and monitoring failures (A09) | Request log and server logs without credentials; an audit log of configuration changes is planned. |
| Server-side request forgery (A10, CWE-918) | Requests go only to the target an editor configured, or that automatic observation created from an address a proxied backend named (never from the request of the caller), and only within `PROXY_ALLOWED_TARGETS` when it is set, judged on the addresses connected; redirects are not followed and dot segments are refused. A callback alone may go to an address that the request gives, when an editor wrote the rule so: the row of the callbacks, in the table of the flows, says where it may not. |
| Path traversal (CWE-22) | Backup names checked before any disk access; embedded interface files served from a fixed table, a `STATIC_DIR` through tower-http's `ServeDir`, which refuses parent segments. |
| Uncontrolled resource consumption (CWE-400) | Limits on bodies, logs, observations and queues; size-limited regular expressions; bounded script operations; timeouts on proxying and Keycloak. |
| Cross-site request forgery (CWE-352) | Cross-site writes refused by the browser guard. |
| Memory safety (CWE-787, CWE-125) | Mimicway's own code is Rust without `unsafe` but its allocator (four methods that call the system's, checked under Miri), and its parsers of untrusted input are fuzzed with AddressSanitizer. |

To report a vulnerability, see [SECURITY.md](../../SECURITY.md).
