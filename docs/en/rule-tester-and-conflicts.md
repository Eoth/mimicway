[Français](../fr/rule-tester-and-conflicts.md)

# Rule tester and conflict detection

Two quality aids built into the [rule](matching-rules.md) editor, against the two most frequent traps when configuring rules: "why does my rule not match?" and "why does another rule answer instead of mine?".

## The rule tester: check against real traffic

While you create or edit a rule, **"Test against a real request"** checks the draft against a **request Mimicway really received** recently (from the [request log](request-log.md)), without saving the rule first or sending a new request.

For each condition of the rule, the result says whether it matched and, above all, **why**. A typical case: you set a condition on a "query parameter" (`?key=value`) while the value was really in a "path parameter" of the URL (`{key}`). Without help, the rule just did not match, with no clue. The tester spots this kind of mix-up and says so ("`key` was not found as a query parameter, but it is present as a path parameter in this request").

![The rule tester with its per-condition detail and a hint](screenshots/rule-tester-hint.png)

### Catch a broken script before saving

When your rule holds a [Rhai script](rhai-scripts.md), the tester really runs it against the selected request (only when the rule matches it, as in production). When a script fails, for instance because it calls a function that does not exist, an explicit message gives the exact error.

This matters because once the rule is saved, a script error **never blocks the response**: the request is still served, with an empty result for the failing script, and nothing visible for whoever receives the response. The tester is where such a problem becomes visible again, before saving; see [Rhai scripts: when a script fails](rhai-scripts.md#when-a-script-fails).

![The rule tester showing a clear error after a call to a Rhai function that does not exist](screenshots/rule-tester-script-error.png)

### See what a script really produced, even without error

A script can run **without any error** and still produce something other than what you expected: a misspelled key, or a nested field that does not behave like a JSON path (see [Rhai scripts: pick a whole object from a list](rhai-scripts.md#use-case-pick-a-whole-object-not-just-a-value-from-a-list)). With no error to report, nothing would point to it.

For each script that runs without error, the tester therefore shows **the result it really produced**: each template variable it makes available (`{{script}}`, or `{{script.field}}` for each field of the returned map), with its exact value. It is the most reliable way to notice that a key you meant to use does not exist, or that a field you thought held a simple value holds a whole JSON block.

### See the response headers as they will be sent

When the rule matches and answers itself (it is not a proxy rule), the tester also lists its response headers as they would be sent for the selected request, with their [templates](responses-and-templates.md#templates-in-response-headers) rendered: a `Location` built from `{{header.host}}` and `{{path.job}}` shows the address the client would get. `{{seq}}` gives 0 there: a test reads no call counter and moves none.

### Replay a problem report

The log and the tester both copy a **problem report**, a text to paste in a ticket: from the log, with ["Why this answer"](request-log.md#why-this-answer); from the tester, with "Copy a report" under the result, for the rule as it is saved, not for the draft.

Whoever receives the ticket opens the tester of any rule, on any instance, unfolds **"Replay a problem report"** and pastes the whole text. The rule of the report is judged again on the request of the report, condition by condition. Neither the service nor the request needs to exist there, and nothing is saved.

## The conflict detector: a warning when you save

Mimicway applies the **first rule that matches** a request (see [Matching rules](matching-rules.md)), so the order of the list matters. With many rules, it is easy to add one that, unintentionally, is **hidden** by a more general rule placed before it (or the reverse).

Each time a rule is saved (created or edited), Mimicway compares the draft with the service's other rules and shows a warning when one of them can **never trigger**: every request it accepts is already taken by a rule placed before it. Two rules that only share some requests raise nothing: a specific rule placed before a general fallback is the usual way to write one, and the order already decides which one answers.

![Rule conflict warning shown when saving](screenshots/rule-conflict-warning.png)

The warning **never blocks**: two choices are always offered,

- **Save anyway**, when the hidden rule is kept on purpose (switched on later by moving it up, for instance),
- **Edit the rule**, to review it before saving.

## Requirements and limits

- No requirement: available in every installation.
- The tester can only check your draft against requests that **already went through** Mimicway and are kept in the log. If none fits yet, send one (with `curl`, Postman or the application under test) and come back to the tester.
- A request relayed by a service in proxy mode (see [Services and routing](services.md)) has no details kept in the log, so as not to slow that path down: the tester says that no details are available for those entries.
- The tester only runs scripts when the rule matches the selected request and its action is "Mock": as in production, the script of a "Proxy" rule never runs.
- Conflict detection compares rules two by two. It is exact for equality, `contains`, presence and plain-text patterns, OR conditions included; with a real regular expression it only recognizes the same pattern. It never raises a false alarm, at the cost of missing a rule hidden by several rules together, or by a regular expression written differently: a warning you see deserves trust.
- The detection is **informative only**: it never changes the actual order of evaluation or the behavior of rules.
