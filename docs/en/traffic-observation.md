[Français](../fr/traffic-observation.md)

# Traffic observation and rule suggestions

For a service in **pure proxy** mode (not mocked at all yet), Mimicway can watch the traffic really exchanged with the real backend and **suggest mock rules** from what it saw, instead of having you write them all by hand. Nothing starts by itself: you turn it on explicitly, service by service.

![The "Rule suggestions from real traffic" panel, observation off](screenshots/observation-panel-off.png)

## Turning observation on

On the page of a service **in proxy mode** (`is_mocked` off), the "Rule suggestions from real traffic" panel offers **"Observe this service"**. Once clicked, Mimicway captures (within bounds, see "Limits" below) the request and the response of each call relayed to the real backend, as long as observation stays on.

![The panel with observation on and a "Stop observing" button](screenshots/observation-panel-on.png)

Observation runs in one of two modes. In **manual** mode, the one the panel turns on, this changes **nothing** in how the proxy behaves (the request is still relayed as it is): it only adds a capture on the side, which you can turn off at any time. **Automatic** mode, turned on through the API for now, also sends the application through Mimicway (see "Sending the application through Mimicway" below).

## The trap Mimicway avoids

Two calls to the same endpoint (same method, same path) can legitimately get different answers: a parameter, a header or an identifier that changes also changes the real backend's answer. A rule generated naively from the **first** call seen would silently break every other case.

Mimicway therefore waits until it has seen **several calls** to a route (see the next section) before suggesting anything, then:

- When every observed response is the same, it suggests a rule **without conditions**.
- When the responses vary and a path parameter, a query parameter, a field of the body or a header **predicts** which response comes back (each of its values always gets the same response), it suggests **one rule per response**, with its condition. A response reached by several values, such as a directory giving the same address for two names, gets one rule that accepts any of them ("any of" conditions).
- When the responses vary **and no field explains it reliably**, it suggests no rule. A message reports the variance, rather than a rule that would silently break some calls.

When several fields would explain the responses, Mimicway keeps the one with the **fewest different values**: the name that decides wins over an identifier that changes at every call. Repetition is the evidence: a field explains the responses only when **each of its values was seen at least twice**, always with the same response; a value seen once fits any sample, as an identifier unique to each call (a message identifier in a SOAP header) would. One exception keeps the suggestions of earlier versions: a path parameter, a query parameter or a field at the top of a JSON object may explain the responses with values seen once when each response has its own value.

A call answered with a **server error** (a `5xx` status) that no field explains is set aside: Mimicway suggests the rules for the other calls, if there are still enough of them and more of them than of errors, and the suggestion says how many calls were left out and with which status. Five identical answers and one `500` give one rule for the five; three answers and fifty `503` give none, since errors are what that route mostly does.

![Suggestions: two conditional rules derived from observed traffic](screenshots/observation-suggestions.png)

## Paths grouped into routes

Calls that differ only by an identifier, such as `/orders/1` and `/orders/2`, are one route for Mimicway: it groups them under a pattern, `/orders/{id}`, and suggests rules for the pattern, which match every such path. A part of the path becomes a parameter in two cases:

- It looks like an identifier: a number or a date, a UUID, a hexadecimal hash, a long code mixing letters and digits. One call is enough, since a rule written for a single identifier rarely outlives the session it was observed in.
- At least two different words at the same place are answered with documents of the same structure (same status and media type, same JSON keys or same XML elements), as a service directory answers for each service it knows: `/directory/restOrders` and `/directory/restStock` become `/directory/{name}`. Words answered with documents of different structures, such as `/orders` and `/customers`, stay two routes, and so do words answered in plain text.

The minimum number of calls applies to the route, not to each path: three calls to three different orders are enough. Each suggestion names its pattern and a few of the paths it groups.

The pattern's parameters are the first fields Mimicway tries to explain the responses with. When each order gets its own answer, it suggests one rule per order, with a condition on `{id}`. When the responses differ **only** by the value that tells them apart, because the backend repeats it (a directory answering `http://backend/ws/restOrders` for `restOrders`), it suggests a **single** rule whose response repeats that value through an expression such as `{{path.name}}`, so that it also answers the values it never saw. The text around the expression is the observed response as it was; the expression is the only template in it.

![A single suggested rule for every name of a directory, its response repeating the name](screenshots/observation-route-suggestion.png)

Calls at the root of the service, with or without a final slash, are one route written `/`, whose rules answer the root alone.

