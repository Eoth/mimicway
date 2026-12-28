[Français](../fr/request-log.md)

# Request log

**"Logs"** in the navigation bar opens the history of the latest requests Mimicway received, across all services. It shows what the application under test really sent, and helps diagnose a rule that does not trigger as expected.

![The request log listing the latest calls received by a service](screenshots/request-log-list.png)

## What an entry shows

- The date and time of the request, its method and path.
- The service, and the mode it was handled in: mocked, proxied, or no matching rule.
- The rule that answered, when one did, and the status sent back.
- A request that got no answer from a rule nor a target is there too: `refused` when Mimicway answered before reading its rules (a body over 10 MiB), `abandoned`, without a status, when the client went away first.
- A [callback](callbacks.md) that a rule made has a line of its own: the address called, the status of its answer, and in the details the body sent, or why nothing answered.

Each entry is one line, which wraps on a narrow screen, down to a phone held upright: a long path or target is cut on its line and shown whole in the details, and the details button stays in view.

The details button opens the same information for one entry. Behind it, Mimicway also keeps the request itself (headers, query and path parameters, body) when it is available (see "Limits" below): that capture is what the [rule tester](rule-tester-and-conflicts.md) replays against a draft rule.

![Details of a log entry: method, path, mode and matching rule](screenshots/request-log-detail.png)

## Why this answer

In the details of an entry, **"Why this answer"** says it in words: the rule that answered, as a sentence, and what each of its conditions found in the request. When no rule answered, it names **the nearest one** and shows what kept it from answering, with the value the request held: a parameter `plan` at `free` where the rule asks for `vip`, for instance.

![Why no rule answered: the nearest rule and the condition that failed](screenshots/request-log-why.png)

The verdict is computed when you ask, from the request the log kept and the rules as they are now: a rule changed, renamed or deleted since is said to be so. The log does not keep everything: a condition on the value of a header, when that value is a credential, or on a body cut in the log, reads "cannot be checked" rather than a guess.

**"Copy a report"** copies a text to paste in a ticket: the request, the verdict of each condition, the rule and the version of Mimicway. Nothing is sent. The credentials of the headers are not in it, neither those of the request nor those the rule holds; a credential in an address or a body is, as in the log: read the text before you paste it. Another instance [replays it](rule-tester-and-conflicts.md#replay-a-problem-report), without the service or the request.

## From a request without a rule to a rule

A request that no rule took is marked "no-rule", and its line has a button **"Create a rule"**: the rule form opens on the service, filled with the method and the path of the request, `/` when it asked for the root of the service. Save it as it is and the next request gets a 200; the answer, and the conditions if it should not answer every request on that path, are written in the form as for any rule.

The page of a service says **how many requests each of its rules took**, so that a rule that never answers is seen, and how many found no rule, with a button that opens the log on them. The counts go on past the 200 entries of the log. They start when Mimicway does, or when the configuration is replaced as a whole (import, restored backup, reset); a rule that changes name, or whose service changes name or group, starts again at zero. **"Clear the log"** sets them all back to zero with the entries, for every service you can access and everyone who uses them, whatever the filters: clear it, replay the application's tests, and the rules left at "No request yet" are those the tests do not need.

## Filters

Above the list, the entries can be narrowed by service, mode, status, period (the last minute, five minutes or hour) and a text the path holds. The button "Clear" says how many filters are set and removes them all. The filters stay set while the page is open: leaving the log, to change the rule of the service it shows for instance, and coming back keeps them. They are never written to the browser's storage, since a path can hold an identifier, and a reload of the page forgets them. The Kafka message log keeps its own filters the same way.

## A response sent as server-sent events

A request answered with [server-sent events](responses-and-templates.md#server-sent-events-a-response-sent-event-by-event) is logged once, when its stream opens, and its entry fills as the stream goes. Its details say how many of the rule's events were sent and how the stream stands: still open, ended after its last event, cut by its rule, or left by the client before the end; below come the events sent, in order, with their name and data. When their data would exceed the size of a logged body (`REQUEST_LOG_MAX_BODY_SIZE`), the next events are counted but not kept.

## Requirements and limits

- No requirement: available in every installation, filled as soon as a request arrives.
- Only the **200 most recent requests** are kept, or up to 10,000 with `REQUEST_LOG_MAX_ENTRIES` (the log is not a permanent history); older ones are dropped. For a test that asserts a call, see [Check what the application called](verify-calls.md).
- A large body is truncated in the log beyond a set size (`REQUEST_LOG_MAX_BODY_SIZE`, 16 KiB by default); the other details (method, headers, parameters) are always complete.
- Credentials are never kept: the values of `Authorization`, `Cookie`, `Set-Cookie`, API-key headers and any header listed in `REDACT_HEADERS` are shown as `[redacted]`.
- A request relayed by a service in proxy mode (no rule evaluated) has no details kept, so as not to slow that path down: only the fact that the call happened is logged.
- With authentication on, each user only sees the entries of the services they can access, and only clears those.
- The entries of a service go with it when it is deleted, renamed or moved to another group, or when its group is renamed or deleted, and all of them go when the configuration is replaced as a whole: a service created later under the same name does not show them.
