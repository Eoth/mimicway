[Français](../fr/responses-and-templates.md)

# Responses and templates

Once a [rule](matching-rules.md) matches, Mimicway produces a response: an HTTP status, headers and a body (JSON, XML or text) that can be **static** or **dynamic** (holding values computed for each request).

## Pick a format, then a level of detail

Press **Tab** to focus the selected format. The arrow keys move between JSON, XML, Text, Advanced template, Event stream, File and Empty (204). If a change could lose your work, **Cancel** gets focus first. Press **Enter** to keep your draft, or **Tab** then **Enter** to confirm the switch.

JSON and XML start with an example. Paste a sample and analyse it. Choose **Edit in detail** to change the structure of the same fields. Folding the response keeps a sample you have yet to analyse.

![The six response formats with JSON selected and a sample broken down into fields](screenshots/response-json-by-example.png)

### 1. By example: paste an existing response

For bodies that are already complex, it is often faster to **paste a real response** (one you got from the real backend, for instance): Mimicway detects every field, and you can then replace some values with variables or fake data, field by field. Each value can also get a **transformation** (see "Transformations" below), a kept value as well as a variable, exactly as in the detailed level.

For JSON, the detected fields are listed **flat**, with indentation for nested levels: enough for REST payloads, which are usually shallow. A nested **object** field still shows a **chevron** (▼/▶) on its left to fold it for a while (a "(N hidden items)" note reminds you that content is hidden): handy when a pasted sample holds several nested objects and you want to focus on one. Folding never deletes anything: it only changes the view, and everything is unfolded by default.

For XML, often nested more deeply (a SOAP envelope, for instance), this level also offers:

- a **breadcrumb** ("→" enters a node, the clickable path takes you back out),
- **fold chevrons** (▼/▶), as for JSON,
- editing of the **XML attributes** of each element, root included: a detected attribute (such as a namespace declaration `xmlns:soap="..."`) can be replaced with a variable or kept, like text content.

![XML by example: breadcrumb after entering a node, attributes shown above](screenshots/response-xml-by-example-navigation.png)

Namespace prefixes (`soap:Envelope`) and `xmlns`/`xmlns:*` declarations are kept as they are, as text; Mimicway does not resolve them. Pasting XML with namespaces works without errors, but no semantic validation is done.

> The by-example level does not rename, add or remove a detected field or node: for that, click **"Edit in detail (full structure) →"** (see below).

### 2. In detail: the full structure

**"Edit in detail (full structure) →"**, under the list of fields, opens the complete editor on the *same* fields: rename a key, add, remove or reorder fields, change a type (value, object, array), and build a **brand-new** structure when you did not start from a sample (the button is there even when nothing was pasted: click it to start from scratch). Nothing is lost on the way: it reveals more capabilities on the data already there, it never converts or starts over.

**"← Back to the “by example” view"**, under the detailed editor, goes the other way at any time, losslessly too (same data, only the view changes). You can switch between the two levels as often as you like before saving the rule.

Each **object** or **array** field (JSON and XML) shows a **chevron** (▼/▶) on its left: click it to **fold** the field and hide its content for a while, handy once a branch is configured and you want to focus on the rest. A "(N hidden items)" note reminds you that content is hidden. Folding never deletes anything, and everything is unfolded when the form opens.

![A folded JSON field: the chevron points right and a note says content is hidden](screenshots/rule-json-folded-node.png)

To move around a deeply nested structure, the **→** button of an object field enters it: the editor then shows only that level, under a breadcrumb (a clickable path such as `root > customer > address`) that takes you back out in one click.

![The detailed JSON builder inside customer > address: the breadcrumb above the city and postcode fields](screenshots/response-json-breadcrumb.png)

### Changing format on the way

You can change format (from "Advanced template" to "XML", for instance) after you started writing a response. Mimicway then tries to **convert** what you already typed instead of starting over:

