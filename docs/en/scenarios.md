[Français](../fr/scenarios.md)

# Another answer for the test that asks for it

A test of an error needs the mock to answer an error: a refused payment, a service that takes 30 seconds. Editing the rule for that breaks the other tests that use the same instance at that moment. With **scenarios**, a rule holds several answers, each under a name, and every request says which one it wants.

## Write the scenarios

In the [form of a rule](matching-rules.md), open **"Scenarios (optional)"**, under the response, and click **"+ Scenario"**. The new card starts as a copy of the usual response, shown beside it, without its delay nor its [chaos mode](responses-and-templates.md): give it a name, then change the status, the delay, the headers or the body.

![The scenarios of a rule, side by side: the usual response, the scenario "refused" that answers 402, and the scenario "timeout" that answers 504 after 300 ms](screenshots/scenarios-form.png)

The body is written as in the [advanced template](responses-and-templates.md): `{{path.id}}` is replaced in it.

## Ask for one

A request names its scenario in one of these places, read in this order:

| Where | Example | When it helps |
|---|---|---|
| A header | `X-Mimicway-Scenario: refused` | The test calls the API itself, or drives a browser with a tool that adds a header to every call of the page. |
| The address | `?mimicway-scenario=refused` | The address of the API is a setting of the test. |
| A cookie | `mimicway-scenario=refused` | The page and the API it calls have the same address, behind one reverse proxy for instance. A page of another address does not send its cookies to Mimicway: use the header. |

```bash
curl http://localhost:7342/bank/payments/7                                       # 200, the usual response
curl -H 'X-Mimicway-Scenario: refused' http://localhost:7342/bank/payments/7     # 402
```

Nothing changes on the server: two test runs get different scenarios at the same time. To switch the rules of several services together, gather their scenarios in a [situation](situations.md).

A request that names no scenario gets the usual response, and so does one whose scenario the rule does not have. The same name can then go with every call of a test: only the rules that have it answer differently.

The scenario changes the response alone. The rule is chosen as before, by its method, its sub-path, its conditions and its [state](service-state.md), and its script runs.

## See which one answered

The details of a request in the [request log](request-log.md) give the scenario it was answered with. The list of the rules names the scenarios of each.

In the file of the configuration, or in an export:

```json
"scenarios": [{ "name": "refused", "response": { "status": 402, "headers": [], "body": [] } }]
```

## Requirements and limits

- No requirement: available in every installation, for rules that answer with a mocked response. A rule that relays to the real service has no scenario.
- A rule has at most 20 scenarios. A name has from 1 to 64 letters without accent, digits, dots, hyphens or underscores, and is compared as it is written: `Timeout` is not `timeout`.
- The first name found is the one that counts: a header with a name the rule does not have gives the usual response, whatever the cookie says.
- A body in several parts, or a [stream of events](responses-and-templates.md), is copied and kept as it is in a scenario; the card can only replace it with a text.
- [Kafka messages](kafka-messaging.md) get the usual response, and so do the requests that a [collection](collections.md) answers.
