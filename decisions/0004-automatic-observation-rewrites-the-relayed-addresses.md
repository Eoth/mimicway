# 4. Automatic observation: the one relay that changes a response

Accepted, 2026-11-28.

## Context

Observation (`src/server/observation.rs`) captures what a service in proxy mode relays, to suggest rules. It never changed the relayed traffic, and the relay judge (`src/engine/proxy/judge.rs`) proves it: every relay answers what the backend answers when called directly. Following a chain of services, a directory that answers with the addresses of other services, still takes a round of clicks at each step. Worse, the services behind a directory see no traffic until the directory is mocked: the application gets the real addresses and calls them past Mimicway, so the chain cannot be observed in one run of the application.

U39 asks for an automatic mode in which Mimicway puts itself in front of the next step while the directory is still the real one. That means changing the response of a relay, which nothing did so far, in a response written by a backend that may be hostile. This decision says when it happens, what is held in memory for it and within which bounds, which addresses change, what automatic mode does with a rule that repeats a name inside an address, what one observation may create, and how all of it is undone.

## Options

For the relayed response:

1. **Rewrite nothing; automatic mode only creates services and saves rules.** The application keeps calling the real addresses until the directory is mocked: the chain still cannot be observed in one run, the reason for U39.
2. **Rewrite every address of an origin that a service reaches, to that service.** A service whose target is `http://soap.internal/ws/Orders` does not reach `http://soap.internal/ws/Stock`: the application would be sent to a Mimicway address that relays somewhere else than the address the backend wrote.
3. **Rewrite only the addresses a service of Mimicway reaches as written**, the judgement the suggested rules already use (`links::Covers::find`), only in a response that observation already holds in memory, within its bounds; anything else is relayed as it came.

For a rule that answers any name by repeating it inside an address (an "echo" rule: one rule for every name of a directory), whose address only a service in front of the whole origin, or of the part of the path the names share, can reach:

- **a.** Create a service in front of the origin, or of the shared part of the path, so that the echo rule's addresses are reached.
- **b.** Create nothing for it: save, instead of the echo rule, the rules that answer each value seen, whose addresses the services created per address reach.

## Decision

Option 3 for the relayed response, option b for an echo rule.

### Two modes

| | Manual (the default) | Automatic |
|---|---|---|
| Turned on by | anyone who may see the service, as before | someone who may create a service in the service's group (the check of `POST /api/services`); it returns to manual mode as soon as a change of the configuration takes that right from them |
| Relayed responses | unchanged, byte for byte (the relay judge) | the addresses a service of Mimicway reaches as written are replaced by that service's address (below) |
| Services created | none without a click | one in front of each address the responses name that no service reaches (second part of U39) |
| Rules saved | none without a click | the suggested rules of each service it observes, as soon as they are explained (second part of U39) |
| Said by | the observation panel | the observation panel and `GET /api/observation/status` (`mode`) |

The mode belongs to the observation: in memory like the rest of it, never in the configuration. Switching from one mode to the other keeps what was observed. Turning observation off, or anything that stops it (`ObservationState::follow`: the service renamed, moved or deleted, the configuration replaced), ends either mode. Through the API, `POST …/observe` with `{"mode": "automatic"}` turns automatic mode on; no body, or `{"mode": "manual"}`, is manual mode.

### What the relay changes in automatic mode

Only the responses relayed by a service observed in automatic mode change. A service in proxy mode that is not observed, a service observed in manual mode, a rule whose action is `proxy`, and a WSDL request let through by a mocked service are relayed as before.

**The addresses replaced.** An address is an absolute `http` or `https` address of at most 2,048 bytes (`MAX_RELAY_ADDRESS_LEN`; a longer one is skipped unread), found as for the suggested rules (`links::find_addresses`): in the body, and in the `Location`, `Content-Location` and `Link` headers, XML namespace and schema addresses left out. It is replaced when a service of the configuration of that moment reaches it as written (`links::Covers::find`):

