[Français](../fr/security-review.md)

# The security reviewer's file

One page for whoever has to approve Mimicway: the questions usually asked, a short answer, and where to check it. The CI holds to the code the table of access, the names of the flows and of the settings, and the defaults that are numbers; it also runs the commands of this page as they are written. The [security model](security.md) says more on each point, and [REVIEWING.md](../../REVIEWING.md) guides a reading of the code.

## Questions and answers

| Question | Answer | Proof |
|---|---|---|
| What is it? | A server that answers in place of the services an application calls (mocks), or relays to them. One binary, no database, no account, no vendor server. MIT license. | [ARCHITECTURE.md](../../ARCHITECTURE.md), [LICENSE](../../LICENSE) |
| Should it be exposed to production traffic? | No. It is a development and test tool. | [Hardening checklist](security.md#hardening-checklist) |
| What data does it hold? | On disk, the configuration: services, rules, responses, group members' names, and the log of who changed them. In memory only, the last 200 requests, what the applications create in the collections of a service, and the calls of the services someone chose to observe or to record. A rule made from what was observed or recorded holds parts of the observed responses, and is then on disk; automatic observation, off unless a user turns it on for a service, saves such rules by itself. | [Data](security.md#data) |
| Does it hold personal data? | User names of the groups, and whatever the test traffic carries: in memory until it is replaced or Mimicway stops, and on disk in the rules made from observed or recorded responses, backups included. Use test data. | [Data](security.md#data) |
| Does it keep secrets? | The usual credential headers, and those you list in `REDACT_HEADERS`, are replaced by `[redacted]` before anything is kept. A secret in a URL, a body or any other header is kept as it came, with the request. One typed in a response, a script or a target address is saved in clear in the configuration file. | `src/server/redaction.rs` |
| Is the data encrypted? | Not by Mimicway: encrypt the disk, and put an ingress with TLS in front. Its outbound HTTPS checks certificates. | [Known limits](security.md#known-limits) |
| Where does it write? | In `DATA_PATH` only. It starts no program and installs nothing. | `scripts/syscall-trace.mjs`, run by the CI on the system calls of its end-to-end tests |
| What does it connect to? | [This list](#outbound-flows): the targets its users give, your identity provider, your Kafka brokers. While automatic observation is on for a service, also the addresses that service names in its responses. `PROXY_ALLOWED_TARGETS` bounds all targets. No telemetry, no update check. | `mimicway report`, on your own instance |
| Who signs in, and with what? | Nobody by default. The binary then listens on this machine only (`127.0.0.1`); the container image and the Kubernetes manifests listen on every interface of the container. Shared: turn on `AUTH_ENABLED`, and people sign in on the page of your identity provider (OpenID Connect), second factor included. | [Authentication](authentication.md) |
| Are the mocked services protected too? | No. `AUTH_ENABLED` protects the interface and the management API. The mocked and relayed services answer whoever reaches the port: they carry the applications' own credentials. Restrict that port by the network. | [What it exposes](security.md#what-it-exposes) |
| Who may do what? | [The table below](#who-may-call-what): members, group admins, super-admins. | `src/server/api/access_tests.rs` calls every route with every role |
| What does it log? | Its own events and errors, on the standard output, without bodies or credentials. Who changed what is in a log of its own, on disk. | [Who changed what](audit-log.md), `src/server/api/audit/tests.rs` calls every route that changes something |
| What if someone floods it? | Requests, bodies, streams, sign-ins and stored data are all capped: [the settings](#settings-and-defaults). | `src/server/limits.rs`, `src/server/rate_limits.rs` |
| Can a script written by a user escape? | It has no file, network or `eval`, and stops at fixed limits of time, memory and operations. | `src/engine/script.rs` |
| How is it updated? | By hand: a new binary or image. Nothing is downloaded by itself. Follow the releases of the repository to be told. | [CHANGELOG.md](../../CHANGELOG.md) |
| How are vulnerabilities handled? | Reported in private, fixed in the latest version, published with the release that fixes them. Best effort, no contract. | [SECURITY.md](../../SECURITY.md) |
| How is a download verified? | Signature, checksum and provenance; the Linux binaries can be rebuilt to the same bytes. | [Verify a download](#verify-a-download-without-network-access), [rebuild it](../../SECURITY.md#rebuilding-a-release) |
| What is it made of? | <!-- crates:start -->153<!-- crates:end --> third-party crates in the default Linux build, under permissive licenses, but for one under MPL-2.0 (`smartstring`), used unmodified; the list is inside the binary. | [Read it](#what-the-binary-says-of-itself), `scripts/crate-budget.mjs`, [deny.toml](../../deny.toml) |
| Do known vulnerabilities apply to it? | The CI fails on any published advisory against a dependency, unless it is listed with its reason: [the list](#advisories-that-do-not-apply). | `.github/workflows/ci.yml`, job `supply-chain` |
| How is it removed? | Stop it, delete the binary and `DATA_PATH`. | |
| Who maintains it? | A small open source project, without a company or an outside audit behind it. | [GOVERNANCE.md](../../GOVERNANCE.md) |

## Outbound flows

What bounds each of them (time, redirects, refusals) is in [the security model](security.md#every-outbound-network-flow).

<!-- flows:start -->
| Flow | Trigger | Destination |
|---|---|---|
| Availability ping | A user clicks "test the target" | `real_target_url` of that service, within `PROXY_ALLOWED_TARGETS` when set |
| Proxy | A request matches a service in proxy mode, or a rule with `action: proxy` | `real_target_url` of that service, never another host, within `PROXY_ALLOWED_TARGETS` when set; with that list unset, through the HTTP proxy that `HTTP_PROXY`, `HTTPS_PROXY` or `ALL_PROXY` names, if the operator sets one |
| Comparison | Someone who may see a mocked service clicks "Compare with the real service" | `real_target_url` of that service, as for the proxy |
| Callbacks | A mocked rule that has [callbacks](callbacks.md) has answered | The address written in the rule, or given by the request it answered, within `PROXY_ALLOWED_TARGETS` when set; with that list unset, anywhere but link-local and cloud metadata addresses, and, for an address the request gives, but loopback ones while Mimicway listens beyond its machine; never through an HTTP proxy |
| Target lookup | Saving a new or changed proxy target while `PROXY_ALLOWED_TARGETS` is set; in automatic observation, a response that names an address no service reaches, before a service is created in front of it | The system's DNS resolver, for the target's name |
| Identity provider | `AUTH_ENABLED=true` only | `OIDC_ISSUER` and the addresses that its discovery document names, over HTTPS; or `KEYCLOAK_URL`, never another host; through the HTTP proxy that `HTTP_PROXY`, `HTTPS_PROXY` or `ALL_PROXY` names, if the operator sets one |
| Kafka | Built with `--features messaging-kafka` **and** `KAFKA_ENABLED=true` | `KAFKA_BROKERS`, and the brokers their cluster names |
<!-- flows:end -->

## Who may call what

Lists (`GET /api/services`, `/api/config`, `/api/logs`…) only show what the caller may access. Without authentication, everyone who reaches Mimicway is a super-admin. Calls to `/api/services/{name}` are for the services outside any group. Some calls ask for more depending on what they carry; [REVIEWING.md](../../REVIEWING.md#authorization-matrix) says when.

<!-- access:start -->
| Who may, with authentication on | Calls |
|---|---|
| Anyone, without a token | `POST /api/auth/finish`<br>`POST /api/auth/login`<br>`POST /api/auth/start`<br>`GET /api/auth/status`<br>`POST /api/auth/validate`<br>`GET /api/health` |
| Any signed-in user | `POST /api/auth/logout`<br>`GET /api/auth/me`<br>`GET /api/config`<br>`POST /api/config/compare`<br>`GET /api/config/source`<br>`POST /api/files`<br>`GET /api/files/{sha256}`<br>`GET, POST /api/groups`<br>`POST /api/import/openapi`<br>`POST /api/import/wsdl`<br>`DELETE, GET /api/logs`<br>`GET /api/messaging/status`<br>`GET /api/observation/status`<br>`POST /api/rule-conflicts`<br>`POST /api/rule-explanation`<br>`POST /api/rule-test`<br>`POST /api/runtime/reset`<br>`POST /api/script/validate`<br>`GET /api/services`<br>`GET /api/situations`<br>`POST /api/verify`<br>`GET /api/version` |
| Members and admins of the group, super-admins | `GET, PUT /api/groups/{group}/services/{name}`<br>`GET /api/groups/{group}/services/{name}/collections`<br>`POST /api/groups/{group}/services/{name}/collections/reset`<br>`POST /api/groups/{group}/services/{name}/drift`<br>`GET /api/groups/{group}/services/{name}/hits`<br>`GET /api/groups/{group}/services/{name}/linked-backends`<br>`DELETE, POST /api/groups/{group}/services/{name}/observe`<br>`GET /api/groups/{group}/services/{name}/observed-calls`<br>`GET /api/groups/{group}/services/{name}/observed-calls/{id}`<br>`POST /api/groups/{group}/services/{name}/ping`<br>`DELETE, GET, POST /api/groups/{group}/services/{name}/recording`<br>`PUT /api/groups/{group}/services/{name}/recording/fields`<br>`POST /api/groups/{group}/services/{name}/recording/save`<br>`PUT /api/groups/{group}/services/{name}/rules/reorder`<br>`GET, PUT /api/groups/{group}/services/{name}/state`<br>`GET /api/groups/{group}/services/{name}/suggestions`<br>`PUT /api/groups/{group}/services/{name}/toggle`<br>`GET /api/groups/{name}`<br>`PUT /api/groups/{name}/situation` |
| Admins of the group, super-admins | `POST /api/groups/{group}/services/{name}/observe/undo`<br>`DELETE, PUT /api/groups/{name}`<br>`PUT /api/groups/{name}/members`<br>`PUT /api/groups/{name}/situations`<br>`PUT /api/groups/{name}/tables`<br>`POST /api/services` in a group |
| Super-admins | `GET /api/audit`<br>`GET /api/audit/export`<br>`PUT /api/config`<br>`GET /api/config/backups`<br>`POST /api/config/reload`<br>`DELETE /api/config/reset`<br>`POST /api/config/restore/{filename}`<br>`DELETE /api/groups/{group}/services/{name}`<br>`GET /api/messaging/logs`<br>`POST /api/messaging/simulate`<br>`POST /api/services`<br>`DELETE, GET, PUT /api/services/{name}`<br>`GET /api/services/{name}/collections`<br>`POST /api/services/{name}/collections/reset`<br>`POST /api/services/{name}/drift`<br>`GET /api/services/{name}/hits`<br>`GET /api/services/{name}/linked-backends`<br>`DELETE, POST /api/services/{name}/observe`<br>`POST /api/services/{name}/observe/undo`<br>`GET /api/services/{name}/observed-calls`<br>`GET /api/services/{name}/observed-calls/{id}`<br>`POST /api/services/{name}/ping`<br>`DELETE, GET, POST /api/services/{name}/recording`<br>`PUT /api/services/{name}/recording/fields`<br>`POST /api/services/{name}/recording/save`<br>`PUT /api/services/{name}/rules/reorder`<br>`GET, PUT /api/services/{name}/state`<br>`GET /api/services/{name}/suggestions`<br>`PUT /api/services/{name}/toggle`<br>`GET, POST /api/tcp/services`<br>`DELETE, PUT /api/tcp/services/{name}`<br>`GET /api/tcp/status`<br>`GET, POST /api/tokens`<br>`DELETE /api/tokens/{name}` |
<!-- access:end -->

A script signs in with an [API token](authentication.md#api-tokens) instead of a person's. What each scope may do, compared with the table above:

<!-- tokens:start -->
| Scope | It may do |
|---|---|
| `read` | What a member of its groups may read, by `GET`, and by `POST /api/auth/logout`, `POST /api/config/compare`, `POST /api/import/openapi`, `POST /api/import/wsdl`, `POST /api/rule-conflicts`, `POST /api/rule-explanation`, `POST /api/rule-test`, `POST /api/script/validate`, `POST /api/verify` |
| `write` | What an admin of its groups may do, but `DELETE /api/groups/{name}`, `POST /api/groups`, `PUT /api/groups/{name}/members`, `PUT /api/groups/{name}` |
| `admin` | What a super-admin may do, but `DELETE /api/tokens/{name}`, `GET /api/tokens`, `POST /api/tokens` |
<!-- tokens:end -->

## Settings and defaults

Every environment variable read, with its value when unset; `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and `NO_PROXY` are read too, for the outbound calls. What each one does is in [the README](../../README.md#configuration).

<!-- settings:start -->
| Variable | Default |
|---|---|
| `PORT` | `7342` |
| `BIND_ADDRESS` | `127.0.0.1` |
| `ALLOWED_HOSTS` | *(empty)* |
| `DATA_PATH` | `./data` |
| `MOCKS_DIR` | *(empty)* |
| `DISPOSABLE_DATA` | `false` |
| `STATIC_DIR` | *(the UI embedded in the binary)* |
| `RUST_LOG` | `mimicway=info` |
| `BACKUP_MAX_COUNT` | `5` |
| `BACKUP_MIN_INTERVAL_SECS` | `60` |
| `MAX_CONFIG_BYTES` | `2097152` |
| `MAX_SERVICES_PER_GROUP` | `100` |
| `MAX_RULES_PER_GROUP` | `1000` |
| `MAX_GROUPS_PER_USER` | `20` |
| `PROTECTED_BACKUP_MAX_COUNT` | `10` |
| `MAX_FILES_BYTES` | `20971520` |
| `AUDIT_MAX_BYTES` | `4194304` |
| `API_BASE_URL` | *(empty)* |
| `CORS_ALLOWED_ORIGINS` | *(empty)* |
| `MAX_REQUESTS_IN_FLIGHT` | `1024` |
| `MAX_OPEN_STREAMS` | `256` |
| `MAX_BUFFERED_BODY_SIZE` | `50331648` |
| `LOGIN_FAILURES_PER_MINUTE` | `10` |
| `API_WRITES_PER_MINUTE` | `1200` |
| `TRUSTED_PROXIES` | *(empty)* |
| `PROXY_ALLOWED_TARGETS` | *(unset)* |
| `PROXY_READ_TIMEOUT_SECS` | `120` |
| `REDACT_HEADERS` | *(empty)* |
| `REQUEST_LOG_MAX_BODY_SIZE` | `16384` |
| `REQUEST_LOG_MAX_ENTRIES` | `200` |
| `TRAFFIC_OBSERVATION_MAX_BODY_SIZE` | `16384` |
| `TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE` | `10485760` |
| `TRAFFIC_OBSERVATION_MAX_FAILED_CALLS` | `100` |
| `TRAFFIC_OBSERVATION_MAX_KEYS` | `200` |
| `TRAFFIC_OBSERVATION_SAMPLES_PER_KEY` | `8` |
| `TRAFFIC_OBSERVATION_MIN_SAMPLES` | `3` |
| `AUTH_ENABLED` | `false` |
| `OIDC_ISSUER` | *(empty)* |
| `OIDC_CLIENT_ID` | *(empty)* |
| `OIDC_CLIENT_SECRET` | *(empty)* |
| `OIDC_REDIRECT_URI` | *(empty)* |
| `OIDC_SCOPES` | `openid profile` |
| `OIDC_USERNAME_CLAIM` | `preferred_username` |
| `OIDC_GROUPS_CLAIM` | `groups` |
| `OIDC_SIGN_IN_GROUPS` | *(empty)* |
| `OIDC_ADMIN_GROUPS` | *(empty)* |
| `OIDC_CA_FILE` | *(empty)* |
| `OIDC_FORMER_ISSUER` | *(empty)* |
| `KEYCLOAK_URL` | *(empty)* |
| `KEYCLOAK_REALM` | *(empty)* |
| `KEYCLOAK_CLIENT_ID` | *(empty)* |
| `KEYCLOAK_ISSUER` | *(realm URL)* |
| `SUPER_ADMINS` | *(empty)* |
| `SHOW_RESET_BUTTON` | `false` |
| `KAFKA_ENABLED` | `false` |
| `KAFKA_BROKERS` | *(empty)* |
| `KAFKA_CONSUMER_GROUP` | `mimicway` |
| `KAFKA_LISTEN_TOPIC` | *(empty)* |
| `KAFKA_REPLY_TOPIC` | *(empty)* |
| `MESSAGE_LOG_TTL_MS` | `86400000` |
| `MESSAGE_LOG_MAX_BODY_SIZE` | `16384` |
| `TCP_MOCK_MAX_MESSAGE_SIZE` | `16384` |
<!-- settings:end -->

## Verify a download without network access

On a machine with network access, with [cosign](https://github.com/sigstore/cosign), fetch the release and the public keys of Sigstore, then carry the directory over:

<!-- connected:start -->

```bash
base=https://github.com/Eoth/mimicway/releases/download/v0.6.0
for file in mimicway-0.6.0-x86_64-unknown-linux-musl.tar.gz SHA256SUMS SHA256SUMS.sigstore.json; do
  curl --fail --silent --show-error --location --remote-name "$base/$file"
done
cosign initialize
cp ~/.sigstore/root/tuf-repo-cdn.sigstore.dev/targets/trusted_root.json .
```

<!-- connected:end -->

On the isolated machine, in that directory: the signature of the checksums, which only the release workflow of this repository can make, then the archive's checksum. There is nothing to install: the archive holds one program, which runs from where it is.

<!-- isolated:start -->

```bash
cosign verify-blob SHA256SUMS --bundle SHA256SUMS.sigstore.json --trusted-root trusted_root.json \
  --certificate-identity https://github.com/Eoth/mimicway/.github/workflows/release.yml@refs/tags/v0.6.0 \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
sha256sum --ignore-missing --check SHA256SUMS
tar -xzf mimicway-0.6.0-x86_64-unknown-linux-musl.tar.gz --strip-components=1
```

<!-- isolated:end -->

## What the binary says of itself

From version 0.6.0 on, on any machine, without network access. `report` starts nothing: it prints the version, the commit, where this environment would make Mimicway listen, write and connect, and the limits in force.

<!-- binary:start -->

```bash
./mimicway report
```

The dependencies are embedded in the binary, in the format of [cargo-auditable](https://github.com/rust-secure-code/cargo-auditable), which vulnerability scanners read. The list misses no crate, and names a few that were considered but not compiled in. Without a scanner, on Linux:

```bash
objcopy --dump-section .dep-v0=dependencies.z mimicway /dev/null
python3 -c 'import json, zlib
for crate in json.loads(zlib.decompress(open("dependencies.z", "rb").read()))["packages"]:
    print(crate["name"], crate["version"], crate.get("kind", "runtime"))'
```

<!-- binary:end -->

## Advisories that do not apply

An advisory listed here is published against a dependency, but Mimicway is not affected. When there is one, each release carries the same list as an OpenVEX file (`mimicway-<version>.openvex.json`).

<!-- advisories:start -->
None today.
<!-- advisories:end -->
