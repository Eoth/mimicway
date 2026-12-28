[Français](../fr/frozen-time.md)

# Freeze or shift the time of the responses

A response that says today's date changes every day: a test that compares it with a saved copy fails the next morning, and nobody can test the end of a month before it comes. Mimicway can answer **as if it were another time**, for one request or for a whole service.

## Say the time

| Written | Meaning |
|---|---|
| `2026-12-31T10:00:00Z` | Always this instant. An offset is read too (`+02:00`); without one, the time is in UTC. |
| `2026-12-31` | Always this day, at midnight UTC. |
| `+2d`, `-1h30m` | The real time, two days later, or an hour and a half earlier. The units are `d`, `h`, `m` and `s`, in that order. |

**For one request**, in one of these places, read in this order:

```bash
curl -H 'X-Mimicway-Time: 2026-12-31T10:00:00Z' http://localhost:7342/bank/payments/7
curl 'http://localhost:7342/bank/payments/7?mimicway-time=2026-12-31'
curl -b 'mimicway-time=2026-12-31' http://localhost:7342/bank/payments/7
```

Nothing changes on the server: two test runs live at two different times at the same moment.

**For a whole service**, in its form: **"Time of the responses (optional)"**. The page of the service then shows it. A request that says its own time still gets it; `X-Mimicway-Time: +0s` gives the real one.

## What follows this time

- The variables `{{now_iso}}`, `{{now_ms}}` and `{{now_epoch}}` of the [templates](responses-and-templates.md), in the body, the headers and the events of a stream.
- The functions `now_iso()`, `now_ms()`, `year()`, `date_now()`, `date_past()` and `date_future()` of the [scripts](rhai-scripts.md).
- The fake dates (`fake.DatePast`, `fake.DateFuture`, `fake.TimestampMs`), counted from it.

The same request at the same frozen time gets the same bytes, unless its response draws something at random: a `{{uuid}}`, a fake name, `{{seq}}`, which counts the calls. For fake data, [give a seed](responses-and-templates.md): the value no longer changes.

## Requirements and limits

- No prerequisite: available in every installation, for the rules that answer with a mocked response. A call relayed to the real service carries the header as it came, and the real service does what it wants with it.
- A date is from 1970 to 9999. A request whose time cannot be read gets a `400` that says so, rather than a response at the wrong time.
- Delays, the [request log](request-log.md) and the `Date` header that the server adds keep the real time.
- In an address, `+` must be written `%2B`; a duration without a sign goes forward, so `?mimicway-time=2d` is `+2d`.
- [Kafka messages](kafka-messaging.md) follow the time of their service. The items of a [collection](collections.md) hold what was sent, whatever the time.

In the configuration file, or in an export, the key of the service is `clock`:

```yaml
clock: 2026-12-31T10:00:00Z
```