A literal path next to a pattern, such as `/users/me` next to `/users/{id}`, is suggested first: rules apply in their order, and the more specific one must come first.

## SOAP operations and fields of the body

Every operation of a SOAP service is a `POST` to the same address: what tells two calls apart is the element the `Body` of the envelope holds. When every call of a route names **one** operation, Mimicway suggests rules **per operation**: each suggestion names its operation, and each of its rules carries the condition `Envelope/Body/<operation>` exists, in the syntax of XPath conditions (namespace prefixes are ignored), so that it never answers another operation. A route where one call names no operation, or several, is not split. Observation keeps the calls of each operation apart, as it does for each path: one busy operation never pushes the calls of the others out.

Inside an operation, and for any body, the fields of the body are tried like the other fields of the request:

- in an XML body, the text of each element that holds no other element, read at the first element of its path, as an XPath condition reads it (`Envelope/Body/getStatus/ref`); a CDATA section is read as text;
- in a JSON body, each string, number or boolean at any depth, as a JSON pointer (`/order/shipping/kind`).

A rule suggested from such a field matches the calls it was drawn from: the field is read as the condition written from it reads the request. Reading a body is bounded: the first 64 fields of a body, 16 levels deep at most, a path of 256 bytes and a value of 256 bytes at most; anything beyond gives no field. A request body cut at the size limit of observation (`TRAFFIC_OBSERVATION_MAX_BODY_SIZE`) gives no field and no operation, and the suggestion says how many bodies were cut: raise that setting when a field you expect is never used. A request body in another encoding than UTF-8 (a SOAP envelope declared `ISO-8859-1`, say) gives no field and no operation either, and the suggestion counts those bodies: the conditions of a rule read the bytes the mock receives, and an XPath condition reads only UTF-8.

## Responses that repeat the request

Many operations answer with what they were asked: the reference of the request, its dates, each line of a list. One rule per value seen would answer a request never seen with the values of another one. When the responses of a route (or of an operation) differ **only** where they repeat values of their own request, Mimicway suggests a **single** rule without condition whose response reads each value from the request:

- **Values**: a path or query parameter, a header, a field of an XML or JSON body. The response keeps the observed text and holds an expression where each value stands, for instance `{{xpath.Envelope/Body/GetStatus/ref | xml_text}}` or `{{body./order/ref | json_string}}`, its pipe chosen by where the value stands in the document (the text of an element, an attribute, a CDATA section, a JSON string), not by the values observed: any value to come keeps the response well formed. Out of any JSON string, where a whole JSON value stands (after `:`, `[` or `,`, before `,`, `}` or `]`) and every value observed was a JSON number, `true`, `false` or `null` (`{"id":7}` for `/orders/7`, `{"active":true}` for `?active=true`), the value is written by `json_value`: such a value as it is, any other text as a JSON string. A value that stands where no escaping can promise a well-formed document (out of a JSON string otherwise, next to another token such as `-5` or `5.00`, inside a tag or a comment) is not generalized. Several fields can be repeated at once. A field whose value was the same in every call stays as written: nothing shows that the response repeats it.
- **Lists**: when the request holds a repeated element (`<slot>` elements, a JSON array of objects) and the response a block per item, each block being the same text around values of the item of the same rank, the suggested rule comes with a **script** that reads the items (`parse_xml_items`, `parse_json`) and writes one block per item, each value escaped for where it stands (`xml_text`, `xml_attr`, `cdata`, `json_string`; out of a JSON string, the JSON value of the request itself, `to_json`, `null` for a field missing); the response reads the result with `{{script.items}}`. A request with no item gets the text around the list alone. "Use this suggestion" fills the form with the script, switched on, and the advanced template.

The panel names, in plain words, the fields the response repeats and the list it writes one block per item of.

The guarantee: such a rule is suggested only if, rendered by Mimicway itself (templates and script) for each observed request, it gives back the observed response **byte for byte**; otherwise you get the suggestions described above, one rule per value. Text observed in a response never becomes a template nor code: it stays in literal fragments of the response, or in string literals of the script, escaped.

Limits: values of 256 bytes at most, 64 per response; one list per response, two calls with items at least, and items of 32 fields at most. The script runs within the limits of any script, and the rule says the most items it writes (`max_items`, shown in the panel), measured on requests built like the observed ones: 250 items of two fields in an XML request, which reads 500 fields at most. A larger list observed gives no such rule; at run time, past that number, the response holds the text around the list without its blocks. The format of a response comes from its content type, confirmed by reading it whole; a body that no JSON or XML reader accepts is text, whose values are written as they are.