- the service is in proxy mode, so that it relays every call to its target: a mocked service answers by its rules, not with what the address answers;
- it belongs to the observed service's group, whose admin turned the mode on: a service of another group is someone else's, and its address in Mimicway is not theirs to hand out;
- its target is read as the relay reads it: no query, fragment, user name or password in it, no space around it (the relay appends the rest of a call to the target as written);
- the address has the same scheme, host and port as the target, the target's path as its start on a segment boundary, no user name or password, and no `.` or `..` segment (a client resolves them before sending, and would resolve Mimicway's address the same way, outside the service);
- its place in Mimicway is not one of Mimicway's own routes (a group code that starts with `api`), and the interception routes it to that very service.

Any other address stays as the backend wrote it.

**What replaces it.** Mimicway's address as the caller reached it, then the service's path in Mimicway (`/{group code}/{name}`, or `/{name}`), then the rest of the address exactly as written. Mimicway's address is `{proto}://{host}`: `host` is the request's `Host` as the URL parser writes it, an authority alone (no path, no user name, 255 bytes at most) whose host is an IP address or a name of letters, digits, `.`, `-` and `_` (the URL parser keeps in a name characters such as `"`, `'` or `,`, which would end a JSON string or an XML attribute where the address is written); `proto` is `https` when `X-Forwarded-Proto` says `https`, `http` otherwise. Without such a `Host`, nothing is replaced. The only text the relay writes that the backend did not send is that address and the service's path; a service whose path holds anything other than letters, digits, `-`, `_` and `/` (a configuration file edited by hand past validation) has its addresses left as written.

**When the body is rewritten.** Only when all of these hold:

| Condition | Why |
|---|---|
| The response was captured for observation: its `Content-Length` is known and within `TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE` | nothing is buffered that observation does not already buffer; a body of unknown size is streamed |
| No `Content-Encoding`, or `identity` | the relay does not decompress |
| A text media type: `text/*`, XML (`*/xml`, `*/*+xml`), JSON (`*/json`, `*/*+json`), or none | an address-shaped run of bytes in an image or an archive is not an address |
| UTF-8 throughout | the address is found in text; another encoding is relayed as it came |
| The whole representation: not a `206`, no `Content-Range` | a part cannot be rewritten without the rest |
| No integrity header on the body (`Content-MD5`, `Digest`, `Content-Digest`, `Repr-Digest`) and no XML signature (the namespace `http://www.w3.org/2000/09/xmldsig#`) | a replaced address would break them |
| At most 1,000 addresses found in the response, the address headers counted first (`MAX_RELAY_ADDRESSES`) | bounds the search among the services |
| The rewritten body no larger than `TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE` | bounds the copy |

Otherwise the body goes as it came, and the address headers are still rewritten, so that a redirect comes back through Mimicway; address headers that hold more than 1,000 addresses are all left as they came, and so is the body. A rewritten body gets the `Content-Length` of its new length. A response in which an address was replaced, in a header or in the body, gets `Cache-Control: no-store` and loses its `ETag` and `Last-Modified`: no cache keeps Mimicway's addresses once automatic mode stops, and no validator lets the backend confirm a copy it never sent, or join its own bytes to it (`If-Range`). Every other header is relayed as the backend sent it. A response in which nothing is replaced is relayed exactly as in manual mode, `Content-Length` included.

**What observation keeps.** The backend's own response, never the rewritten one: suggestions and the list of backends named read what the backend said. The call kept says how many addresses were replaced, and why the body was left as it came when it was.

### What is held in memory, and its bounds

- The body rewritten is the one observation captures already (at most `TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE`, 10 MiB by default), and the rewritten copy is no larger. The capture shares the relayed body instead of copying it, so a relay holds at most twice the bound, as it did before this decision, plus the addresses read: 1,000 at most, of 2,048 bytes each before parsing. A rewritten address header grows by Mimicway's address and a service's path for each address replaced.
- The work is one pass over the body, then, for each address found (1,000 at most), a search among the services: the address is decoded once, then compared with each service's path, already decoded. It runs on a thread for blocking work, never on a worker that serves requests. The scale test holds its growth with the number of addresses, their length and the number of services (families `relay-addresses`, `relay-address-length` and `relay-services`).
- The services read are those of the configuration at the moment the backend answered. The mode is read when the relay starts, with the observation's generation: a relay that started in automatic mode ends as it started.