- **Advanced template → JSON** or **Advanced template → XML**: when the text is valid JSON or XML (with its `{{...}}` variables already in place), it is taken as it is into the by-example view of the new format: fields, values, pipes, and for XML the root tag and its attributes.
- **JSON → Advanced template** or **XML → Advanced template**, by example or in detail: the response becomes its template, variables and pipes included, so nothing is lost.
- When the content is **not** valid in the target format, a warning explains why it cannot be converted, and offers "Switch anyway" (start empty in the new format) or cancelling to fix the content first.
- Some conversions are deliberately left manual (XML → JSON, for instance): the warning says so and suggests going through "Advanced template" as an intermediate step.

### Reopening a rule restores its view

When you reopen a saved rule, Mimicway remembers **which view** built it (by example or in detail, JSON or XML) and opens that one. A rule built by example reopens by example (with "Edit in detail" still at hand), a rule built in detail reopens in detail. "Text" and "Advanced template" are restored too.

**Limit**: if the response was changed outside the interface (configuration file edited by hand, old backup restored) and no longer fits the shape the remembered view expects, Mimicway falls back to "Advanced template" instead of showing an error: your content stays visible and editable, only the structured view is not restored. A JSON body pasted by example as an **array** reopens as an array, in its view; in detail, the fields shape the item of the array. An array edited by hand into several items falls back to "Advanced template", as above.

## Template syntax: `{{ }}`

Whatever editor you use, the result is a **template**: JSON or XML text in which passages between double braces are evaluated for each request.

| Written | Meaning |
|---|---|
| `{` and `}` (single brace) | Literal characters, as in any JSON or XML; **not** a variable |
| `{{variable}}` | An expression evaluated for each request |
| `{{variable \| transformation}}` | A variable, then transformed (see "Transformations" below) |

Example: `{"siret":"{{path.siret}}"}` returns the `siret` path parameter of the request.

### Variables