## Using a suggestion

**"Refresh the suggestions"** reads the traffic observed since observation was turned on and computes the suggestions again (nothing refreshes in the background). **"Use this suggestion"** does **not** create the rule: it fills the usual rule form (method, sub-path, conditions, response), so that you review, adjust and save it like any other rule.

Through the API, `GET /api/services/{name}/suggestions` gives one entry per route (or operation), whose `outcome` is `Unconditional`, `Echo` or `Conditional` exactly as in version 0.5.0 (each rule says everything with its `condition` and `echo`), `VarianceUnexplained`, or `Rules` for what 0.5.0 could not say: an operation, calls set aside, a rule of several conditions or of "any of" conditions, a response that repeats several values or a list. The rules of `Rules` are read by their `conditions`, `response` and `script`; a client written for 0.5.0 does not know that outcome and leaves it aside, rather than create rules without their conditions.

![The rule form filled from a suggestion](screenshots/observation-suggestion-prefilled-form.png)

## Following the services a response points to

Many backends answer with the addresses of others: a service directory giving the address of each service it knows, links between resources, a redirect, the address in a WSDL. The application then calls those addresses **directly**, past Mimicway, where they can be neither observed nor mocked.

After a refresh, the panel lists under **"Backends named in the responses"** each backend the observed responses point to, by origin (`http://host:port`), with the routes that named it and an example address. Mimicway looks in the bodies and in the `Location`, `Content-Location` and `Link` headers, and leaves out XML namespace and schema addresses (`xmlns`, `targetNamespace`, `xsi:schemaLocation`) and Mimicway's own address.

![Backends named by a directory, each with a button to put a proxy service in front of it](screenshots/observation-linked-backends.png)

1. For a backend that no service reaches yet, **"Create a proxy service in front of it"** opens the usual service form, filled with a name taken from the host and the origin as target, in the observed service's group. Nothing is created until you save it, through the usual checks.
2. Back on the observed service, **refresh the suggestions**. In the suggested rules, every address of a backend that a service of Mimicway reaches (its target is the start of the address, and its listen path accepts the rest; an address with a `.` or `..` segment, which a client resolves before sending, reaches none) now points to that service in Mimicway; each rule says which services it sends the application to.
3. Once the directory is mocked with that rule, the application it serves calls Mimicway, whose new proxy service can be observed in turn, and so on down the chain.

**"Create the services in one go"** puts a service in front of every backend listed at once, rather than one form per backend. The panel shows one line per service to create, with its name and target, both editable, and a box to leave a line out:

- For an origin whose responses name several addresses, a directory giving one address per service on the same host, it offers **one service per address**, named after the last segment of the address's path and aimed at that address (without its query), or **one service for the origin**, as the single creation does. Up to 30 addresses are listed per origin.
- **"Observe them as soon as they exist"**, checked by default, turns observation on for each service created.
- Each line is sent as the service form sends it and goes through the same checks: the name (letters, digits, `-` and `_`, the reserved names), a name already taken in the group, and `PROXY_ALLOWED_TARGETS` when it is set. A refused line says why and stops none of the others; correct it and create it again, the lines already created stay as they are.
- Once created, the suggestions are read again: the suggested rules send the application to the new services, as in step 2.

A request to a service's own address, with nothing after its name (`/OrderManagement`), reaches its target exactly as written, without a slash added: a service in front of one address answers like that address. A suggested rule that answers any name by repeating the request's value (one rule for every name of a directory) writes an address that only a service in front of the whole origin, or of the part of the path the names share, reaches: for such a rule, choose one service for the origin.

![The services a directory names, one per address, ready to be created and observed](screenshots/observation-create-services-in-one-go.png)

The address of Mimicway is written in the body as `{{header.x-forwarded-proto | default("http")}}://{{header.host}}`, followed by the service's path and the rest of the observed address as it was: the rule answers with the address the application used to reach Mimicway, whatever its host name and port. Headers are never templates, so a `Location` or `Link` header gets the address Mimicway was reached at while observing.

A rule whose script writes a list cannot send the address it writes elsewhere: when its blocks name a backend that a service of Mimicway reaches, the suggestion is the one without the list (one rule per value, or none), whose texts are rewritten as above.

