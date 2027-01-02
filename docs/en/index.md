[Français](../fr/index.md)

# Mimicway user guide

Mimicway mocks or relays ("proxies") HTTP calls to a real service: test an application without depending on a real backend, or replay precise scenarios (errors, slowness, particular data) on demand. Everything is driven from a web interface, without restarts.

This page is a **quick overview**: a line or two per feature, with a link to the page that explains how to use it. If you are new to Mimicway, read this list once to know what exists, then come back to the detailed pages when needed.

> These pages are for the people who use and test with Mimicway (QA, developers, business analysts). Installation and configuration are in the [README](../../README.md), the architecture in [ARCHITECTURE.md](../../ARCHITECTURE.md); the security model is in [security.md](security.md).

![The Mimicway home screen with the list of services](screenshots/home-service-list.png)

## Start with the tutorial

New to Mimicway? **Start the tutorial**, on an empty home screen, or **Tutorial** in the top bar opens a panel that walks through a first mock in five steps: create a service, call it, add a rule with a condition, see the answer change, read the request log. The panel does each step and shows, with an outline, where the result stands on the page; everything works with the keyboard.

![The tutorial at its third step, above the service whose rule it just added](screenshots/tutorial.png)

It works on a demo service it creates, never on one of yours, and offers to delete it when you close the panel. Closed before the end, it reopens where it stopped. **Never offer the tutorial again** removes it from the home screen and from the top bar of this browser; clearing the site's data in the browser brings it back.

## Services and routing

| Feature | In short |
|---|---|
| [Services and routing](services.md) | Each mocked service has its own URL (`/my-service/...`), with the address of the real backend, whether the mock is on, and the API type (REST or SOAP). |
| [Starting from an API description](api-description.md) | An OpenAPI or Swagger document, or a WSDL, becomes a service with its rules, whose answers follow the schemas of the document. |
| [Service groups](groups.md) | Gather related services (all the services of a team, for instance) under one URL prefix, with rights per group. |
| [Availability check](availability-check.md) | A button that checks whether the real backend can be reached over the network, without ever sending it a real request. |

## Rules and mocked responses

| Feature | In short |
|---|---|
| [Matching rules](matching-rules.md) | A service can hold several rules: each sets an HTTP method, a sub-path and conditions (on parameters, headers, body…) that decide which response to send. |
| [Answers that change from one call to the next](service-state.md) | A service moves from one state to another as it answers: a task in progress for two calls, then finished. |
| [A service that keeps what is created in it](collections.md) | Create, read, change and delete items, kept in memory, with no rule written. |
| [Answer from a table of test data](data-tables.md) | Paste a spreadsheet: one rule answers with the row the request asks for. |
| [Another answer for the test that asks for it](scenarios.md) | A rule holds several named answers, and each request says which one it wants. |
| [Call back after the answer: webhooks](callbacks.md) | A rule answers "accepted", then Mimicway calls the address the request gave, with its values. |
| [Test an application that calls a language model](language-model.md) | A pack to import answers in place of the model: streamed, the same text for the same question, its failures on demand. |
| [Switch several services at once: situations](situations.md) | "The bank is down": one click gives several rules, across services, the scenario they have for it. |
| [Freeze or shift the time of the responses](frozen-time.md) | A request, or a service, says what time it is: dates no longer make a test fail the next day. |
| [Responses and templates](responses-and-templates.md) | Build the response (JSON or XML) in a visual editor, with fake data (names, addresses…) and simulated failures and slowness (chaos mode). |
| [Rhai scripts](rhai-scripts.md) | For advanced cases: a short script computes values (dates, random or stable numbers, UUIDs…) that the response reuses. |
| [Rule tester and conflict detection](rule-tester-and-conflicts.md) | Check that a rule works against a real request already received, and get a warning when a new rule may conflict with an existing one. |

## Monitoring and diagnosis

| Feature | In short |
|---|---|
| [Request log](request-log.md) | The latest requests Mimicway received, in the interface: see why a rule matched, or did not. |
| [Check what the application called](verify-calls.md) | A test asserts that the application made a call, how many times and with what, in Java or JavaScript. |
| [Record and replay](record-and-replay.md) | For a service in proxy mode: record a session with the real service, then give the same answers to the same requests without it. |
| [Traffic observation and rule suggestions](traffic-observation.md) | For a service in pure proxy mode: observe real traffic (on demand) and get mock rules suggested from the calls actually seen. |

## Backups and administration

| Feature | In short |
|---|---|
| [Backups and restore](backups-and-restore.md) | The configuration is backed up before each change; an earlier state is restored in one click. |
| [Who changed what](audit-log.md) | Every change of the mocks, with its author, its time and the lines that differ; exported as JSON lines. |
| [Mocks written as files](mocks-as-files.md) | Mocks reviewed and versioned with the application: Mimicway reads them from a directory, follows its changes, and a command checks them in CI. |
| [Administration (import, export, reset, dark mode, language)](administration.md) | Export or import the whole configuration as a file, reset everything, switch theme and language. |

## Security and integrations

| Feature | In short |
|---|---|
| [Authentication](authentication.md) | Optional: Mimicway can require a login, through your identity provider, with different rights per user and group. |
| [Kafka messaging](kafka-messaging.md) | Optional: beyond HTTP, Mimicway can also answer Kafka messages (needs a build that includes it). |
| [Raw TCP mocks](raw-tcp.md) | Optional: stand in for a server that speaks a simple binary protocol, one fixed answer per message (needs a build that includes it). |
| [The API in six steps](api-tour.md) | Everything the interface does, scripted with `curl`: a mocked service, a condition, a forwarded rule, the request log. |
| [The security reviewer's file](security-review.md) | The questions a security team asks before approving a tool, each with its answer and its proof. |
| [Security model](security.md) | What Mimicway exposes, what it connects to, what it trusts, and how to harden a deployment. |
