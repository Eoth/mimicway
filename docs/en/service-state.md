[Français](../fr/service-state.md)

# Answers that change from one call to the next

Many APIs are "start, then ask until it is done": a build runs, then ends; an import fails, then succeeds once corrected; a stream is cut at its first read, and whole at the next. The rules of a service follow this with a **state**: the service is in one at a time, a rule can answer in one state only, and a rule can move the service to another state.

## Write the rules

Every service starts in the state `start`. In the [form of a rule](matching-rules.md), open **"State of the service (optional)"**, under the conditions:

- **Only in the state**: the rule answers when the service is in that state, and its conditions hold. Empty: in every state.
- **Then go to the state**: where the service goes once the rule has answered. Empty: it stays.
- **After how many answers**: 1 by default. With 2, the rule answers twice, and the next call finds the service in the other state.

A state is a name you choose, of 64 characters at most, compared as it is written.

![The three fields of a rule: only in the state "start", then go to "finished", after 2 answers](screenshots/service-state-rule.png)

A build polled until it is finished takes two rules on the same path:

| Rule | Only in the state | Answers | Then go to |
|---|---|---|---|
| `in-progress` | `start` | 202, `{"status": "running"}` | `finished`, after 2 answers |
| `finished` | `finished` | 200, `{"status": "success"}` | |

Calls get 202, 202, 200, and 200 from then on. A third rule on `POST /builds` that goes to `start` runs the build again. When several calls come at the same time, the rule still gives two answers, no more.

A rule counts an answer as soon as it is chosen: a simulated failure, a stream that is cut or a relay whose backend does not answer count as well.

In the file of the configuration, or in an export:

```json
"state": { "only_in": "start", "go_to": "finished", "after": 2 }
```

## See the state, and change it

- **The page of the service** shows the state as soon as one of its rules speaks of one. "Refresh the state" reads it again, the list sets another one, and "Back to the start" returns to `start`.
- **The [request log](request-log.md)** writes after the name of the rule the state each call found: `in-progress [start]`.
- **The [rule tester](rule-tester-and-conflicts.md)** says whether the state a call found lets the rule answer.
- **A [template](responses-and-templates.md)** reads it as `{{state}}`: the state in which the call was answered, before the rule moves the service.
- **The API** reads it and sets it, to prepare a test:

```bash
curl http://localhost:7342/api/services/builds/state
curl -X PUT http://localhost:7342/api/services/builds/state \
  -H 'Content-Type: application/json' -d '{"state": "start"}'
```

![The page of a service in the state "finished", with the buttons to refresh the state and to go back to the start](screenshots/service-state-page.png)

## Requirements and limits

- No requirement: available in every installation, for services in mock mode.
- The state is held in memory. It goes back to `start` when Mimicway restarts, when the service changes (its rules included), and when the whole configuration is replaced.
- There is one state per service, shared by all its clients: two test runs at the same time against the same service move the same state. Give each run its own service.
- A call refused before the rule answers, past its [limit of calls](responses-and-templates.md#chaos-mode-failures-and-slowness-on-demand) or for a [time](frozen-time.md) that cannot be read, does not count as an answer.
- The rules that speak of a state do not answer [Kafka messages](kafka-messaging.md).