### A rule that repeats a name inside an address (option b)

Automatic mode never saves a rule whose response writes an address that no service reaches as written. An echo rule writes the start of an address followed by the name it repeats, which only a service in front of the origin, or of the part of the path the names share, reaches; for such a rule, automatic mode saves the rules that answer each value seen instead (the conditional rules suggested without the echo), whose addresses the services per address reach. It creates no service in front of a whole origin by itself, for three reasons:

- What automatic mode puts Mimicway in front of stays the addresses the traffic named. A service in front of an origin relays any path of that host, more than anything observed.
- Two services that reach the same addresses split the observed calls between them, and neither suggests rules from all the calls of an operation.
- The finished U39 promises one service per address.

When a user creates a service in front of the origin (one click: "one service for the origin" in the creation in one go), the echo rule's addresses are reached. The next automatic save then replaces the per-value rules it wrote with the echo rule, since it knows more; it never replaces a rule the user changed. The panel says when a directory answers any name while only the names seen are mocked.

### Bounds on what one observation creates (second part of U39)

- **Services**: 30 for one automatic observation, counting the services it created and those they created in turn, since they are observed in automatic mode too. A service is created only for an address that no service reaches, through the checks of `POST /api/services` (the name, a name taken, `PROXY_ALLOWED_TARGETS`, the configuration's caps).
- **Rules**: 100 written by automatic mode for one service.
- **Reached**: nothing more is created; rewriting and observation go on; the panel and `GET /api/observation/status` say which bound was reached.
- **Rights**: each creation checks again, against the configuration of that moment, the rights of the user who turned automatic mode on. Already in the first part, any change of the configuration that takes from them the right to create a service in the group returns the observation to manual mode (`ObservationState::follow`).

### What automatic mode creates and saves (second part of U39, 2026-12-02)

The code is `src/server/automatic.rs`; what follows is what it holds to, beyond the bounds above.

**When a service is created.** In the relay, before the response is rewritten: the services created for a response are those the rewriting then reads, so that the application calls the next step through Mimicway in the same run (the services read are those of the configuration once this response's services are created, not at the moment the backend answered). A service is created for each address read where the rewriting reads them (the address headers, then the body when it may be rewritten, within the same bounds) that is not Mimicway's own, that no service of the configuration reaches (any service, mocked or in proxy mode, of any group: someone already stands in front of it), and that names a path: its target is the address without its query or fragment, as written (the creation in one go's per-address drafts); an address of a whole origin gets none. Its name is the last segment of that path, free in the group (`links::free_service_name`). Never, whatever `PROXY_ALLOWED_TARGETS` says, in front of Mimicway itself (a loopback or unspecified host, `localhost` included, on the port it listens on or on the port the caller reached it at: such a service would relay to itself, call after call), of a link-local or unspecified address or a cloud metadata endpoint (the ranges decision 3 admits only by an entry of their own), nor, while Mimicway listens beyond its machine (`BIND_ADDRESS` not a loopback address), of any loopback address: the application that got it runs elsewhere, and the address names the application's machine, not Mimicway's. A name is also looked up, and refused when one of its addresses is one of those (a public name can resolve to `127.0.0.1` or to a metadata endpoint), or when it gives no address within 5 s (`unresolved`: Mimicway could not relay to it, and the application keeps calling it directly), unless the relay goes through the HTTP proxy the environment names, which resolves names itself; the addresses of all the candidates of a response are looked up at once, so that the response waits for one lookup at most (5 s), and an address that another relay of the same observation is judging is left to it (the response waits for its end, then is rewritten with what it created): relays at once look each name up once, and never more names than the bound leaves room for. This holds when the service is created: what a name resolves to later (a backend that changes its records) is judged at each connection by `PROXY_ALLOWED_TARGETS` only, which a deployment where the backends or the callers are not trusted sets. Once created, a service is reached by whoever reaches the service port, like any proxy service. Mimicway's own address on another network than loopback (a container's bridge address, a Kubernetes service name) is not recognised as Mimicway: a service in front of it relays to Mimicway, a loop that only `PROXY_ALLOWED_TARGETS` or an egress policy stops today (ticket E81). Under the store's lock, before it is added: the observation is still in automatic mode with the generation the relay started with, its owner may still create a service in the group, the bound is not reached, and no service reaches the address by now (two relays at once create one service). It is observed in automatic mode at once, with the same owner, as part of the same observation.

**What counts against the bound.** Every service of the observation's group whose mark names the observation, changed since or not: switching modes, or turning automatic mode off and on, does not give the bound back; removing a created service does, and so does renaming the service automatic mode was turned on for, which starts another observation. Only automatic mode writes a mark: `POST /api/services` stores none, and `PUT` keeps only the marks the stored service already held, its own and its rules' (`automatic::keep_written_marks`), since a mark lets an undo delete what it marks, which only a super-admin may do otherwise; a super-admin replacing the whole configuration (import, restore) writes what the file holds. A mark in another group than the observation's neither counts nor is undone. The interface keeps the mark of a service or a rule it edits, so that the fingerprint tells the change, and sends none on a copy. An address for which no service could be created (outside `PROXY_ALLOWED_TARGETS`, the service form would refuse its name, a cap of the configuration) is remembered with its reason, 100 per observation, and not tried again while it observes; past 100, nothing more is tried. The status says the reason (`target`, `invalid`, `configuration`, `local`, `unresolved`), never how a name resolved: anyone who may see the service reads the status.

**One observation, down the chain.** The services an observation created belong to it (`root` in the status): switching the service a user turned automatic mode on to manual mode, or stopping its observation, returns every service of that observation to manual mode; nothing more is created anywhere along the chain.

**When rules are saved.** After each call an automatic observation keeps, on that event, never on a timer: one save at a time for the whole server, each service waiting once however many calls came meanwhile. The rules are the suggestions as the panel shows them (`links::redirect_suggestions` towards any service of the configuration, as a click would accept them). A rule is never saved when its response still writes an absolute address other than Mimicway's own where the rewriting reads them (its literal texts, its address headers, the texts its script writes): an address no service reaches. For an echo rule that does, the suggestions computed without echo rules give the rules per value seen.

**Which rules are replaced.** A rule answers at a place: its method, its sub-path, and the SOAP operation it names. A place where a user wrote a rule, or changed one automatic mode wrote, is the user's: automatic mode adds nothing there and removes nothing, the rules it wrote there before included. Elsewhere, a rule automatic mode wrote and nobody changed stays where it is while the suggestions still say the same rule (its name aside), and goes when they no longer do; the new ones come after every other rule, named after their route (`GET /lookup`, then `GET /lookup (2)`…). The bound of 100 counts every rule of the service that carries a mark, changed since or not. Nothing is written when nothing changes, so a run that brings nothing new writes no backup.

**The fingerprint.** SHA-256 of the JSON of what was written, keys in order, the mark aside; for a service, its rules (each has its own mark) and its mock mode aside: switching the chain between mock and proxy, one click, is not a change of what automatic mode wrote. The texts it covers come from a backend, possibly hostile: a digest it cannot collide with keeps a rule a user changed from passing for one automatic mode wrote. A service or a rule that differs from its fingerprint was changed by a user.

**Undoing it** (`POST …/observe/undo`, on the service automatic mode was turned on for, with the right to create a service in its group): the observation goes to manual mode first, so that no relay still running creates or saves anything after; then each service it created that is still as written and holds no rule but rules it wrote, unchanged, is removed, and so is, from every other service, each rule it wrote, unchanged. What a user changed stays, its mark with it; the answer lists what was removed and what was kept. The service automatic mode was turned on for need not exist any more: the marks of what its observation created still name it. The panel offers the undo while the configuration holds such a mark, in any mode, and on each service an observation created.

**What the status says** (`GET /api/observation/status`, `automatic`, for a service observed in automatic mode): the observation it belongs to, the services that observation created and its bound, whether the bound left an address without a service, the addresses left without one with their reason, the rules of this service written by automatic mode and their bound, whether that bound left a rule out, the routes mocked per value seen, how many suggested rules were not saved for an address no service reaches, and whether the last save was refused by a cap.

### Undoing it

- **Stopping**: switching to manual mode, or stopping observation, takes effect at the next relay: its response is unchanged and nothing more is created. No cache kept a rewritten response. The addresses an application already received point to services of Mimicway that relay to the very addresses the backend wrote: they keep working while those services exist.
- **What was created** (second part of U39): each service and rule written by automatic mode carries a mark in the configuration with the fingerprint of what it wrote. One action removes those still as written; a change by a user takes a service or a rule out of the mark's reach. The backups taken before each change of the configuration hold it as it was before the first automatic write, while `BACKUP_MAX_COUNT` keeps them.
- **The code**: the rewriting is one function (`links::relay`) called from one place (`intercept.rs`, the observed relay); removing that call gives back the relay of version 0.5.2, and the configuration loses nothing.

## Consequences

- The relay judge holds, unchanged, in manual mode and for a proxy that is not observed; it also holds in automatic mode for every response in which no address is replaced: addresses no service reaches and in front of which automatic mode creates none, or creates none because `PROXY_ALLOWED_TARGETS` refuses it.
- The [security model](../docs/en/security.md) says that a relay in automatic mode changes what it relays, and what; and that automatic mode creates services in front of addresses a backend named, to which Mimicway then connects when the application calls them through it (the application would have called them itself), within `PROXY_ALLOWED_TARGETS`.
- The configuration file holds what automatic mode wrote: 30 services and 100 rules per service at most for one observation, within the configuration's caps.
- A relayed response that held the real address of the next service now holds Mimicway's: an application that keeps addresses (a cache, a configuration it writes) keeps Mimicway's after automatic mode stops.
- Not seen: a body compressed, of unknown size, in parts (`multipart/related`, SOAP with attachments, MTOM), or in another encoding than UTF-8 (XML in UTF-16); JSON that escapes its slashes (`http:\/\/`); an address written relative to the response (`/ws/Orders`, which the application resolves against an address of Mimicway already); an address inside an encoded value (base64, a token): all relayed as they came. A reverse proxy in front of Mimicway that adds a path prefix or changes `Host`: the address written is the one Mimicway saw. A signature other than those named above (a signature over the whole body sent in a header of another name, a signed archive): the rewriting breaks it. A `HEAD` response keeps the `Content-Length` of the backend's body, not of the body a `GET` would get rewritten.
- The call kept does not say that an address was left for its length (more than 2,048 bytes, a sign-in redirect for instance): its address in the response shows it. A response cached by the application before automatic mode, then confirmed by the backend (`304`), keeps the real addresses until it expires.
- Accepted: a backend that splits an address with an escape, a character reference or markup (`http://h\u002e…`, `http://h<!-- -->/…`), which its consumer joins back, can make the address Mimicway writes lead elsewhere in Mimicway once decoded. Such a backend could already write Mimicway's address itself: every relayed request tells it in `X-Forwarded-Host`. The rewriting gives it no address it could not write.

## What would make this decision wrong

- A rewritten address that does not bring the request, through Mimicway, to the very address the backend wrote, or an address left as written that a service reaches: the judge of the rewriting, which asks a real backend through the real router, turns red (`src/server/suggestion/links/relay/tests.rs`).
- An application that the rewritten address does not bring back (it checks addresses against a list, or a signature this decision does not know): the call kept shows addresses replaced and no call to the service follows.
- A directory whose names are not a finite set within a run (one per customer): the per-value rules mock only the names seen. The signal is a directory whose suggestion is an echo while automatic mode saved per-value rules; the panel says it, and the end-to-end test of the second part checks the sentence.