| Variable | Content |
|---|---|
| `path.X` | Value of the path parameter `X` (`{id}` in the service's URL, for instance) |
| `query.X` | Value of the query parameter `X` (`?X=...`) |
| `header.X` | Value of the HTTP header `X` |
| `body.X` | Value at the JSON pointer `X` in the request body (JSON bodies only) |
| `xpath.X` | Value at the simplified XPath `X` in the request body (XML or SOAP bodies only) |
| `fake.KindName` | Generated fake data (see below) |
| `uuid` | A generated unique identifier |
| `now_ms` / `now_iso` / `now_epoch` | The current date and time, in several formats |
| `seq` | A call counter of the service: 0 for the first call, then 1, 2… |
| `state` | The [state](service-state.md) the service answers in: `start` until a rule moves it |
| `self_url` | The address of the request, without its query: `http://localhost:7342/orders/7`, for a link or a `Location` header. The host is the one the client wrote; `https` when a proxy in front says so (`X-Forwarded-Proto`). Empty beyond 2,000 characters |
| `row.` | A cell of the row that a condition found in a [data table](data-tables.md): `row.name` |
| `script` | The result of the rule's [Rhai script](rhai-scripts.md), if you wrote one |

In the builder (both levels, JSON and XML), the **source** menu of each field offers most of them: "URL parameter {param}", "Query param", "HTTP header", "Script result", and so on; the others are written in a fixed value, by their name in the table above. A few deserve a word:

- **"Echo of the body (JSON pointer)"** (`body.X`) only extracts a value when the request body is **JSON**. On an XML or SOAP body it always gives nothing (the body is simply not valid JSON): an empty value, not an error.
- **"XPath (XML/SOAP)"** (`xpath.X`) is the equivalent for an **XML or SOAP** body, offered in the **XML** response builder (both levels). The path follows the same simplified syntax as an [XPath condition](matching-rules.md#use-case-one-url-a-different-answer-per-soap-operation): segments separated by `/`, **without namespace prefixes** (`Envelope/Body/recherche/Siret`, not `SOAP-ENV:Body/ns3:recherche`). It covers "take this value from the request and put it back in the response" without a [Rhai script](rhai-scripts.md#use-case-copy-a-value-from-a-soap-request-into-the-response).
- **"Script result"** (`script.X`): once this source is chosen, a **"Value"** field appears (JSON and XML, both levels) to say **which key** of the script's result to use. Leave it empty to take `{{script}}` as it is (the whole result, when the script returns a plain string), or type a key (`name`, for instance) to get `{{script.name}}` (when the script returns a map `#{ name: "...", ... }`). Without it, there would be no way to pick one of several returned values.

**Checked example**: a `siret` field with the source **"XPath (XML/SOAP)"**, the value `Envelope/Body/recherche/Siret` and the transformation `substr(0,9)` (to keep the first 9 characters):

![XML field with the XPath (XML/SOAP) source, a path and a substr pipe](screenshots/response-xml-xpath-source.png)

Against a `POST` whose SOAP body holds `<ns3:Siret>98765432109876</ns3:Siret>` under `Envelope/Body/recherche` (even with a `<Header></Header>` written in full before `<Body>`), the response contains `<siret>987654321</siret>`.

### Transformations (pipes)

A variable can be transformed before it is inserted: `lower`, `upper`, `trim`, `capitalize`, `first(N)` (the first N characters), `last(N)`, `substr(start,length)`, `default("value")` (fallback when empty), `replace("a","b")`, `prepend("x")` (adds in front), `append("x")` (adds after), `length`, `fake(Kind)` ([fake data that comes back the same](#fake-data-that-comes-back-the-same)).

Example: `{{path.siret | first(9)}}` keeps the first 9 characters of the SIRET received.

A value of the request written inside an XML or JSON document is escaped for where it lands, so that any value keeps the document well formed: `xml_text` for the text of an element (`&`, `<`, `>`, a carriage return as `&#13;`), `xml_attr` for the value of an attribute (quotes too, and tab, line feed and carriage return as references, which a reader would turn into spaces), `cdata` inside a CDATA section (`]]>` split in two sections); in all three, a character XML 1.0 forbids (control characters but tab, line feed and carriage return, U+FFFE, U+FFFF) becomes U+FFFD; `json_string` inside a JSON string (quotes, backslashes and control characters). Example: `<ref>{{xpath.Envelope/Body/GetStatus/ref | xml_text}}</ref>`. Scripts have the same four functions. Out of any JSON string, `json_value` writes a JSON value: a text that is exactly a JSON number (`7`, `-0`, `1.0`, `1e5`; not `01`, `+1`, `.5` or `1.`) or exactly `true`, `false` or `null` as it is, any other text as a JSON string, quotes included; `{"id":{{path.id | json_value}}}` gives `{"id":7}` for `/orders/7` and `{"id":"abc"}` for `/orders/abc`, `{"active":{{query.active | json_value}}}` gives `{"active":true}` for `?active=true`. A script writes a JSON value with `to_json`, which knows its type.

In the visual builders, help comes with every field, so the syntax need not be known by heart:

- the **transformation** field of a value lists every pipe with what it does, and shows its effect on an example (`first(3)`: "abcdef" → "abc"); a fixed value takes a pipe too, written for you as `{{"value" | pipe}}`;
- a **fixed value** is free text in which `{{` lists the values of the request (`path.`, `query.`, `header.`, `fake.`…), then `|` lists the pipes;
- a line under the field names what Mimicway would not read as meant: an unknown transformation (the value would come out unchanged), a number argument left as `N`, an unknown value (replaced by an empty text) or a `{{` that nothing closes.

### Dates in another unit or format

A field that expects a date as a number of milliseconds, seconds or minutes since 1970 (a Unix timestamp), or in a given format, takes it from an ISO 8601 date, without converting it by hand:

| Expression | Result |
|---|---|
| `{{"2026-12-31T10:00:00Z" \| epoch_ms}}` | `1798711200000` |
| `{{"2026-12-31T10:00:00Z" \| epoch_seconds}}` | `1798711200` |
| `{{"2026-12-31T10:00:00Z" \| epoch_minutes}}` | `29978520` |
| `{{"2026-12-31T10:00:00Z" \| date("yyyy-MM-dd")}}` | `2026-12-31` |
| `{{now_iso \| epoch_minutes}}` | The current time, in minutes |
| `{{body.created \| date("dd/MM/yyyy")}}` | The date `created` of a JSON request, as day/month/year |

- The date is a text in double quotes written in the template, or any variable that holds one (`now_iso`, `body.*`, `query.*`, `script.*`…).
- Accepted forms: `2026-12-31`, `2026-12-31T10:00`, `2026-12-31T10:00:00`, with a fraction (`.250`) and an offset (`Z`, `+02:00`, `-0500`); a space may replace the `T`. Without an offset, the date is UTC, like `now_iso`.
- `date("…")` replaces `yyyy`, `MM`, `dd`, `HH`, `mm`, `ss` and `SSS` (milliseconds) and keeps the rest: `date("dd/MM/yyyy HH:mm")` gives `31/12/2026 10:00`.
- A value that is not such a date (`31/12/2026`, a number) comes out unchanged: the mistake shows in the response instead of a wrong number.
- In the visual builder, pick the pipe in the transformation field of the value, whatever its source, or write the whole expression in a fixed value.

### Fake data (`fake.*`)

The [service's fake data locale](services.md) applies to `FirstName`, `LastName`, `StreetName`, `City`, `Postcode`, `PhoneNumber`, `FullAddress` and `Iban`. For example, `{{fake.FullAddress}}` might give `42 Maple Avenue, Boston MA 02108` in `en-US` or `Gartenweg 42, 10115 Berlin` in `de-DE`. Use `FullAddress` to keep the city and postcode together. Separate expressions draw independently, unless they share a [seed](#fake-data-that-comes-back-the-same). The same choice applies to response headers, events, Kafka replies and the script function `fake("City")`.

`PhoneNumber` uses national formatting and ranges set aside for fiction in France, the US, the UK and Germany. The Spanish and Italian prefixes are outside current assignments and may change. Never call generated numbers. `Iban` computes the international check digits and the French, Spanish or Italian domestic checks where applicable. The US has no IBAN, so `en-US` returns a French one. These examples do not identify verified accounts.

`PhoneNumberFR`, `CityFR`, `PostcodeFR`, `FullAddressFR`, `CountryFR`, `IbanFR`, `Siren` and `Siret` keep their original French behaviour in every locale. In particular, `PhoneNumberFR` still draws ordinary mobile numbers. Other choices include email, company, past or future date, timestamp, boolean, filler text and, in the builder, an integer in a range (`Integer{min,max}`).

In the builder, choose **Fake data** as the source of a field, then the kind of data in the menu next to it. The expression it writes for the field (`{{fake.CompanyName}}`) shows on its right, and a new value is drawn for every request.

![Two fields of a pasted JSON sample switched to fake data: a company name and a French city](screenshots/response-fake-data.png)

### Fake data that comes back the same

A fake value is drawn again for every answer, so that two answers about customer 42 would name two people. The transformation `fake(Kind)` takes a value as its seed instead, and the same seed always gives the same fake value: in a list and in its detail, in every service of the same locale, after a restart and on another machine.

| Expression | Result, in the `fr-FR` locale |
|---|---|
| `{{path.id \| fake(LastName)}}` | For `/customers/42`: `Lefebvre`, at every call |
| `{{"42" \| fake(LastName)}}` | `Lefebvre` as well: a list written by hand agrees with the detail |
| `{{"42" \| fake(City)}}`, `{{"42" \| fake(Postcode)}}` | `Strasbourg`, `67000`: with one seed, a city and its postcode go together, and a `Siret` starts with its `Siren` |

- The kinds are those of `fake.*`. An unknown one gives an empty text.
- A date or a timestamp with a seed does not move with today: `DatePast` and `TimestampMs` fall between 2020 and 2024, `DateFuture` between 2050 and 2054.
- Two seeds may give the same value: the lists of names and cities are short. Do not use a fake value as an identifier.
- In the builder made of fragments, a **Fake data** fragment has a seed field, a text taken as it is (for a value of the request, write a template fragment); left empty, a new value is drawn for every request. In a script, write `fake("LastName", request.path.id)`.

## Templates in response headers

A header value can hold expressions too, with the variables and transformations of a body. A queue that answers `201` with the address of the new item, for instance:

| Header | Value |
|---|---|
| `Location` | `http://{{header.host}}/jenkins/queue/item/{{path.job}}-{{seq}}/` |

Against `POST /jenkins/job/billing/build` sent to `localhost:7342`, the first call gets `http://localhost:7342/jenkins/queue/item/billing-0/`, the next one `…/billing-1/`: `{{header.host}}` is the address the client called, so the link works whatever the port or the machine, and `{{seq}}` counts the calls of the service.

- A value without `{{` is sent as written, as before.
- Header names are never templates.
- A value whose result cannot be a header (a line break taken from the request body, for instance) is left out of the response, which still goes; the server log says which header.
- The [rule tester](rule-tester-and-conflicts.md#see-the-response-headers-as-they-will-be-sent) shows each header as it would be sent for a captured request.

## Chaos mode: failures and slowness on demand

To test how an application copes with an unreliable backend, each mocked response can turn on a "chaos mode":

- **Latency**: a fixed delay, or a random one between a minimum and a maximum, before answering.
- **Error rate**: a share of requests that get an HTTP error instead of the normal response (configurable status, `500` by default), or a network failure (see below).
- **Speed of the body**: the response is sent at so many bytes per second, to see a progress bar move or a client give up. A body takes ten minutes at most: a longer one goes faster than asked.
- **Calls at most**: past so many calls in a given time, the rule answers `429` with a `Retry-After` header, as an API with a quota does. The time starts with the first call. Every client of the rule counts, and a scenario has its own count.

These settings appear when the **Chaos mode** switch of the rule is on. When both a minimum and a maximum latency are set, each delay is drawn between them and the fixed latency is ignored.

![Chaos mode on: a latency between 200 and 800 ms, and 20% of the requests answered with a 503 error](screenshots/rule-chaos-settings.png)

### Network failures

A real backend does not always fail with a clean `500`. **What the error is** makes the share of requests above end with a closed connection:

| Choice | What the client gets |
|---|---|
| Connection closed without a response | Nothing: `curl` says `Empty reply from server`. |
| Connection closed after the headers | The status and the headers, then a transport error. |
| Connection closed halfway through the body | Half of the body, under the length of the whole: `curl` says how many bytes are missing. |

Set the error rate to 1 so that every request fails; choosing a failure does it when the rate is 0. In a browser, `fetch` fails as it does when the network is lost. The [request log](request-log.md) says where the connection was closed. A response that has no body, or whose client could not tell a cut from its end (a `HEAD`, a `204`, a `Content-Length` written shorter than the body), is closed without a response instead, whatever the choice: the call fails all the same.

In a configuration file, or through the API, the `chaos` of the response holds these settings:

```json
"chaos": {
  "error_rate": 0.2,
  "fault": "MidBody",
  "bytes_per_second": 2000,
  "limit": { "calls": 10, "seconds": 60 }
}
```

`fault` is `NoResponse`, `AfterHeaders` or `MidBody`; without it, an error is a response of `error_status`. A [scenario](scenarios.md) has its own chaos mode, set the same way.

- The counts are held in memory: they start again when Mimicway restarts, when the limit changes, or when the rule is renamed.
- A slow response holds one of the places of `MAX_OPEN_STREAMS`, and one more for each 256 KiB; without a free place, the call gets `503`.
- A call that gets a `429` is not an answer of the rule: it does not count for the [state](service-state.md) of the service.
- Behind a reverse proxy, the client sees what the proxy makes of a closed connection, often a `502`.

## Server-sent events: a response sent event by event

A client that follows a log or a progress, such as a deployment pipeline, reads it as server-sent events (`text/event-stream`): lines pushed one at a time, often an end marker, and sometimes a stream cut in the middle. The **Event stream** format answers that way: instead of a body, the rule holds a list of events.

![The rule form with three events: a delay and data for each, and a name for the last one](screenshots/rule-event-stream.png)

- **Data**: a template, like a body, with the same variables and transformations; each of its lines becomes a `data:` line.
- **Event name** (optional): sent as `event:` before the data. An end marker is an event like any other, last in the list (`endofstream`, for instance).
- **Delay**: milliseconds to wait before the event, counted from the previous one, or from the response headers for the first.
- **End of the stream**: after the last event, the response ends. **Cut instead of event N** sends the events before N, waits the delay of N, then drops the connection without ending the response: the client gets a transport error, as when its server goes away, which tests how it resumes.

With the events of the picture, `GET /log/42` receives at once `data: pulling image`, 400 ms later `data: run 42` and `data: copied 3, failed: 0` (two lines of one event), then `event: endofstream` and its data, and the response ends.

In a configuration file or through the API, the events sit in the `events` of the response; `cut_at`, counted from 0 and left out for a stream that ends, is the event the cut replaces (here the second, so the client gets `pulling image`, then a transport error):

```json
"response": {
  "status": 200,
  "headers": [],
  "body": [],
  "events": {
    "events": [
      { "data": "pulling image" },
      { "data": "run {{path.run}}\ncopied 3, failed: 0", "delay_ms": 400 },
      { "event": "endofstream", "data": "endofstream" }
    ],
    "cut_at": 1
  }
}
```

- `Content-Type: text/event-stream` and `Cache-Control: no-cache` are added unless the rule sets them; the status and the other headers are those of the rule, [templates](#templates-in-response-headers) included.
- The data of every event is rendered when the request arrives: `{{now_iso}}` gives the time of the request, not the time of the event.
- Chaos mode applies before the first event: its latency delays the whole stream, and an injected error answers instead of it. A network failure closes the connection before the first event, or after half of them. The speed of the body does not apply.
- The [request log](request-log.md#a-response-sent-as-server-sent-events) records the stream once, and shows the events it has sent and how it ended.

## A response that is a file: PDF, image, archive

A template cannot hold a PDF, an image or an archive. The **File** format answers with a file you choose, byte for byte. Choose it in the form: it is sent to Mimicway at once, and its content type goes in the headers of the response, where you can change it. The status, the other headers, the script and the [chaos mode](#chaos-mode-failures-and-slowness-on-demand) of the rule apply as to any response: a file may be sent slowly, or cut halfway.

Mimicway keeps the files in the `files/` directory of its data directory, each under the SHA-256 of its bytes, and the rule names the file by it:

```json
"response": {
  "status": 200,
  "headers": [{ "name": "Content-Type", "value": "application/pdf" }],
  "body": [],
  "file": { "sha256": "0b0f…64 digits", "name": "invoice.pdf" }
}
```

- Through the API, send the bytes first: `curl --data-binary @invoice.pdf http://localhost:7342/api/files` answers `{"sha256": "…"}`. `GET /api/files/{sha256}` gives the file back.
- **Export** puts the files of the rules in the file it downloads, and **Import** brings them with the services. A configuration copied by hand (`mock-config.yaml`) needs the `files/` directory next to it.
- A rule whose file is not on the server answers `500` and names the file; its form says so too.

## Requirements and limits

- No requirement: available in every installation.
- The by-example level does not rename, add or remove fields: click "Edit in detail" for that, without losing what you entered.
- In XML, a namespace (`xmlns:...`) is kept as it is in the tag or attribute, without resolution (see "By example" above).
- In XML still, a node that mixes direct text and child elements ("mixed content") is not represented faithfully: the child elements are kept, the direct text is dropped.
- An event stream holds at most 1,000 events, each waits at most 60 seconds and all of them at most 10 minutes; these bounds are checked when the rule is saved. Its rendered events hold at most 1 MiB, or the request gets a 500. At most `MAX_OPEN_STREAMS` streams are open at once (256 by default); the next one gets a 503.
- A file holds at most 10 MiB, and those of all the rules 20 MiB (`MAX_FILES_BYTES`). When the room is needed, Mimicway removes the files that neither a rule nor a backup names any more, an hour after they were sent. A response with the status 204 or 304 has no file.
- A Kafka message never gets the answer of a rule that sends events or a file: such a rule has no text to send back, and the next matching rule answers instead.
- A JSON body whose root is an array (only possible by example) cannot be restored in a structured view when the rule is reopened (see "Reopening a rule restores its view" above).