In manual mode, only the **suggested rules** are rewritten: the traffic Mimicway relays is never changed, and while it is a proxy, the directory still answers the real addresses. Automatic mode changes that, below.

## Sending the application through Mimicway (automatic mode)

While the directory is still the real one, the application gets the real addresses and calls them past Mimicway: the services behind it only see traffic once the directory is mocked. In **automatic mode**, the relay of the observed service replaces, in the responses it relays, each address that a service of Mimicway reaches by that service's address in Mimicway. The application then comes through Mimicway for the next step, where that service relays it to the very address the backend wrote, and can be observed in turn, in the same run.

Through the API, `POST /api/services/{name}/observe` (or `/api/groups/{group}/services/{name}/observe`) with the body `{"mode": "automatic"}` turns it on, or switches a service already observed to it, keeping what was observed; `{"mode": "manual"}`, or no body, is manual mode; `DELETE` on the same address stops observing. Automatic mode asks for the right to create a service in the service's group (an admin of the group), and returns to manual mode as soon as a change of the configuration takes that right away; manual mode only asks for the right to read the service. `GET /api/observation/status` gives the `mode` of each observed service. In the observation panel, tick **Automatic mode** before **Observe this service**; while observation runs, the panel says the mode and switches it (**Switch to manual mode**, **Switch to automatic mode**), and in automatic mode says what was created and saved, the bounds, and what was left out and why. On the service automatic mode was turned on for, **Switch the whole chain to mock** mocks that service and every service its observation created, one click for the chain, and **Undo automatic mode** removes what it wrote and nobody changed (below). Both stay offered while something it wrote is there, once observation stops and once the chain is mocked (the undo only, then); each service an observation created offers **Undo that observation**, which still works once the first service is renamed or deleted.

What the relay changes, and nothing else:

- **The addresses replaced** are found as for the suggested rules (in the body and in the `Location`, `Content-Location` and `Link` headers, namespace and schema addresses left out), 2,048 bytes long at most, and reached as written by a service **in proxy mode of the observed service's group**: the same scheme, host and port as its target, the target's path as their start, no user name or password, no `.` or `..` segment, and an address in Mimicway that goes to that very service. A mocked service, which answers by its rules, a service of another group, and a service whose target holds a query or credentials are never used. Any other address stays as the backend wrote it.
- **What replaces one**: `http://` (`https://` when `X-Forwarded-Proto` says `https`), the `Host` the application used to reach Mimicway (an IP address, or a name of letters, digits, `.`, `-` and `_`), the service's path (`/{group code}/{name}`, or `/{name}`), then the rest of the address as it was. Without a usable `Host`, nothing is replaced.
- **The headers**: a rewritten body gets the `Content-Length` of its new length. A response in which an address was replaced gets `Cache-Control: no-store` and loses its `ETag` and `Last-Modified`, so that no cache keeps Mimicway's addresses once automatic mode stops. Every other header is relayed as the backend sent it. A response in which no address is replaced goes exactly as in manual mode.

The body is rewritten only when it is safe to, and goes as it came otherwise, its address headers still rewritten: its size known and within `TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE` (the condition for being observed at all); not compressed; text, XML or JSON, or without a media type; UTF-8; whole (not a `206`); without a digest of the body (`Content-MD5`, `Digest`, `Content-Digest`, `Repr-Digest`) or an XML signature, which a replaced address would break; holding, with the address headers, 1,000 addresses at most; and, rewritten, no larger than `TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE`.

