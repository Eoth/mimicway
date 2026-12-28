# 5. Recording: a rule says all that its request said

Accepted, 2026-12-27. What it says of the answers, and of a token in a path, is replaced by [decision 6](0006-personal-values-are-replaced-where-they-stand.md).

## Context

Observation (`src/server/observation.rs`) keeps samples of what a service in proxy mode relays and suggests rules, which a user reads and accepts one by one. Teams also want a snapshot of a real backend in one go: use the application once through Mimicway, stop the backend, and get the same answers to the same requests (U2).

Observation cannot give that. It keeps a few exchanges per path, 16 KiB of each body, and only the responses whose size is known beforehand, which excludes most application servers. A suggestion generalises on purpose: a field seen to change nothing is left out, a value seen once may be explained by another field, and the user judges. A snapshot is saved whole, by the hundred, without being read.

This decision says what a recording changes in the relay, what it holds and within which bounds, how exchanges become rules, and what happens to the credentials they carry.

## Options

For the rules:

1. **The suggestions, all accepted.** Nothing to write, but a request seen once or twice gives no rule, and a wrong generalisation is saved with nobody to see it.
2. **One rule per exchange, comparing the whole request.** Exact, but a header or a date that changes on each call makes every rule useless at the first replay.
3. **One rule per distinct request, a condition per field the request holds, a field left out only when the recording itself shows that it changes nothing.**

For the capture: through observation with larger bounds, by holding each response until it is whole, or by copying it as it goes by.

## Decision

**Recording is a state of its own** (`src/server/recording.rs`), started, saved and discarded by whoever may change the service. It does not depend on observation, and both may run on one service, except the automatic mode: that mode writes rules and rewrites answers while the recording copies them, so each refuses to start beside the other.

**The exchange is copied while it goes by.** The caller waits for nothing, and an answer of unknown size is recorded like any other. An exchange cut before its end is not recorded.

**The relay changes in two ways, only while the service is recorded.** Mimicway asks the backend for an answer that is not compressed (`Accept-Encoding: identity`) and, on a `GET` or a `HEAD`, removes `If-None-Match` and `If-Modified-Since`, so that the backend sends the document instead of "nothing changed". On another method these headers guard what the backend holds (a `PUT` made only if nothing is there): they are relayed. Nothing else differs, on either side.

**Everything is bounded, and what is left out is said.** 1,000 distinct requests and 2 MiB per recording (what a configuration may hold), 8 MiB for all of them, copies in progress included. An exchange counts for what its rule will weigh in the configuration, conditions included, so that what was recorded without a word can be saved; and the panel tries the save on a copy each time it is read, and says beforehand which cap of the configuration would refuse it. Past a bound the relay goes on, and the panel counts the calls left out by reason (`LeftOut`).

**A request sent again takes the place of the one before.** The last answer that can be recorded is the one kept, and the panel says how many requests got another answer than before. Two answers are one when their status and their body are, and the few headers that change what the caller does with them (`TELLING_HEADERS`: `Location`, `Content-Type`, `Link`…). The list names those and not the ones that change on each call, which every server, cache and proxy has its own of. An answer without a body has nothing but its headers: there every header counts, but for the usual marks of a call. A redirect that only adds or removes the final `/` of its own address is left out: rules read both addresses alike, and the caller would go round for ever.

**One rule per distinct request, with a condition per field**, on a path written literally: a recording invents no route. A field is left out on evidence only, which is what suggestions ask for, without the benefit of the doubt they give a value seen once. The table is at the top of `src/server/recording/rules.rs`. What the fields do not say (a list, an attribute, a plain text, more fields than a rule may ask for) is asked for by the whole body beside them. Two requests that no field tells apart are then read by the headers with which a caller asks for a form of answer (`Accept`, `Accept-Language`, `SOAPAction`), then by their whole body.

**A credential recognised in a request is not written.** Those in headers are never read. A field of the query or of the body that holds one is asked to be present, never for its value, and a body that holds one is never compared as a whole; two requests that differ by nothing else get the same rule, and the panel counts them, as it counts the requests whose body says more than its fields beside a credential. Nothing marks a credential: it is recognised by the name of what holds it, or by its form (`src/server/recording/secrets.rs`). Masking every value would leave rules that tell nothing apart, so **a credential under a name that is not listed is written**: the panel shows the conditions before anything is saved, and says to read them. A path is written as it is, since a rule needs it: a token in the path is not recognised, and the documentation says so. **What an answer holds is kept as it is**, since the application under test reads it: a token a backend returns is written in the rule. The panel and the documentation say so and ask for test data; replacing personal data and tokens inside the answers is the work of U24.

**Saving is one change of the configuration**, with its backup: the rules are added after those of the service, or replace them, and the service may switch to mock mode in the same change. A recorded rule that the service's own rules would never let answer is left out and counted. The service's rules that relay to the backend, and those that follow them, come after the recorded ones: the recording stands for that backend. Nothing more is recorded while the save goes on, and the calls relayed meanwhile are counted and said; a refused save (too many rules, for instance) keeps the recording. A recording without a rule is never saved, and rules replaced are first copied in a backup, however recent the last one.

## Consequences

- The replay is judged, not assumed: a real backend is recorded, stopped, and every request sent again must get the same status, headers and body (`src/server/recording/tests.rs`); drawn recordings go through the engine that runs the rules (`src/server/recording/rules/tests.rs`).
- A request with something new in it (a date, a random identifier) finds no rule at replay unless the recording showed that this field changes nothing: three requests that differ by it and get one answer are enough. A miss is preferred to a wrong answer.
- A recording is a sequence without time: a backend whose answer changes from one call to the next replays its last answer.
- An answer that differs from the one before by an unlisted header alone (`X-Result`) is not said to have changed: the last one is kept.
- Images, archives and compressed answers are not replayed: a rule holds text.
- A recording lives in memory: a restart, or a change of the service's name or group, forgets it.

## What would change this

- Users who record a session and find that many of their requests get no answer at replay: the evidence asked to leave a field out is then too strict, or the user should choose the fields to ignore before saving.
- A need to replay binary answers: it starts with rules that can hold bytes, not here.