**Services and rules, without a click.** Before a response is rewritten, automatic mode creates a proxy service in the observed service's group in front of each address of that response that no service reaches yet, so that the application goes through it in the same run. Its target is the address without its query, its name the last segment of the address's path (`Orders` for `http://soap.internal/ws/Orders`), changed when the group already has it; an address of a whole origin (`http://soap.internal/`) gets none, and, judged on the address as written and on what its name resolves to when the service is created, neither does a loopback address on Mimicway's port, a link-local or cloud metadata address, nor, while Mimicway listens beyond its machine (`BIND_ADDRESS`), any loopback address, which names the application's machine; nor a name Mimicway cannot resolve, which it could not relay to (unless the relay goes through the HTTP proxy that `HTTP_PROXY`, `HTTPS_PROXY` or `ALL_PROXY` names, which resolves names itself); an address refused is tried once per observation (stop and start observing to try again). What a name resolves to later, and Mimicway's own address on another network (a container's), are judged by `PROXY_ALLOWED_TARGETS` only, at each connection: set it where backends are not trusted. Each one goes through the checks of the service form: a valid and free name, `PROXY_ALLOWED_TARGETS`, the configuration's caps, and the right of whoever turned automatic mode on, read again at each creation. The new service is observed in automatic mode in turn. After each call it keeps, automatic mode saves the suggested rules of the service, as "Use this suggestion" would fill them, named after their route (`GET /lookup`). It replaces a rule it wrote when the suggestion changes, and never touches a rule a user wrote or changed: where one answers (same method, sub-path and SOAP operation), automatic mode adds nothing and removes nothing. It never saves a rule whose response would send the application to an address no service reaches; for a directory that answers any name by repeating it inside an address, it saves one rule per name seen, and the echo rule once a service stands in front of the whole origin. One automatic observation creates 30 services at most, counting those created for the services it created; automatic mode writes 100 rules at most in one service. Each service and rule it writes carries `automatic` in the configuration: the service whose observation wrote it, and a fingerprint of what it wrote. `GET /api/observation/status` gives, under `automatic`, what it created and saved, its bounds and whether they were reached, the addresses left without a service with their reason (`target`: outside `PROXY_ALLOWED_TARGETS`; `invalid`; `configuration`: a cap; `local`: one of the addresses above; `unresolved`), and the routes mocked per name seen. Switching to mock stays a click per service: Mimicway cannot know it has seen enough.

Observation keeps the backend's own response, from which the suggestions are read. Each call kept says, under `response` in `GET …/observed-calls/{id}`, what the relay did: `rewrite.replaced`, the addresses replaced, and `rewrite.left_as_relayed`, when the body went as it came for one of the reasons above (`no_host`, `compressed`, `not_text`, `not_utf8`, `partial`, `signed`, `too_many_addresses`, `too_large`).

To undo it, switch back to manual mode or stop observing: the next response goes as the backend sent it, and nothing more is created or saved, in the services automatic mode created either (they return to manual mode too). What was created stays, marked, until `POST …/observe/undo` on the service automatic mode was turned on for (the right to create a service in its group): it switches that observation to manual mode, then removes each service it created that is still as written and holds no rule but rules it wrote, unchanged, and from the other services the rules it wrote, unchanged. Whatever a user changed stays; the answer lists what was removed and what was kept. Switching a service between mock and proxy is not a change. The backups taken before each change of the configuration hold it as it was before. The addresses the application already received point to services of Mimicway that relay to the addresses the backend wrote, and keep working while those services exist. The choice, what it holds in memory and its bounds are in [decision 4](../../decisions/0004-automatic-observation-rewrites-the-relayed-addresses.md).

Not rewritten: a body compressed, of unknown size, in parts (SOAP with attachments) or in UTF-16; JSON that escapes its slashes (`http:\/\/`); an address written relative to the response, or inside an encoded value. Behind a reverse proxy that adds a path prefix or changes `Host`, the address written is the one Mimicway saw.

## Reading the calls kept

What observation kept can be read call by call, not only through the rules it suggests. Under the suggestions, **"Show the calls kept"** lists the calls relayed while the service is observed, the most recent first: the time, the method, the path with its query, and the backend's status, or why no response came. **"Details"** opens a call in place: its request (method, path, query, headers, body) and the backend's response (status, headers, body). As for the suggestions, nothing refreshes in the background: **"Refresh the calls"** reads the list again.

A relay that fails is kept too, with its request: when the backend is stopped, does not answer in time, cuts its response short, or when the target is outside `PROXY_ALLOWED_TARGETS`, the caller gets `502` (or `504` after a timeout), and the call shows the request as it was sent, the reason in plain words, the target Mimicway aimed at and the error of the network in its own words. These calls are kept in a list of their own (`TRAFFIC_OBSERVATION_MAX_FAILED_CALLS`, across all observed services), so that a backend that stays down never pushes the good samples out, and they **never** feed a suggestion: a `502` written by Mimicway is not an answer of the backend.

An open call can be sent again by hand:

- **"Copy the command"** copies a `curl` command, for a POSIX shell (sh, bash, zsh), that sends the same request to Mimicway, at the address of the page, which relays it to the backend: once the backend is back, the command replays the call, and observation keeps the replay. The command is shown above the button, to select by hand where the browser cannot copy (a page served over plain HTTP from another machine). Every value is quoted for the shell (quotes, `$`, backticks, line breaks, any language stay characters), the body goes with `--data-raw`, where `@` names no file, and a header only under a valid HTTP name, so that no value of the traffic can make curl read a file of whoever pastes the command. A copied command holds printable text, tabs and line breaks only: a body with any other control character, or an invisible character that reorders or hides text, is read from the downloaded file, since a terminal acts on such characters when they are pasted (an escape sequence can end a protected paste and run what follows).
- **"Download the request body"** saves the body as it was kept.

What the command and the file cannot hold, the screen says:

- a credential header is kept as `[redacted]`, and stays so in the command: put the real value back before running it;
- a body cut at `TRAFFIC_OBSERVATION_MAX_BODY_SIZE` is shown as cut, with its real size and the setting to raise; the command sends the part kept;
- a body in another encoding than UTF-8 is kept as text, each byte that is not UTF-8 replaced: what is shown, copied and downloaded is not the original byte for byte;
- a body holding a NUL, another control character or an invisible character that reorders text is not written in the command: the command reads it from the downloaded file, under the name the screen gives, to save where the command runs;
- no command is offered for a call whose address or headers were cut (see below), nor for one with a control character outside its body: the screen says why.

Through the API, `GET /api/services/{name}/observed-calls` (or `/api/groups/{group}/services/{name}/observed-calls`) lists the calls, each with its `id`, and `GET …/observed-calls/{id}` gives one whole (`request`, then `response` with, in automatic mode, its `rewrite`, or `failure` with its `cause`: `refused_target`, `unreachable`, `timeout`, `interrupted` or `other`). Both ask for the same right on the service as its suggestions.

## Requirements and limits

- Only for a service in **pure proxy** mode (`is_mocked` off): "Observe this service" is refused otherwise, since observation only makes sense on traffic relayed to a real backend.
- A call is captured only when the sizes of its request and response are known in advance (a `Content-Length` header, or no body). A response streamed in chunks (`Transfer-Encoding: chunked`, no announced size) is still relayed normally but not observed.
- A path of more than 32 segments is not suggested.
- The number of observations kept is bounded, per path (per operation for a SOAP address) and overall (see the `TRAFFIC_OBSERVATION_*` settings in the README): beyond that, the oldest are replaced by the newest, so memory never grows without limit. At most 32 operations of one path are followed; a new one takes the place of the one called least recently, which comes back as soon as it is called again.
- A request whose body is too large to buffer (`TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE`) or of unknown size is relayed as it comes and not kept, whether its relay succeeds or fails.
- Failed relays are bounded apart from the exchanges (`TRAFFIC_OBSERVATION_MAX_FAILED_CALLS`, 100 by default, across all observed services), and 20 per service: beyond either, the oldest goes first, of that service when it holds its 20, so that the failures of one service never push out another's.
- A call keeps one value per header name, and leaves out a header whose value is not plain ASCII text.
- A call keeps 16 KiB at most outside its bodies on each side: for the request its path, query, `Host` and headers, for the response its headers. Past that, values are cut, the call is shown as cut, no command is offered for it and no suggestion reads it. At the default settings, the worst case of what observation holds is about 136 MiB: 1,600 exchanges (200 paths × 8) of at most 80 KiB each (two bodies of 16 KiB, a request head of 16 KiB with its query parameters read again, up to 16 KiB more, a response head of 16 KiB), 100 failed relays of at most 48 KiB, and the 200 paths followed, 32 KiB each; raising a `TRAFFIC_OBSERVATION_*` setting raises it in proportion.
- Credentials are never captured: `Authorization`, cookies, API-key headers and any header listed in `REDACT_HEADERS` are kept as `[redacted]` before anything is kept, and suggested rules and copied commands never hold them. **Not redacted**: a credential carried in the query string (`?api_key=…`) or in a body (a password in a SOAP envelope), and a header that carries one under a name the list does not know (add it to `REDACT_HEADERS`). Whoever may read the service's suggestions reads them in its calls.
- Observation stops by itself when the identity of its service (group and name) changes, whatever changes it: the service deleted, renamed or moved to another group, its group renamed or deleted; and for every service when the whole configuration is replaced (an import, a restore, a full reset). A relay still running at that moment keeps nothing when it ends. What it observed is then forgotten, as when you stop observing: observing again starts from nothing, and a service created later under the same name never inherits another one's traffic.
- Like the [request log](request-log.md), nothing is written to disk: a restart of Mimicway starts with no observation.
