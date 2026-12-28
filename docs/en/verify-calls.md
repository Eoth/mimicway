[Français](../fr/verify-calls.md)

# Check what the application called

A mock says what the application receives. A test often has to know what the application **sent** as well: was the payment asked for, once, with the right amount? `POST /api/verify` looks for calls in the [request log](request-log.md) and compares their number with the one you expect.

## In a test

Three steps: [start again](#start-again-between-two-tests), run the application, check. These two examples run as they are against [examples/payment-flow.json](../../examples/payment-flow.json), imported in Mimicway; `placeOrder` is the place of your application.

With Java and JUnit 5:

```java
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpRequest.BodyPublishers;
import java.net.http.HttpResponse.BodyHandlers;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

class PaymentTest {
    static final String MIMICWAY = "http://localhost:7342";
    final HttpClient http = HttpClient.newHttpClient();

    @BeforeEach
    void startAgain() throws Exception {
        send("POST", "/api/runtime/reset", "");
    }

    @Test
    void anOrderIsPaidOnce() throws Exception {
        placeOrder(42);

        verifyCalls("""
            {
              "method": "POST",
              "path": "/payments/payments",
              "conditions": {"all_of": [
                {"source": {"type": "JsonPointer", "key": "/amount"}, "operator": {"type": "Eq", "value": "42"}}
              ]},
              "count": 1
            }
            """);
    }

    void verifyCalls(String expectation) throws Exception {
        String verdict = send("POST", "/api/verify", expectation);
        assertTrue(verdict.contains("\"verified\":true"), verdict);
    }

    /** Stands for the application under test: it calls the payment API, which Mimicway mocks. */
    void placeOrder(int amount) throws Exception {
        send("POST", "/payments/payments", "{\"amount\": " + amount + "}");
    }

    String send(String method, String path, String json) throws IOException, InterruptedException {
        var request = HttpRequest.newBuilder(URI.create(MIMICWAY + path))
            .header("Content-Type", "application/json")
            .method(method, BodyPublishers.ofString(json));
        return http.send(request.build(), BodyHandlers.ofString()).body();
    }
}
```

With JavaScript, here with the test runner of Node:

```js
import assert from 'node:assert/strict';
import { beforeEach, test } from 'node:test';

const MIMICWAY = 'http://localhost:7342';

const send = (method, path, json) =>
  fetch(MIMICWAY + path, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: json && JSON.stringify(json),
  });

async function verifyCalls(expectation) {
  const verdict = await (await send('POST', '/api/verify', expectation)).json();
  assert.ok(verdict.verified, verdict.message ?? verdict.error);
}

// Stands for the application under test: it calls the payment API, which Mimicway mocks.
const placeOrder = (amount) => send('POST', '/payments/payments', { amount });

beforeEach(() => send('POST', '/api/runtime/reset'));

test('an order is paid once', async () => {
  await placeOrder(42);

  await verifyCalls({
    method: 'POST',
    path: '/payments/payments',
    conditions: {
      all_of: [{ source: { type: 'JsonPointer', key: '/amount' }, operator: { type: 'Eq', value: '42' } }],
    },
    count: 1,
  });
});
```

## What to ask

| Field | Meaning |
|---|---|
| `method` | Any method when left out |
| `path` | The path as the application calls it, name of the service included: `/payments/payments/{id}/capture`. `{id}` stands for one segment, `*` at the end for all the rest. Any path when left out |
| `service`, `group` | The calls of this service only. The name is needed with its group, when it has one |
| `conditions` | Those of a [rule](matching-rules.md), all of `all_of` and one of `any_of`: a header, a parameter, a field of the body |
| `count` | The exact number of calls, `0` for "never called" |
| `at_least`, `at_most` | A minimum, a maximum, or both |

Without a number, one call is enough. A mistake that would make "never called" true is refused with a 400 or a 422: a field or a service that does not exist, those of a condition included, a `null`, a method misspelled, a path that no service in reach answers or that no call could have (`{id}.json`, a `*` before the end), a JSON pointer without its `/`, an XPath that is more than names of elements.

A condition reads a call as a rule does: of a parameter sent twice it reads the last value, and a header that is not made of ASCII text is absent.

## Read the answer

The answer is a 200 whether the check holds or not: `verified` says which, and `message` says it in one sentence, made for the message of your assertion. Too few calls, and it names the nearest ones:

```json
{
  "verified": false,
  "message": "Calls expected: exactly 1; found: 0. Nearest calls: POST /payments/payment (404).",
  "found": 0,
  "undecided": 0,
  "dropped": 0,
  "calls": [],
  "nearest": [{ "method": "POST", "path": "/payments/payment", "status": 404, "service_name": "payments", … }]
}
```

**`verified` is true only when it is certain.** The log does not keep everything, and a test must not pass on what nobody checked:

- `undecided` counts the calls of this method and path whose condition cannot be checked: the body was cut in the log, the header is a credential, the call was relayed without being read, its body has not come yet, or a regular expression would read more than 64 KiB. So is a call read for a path parameter that neither `path` nor the service names.
- `dropped` counts the calls that left a full log since it was last cleared: "exactly 1" and "at most 1" can then no longer be told, "at least 1" still can.

## Start again between two tests

`POST /api/runtime/reset` puts the services back as they were before their first call: the request log and its counts, the [state](service-state.md) of each service, its [collections](collections.md), its call limits, `{{seq}}`, and the [situations](situations.md) that are on. A call still being answered belongs to what was before: it is forgotten too. The services and their rules do not change, nor does what is being observed or recorded. A [callback](callbacks.md) that was waiting still leaves. With authentication on, the reset is that of the services the caller can access.

## Several test runs at once

Starting again does it for everybody. When runs share an instance, do not reset: have the application send a header or a parameter of the run, and add it to the conditions.

## Requirements and limits

- No requirement: available in every installation. With authentication on, a user checks the calls of the services they can access.
- The log holds the 200 latest calls, up to 10,000 with `REQUEST_LOG_MAX_ENTRIES`, and 16 KiB of each body, or more with `REQUEST_LOG_MAX_BODY_SIZE`. Multiply the two for the memory it may take.
- A call counts as soon as it reaches its service, even while it waits for its answer, and even when the application gives up before it: its status is then 0. An application that calls in the background may not have called yet: wait for the sign that it has finished, or check again.
- A call that reaches no service is not in the log: an unknown service, a path with `..`, an `OPTIONS` (Mimicway answers it itself, for browsers, and a check that asks for one is refused), and a call refused with a 503 because too many are in progress (`MAX_REQUESTS_IN_FLIGHT`). Nor are Kafka messages.
- A [callback](callbacks.md) does not count, since Mimicway makes it; one sent to a service of the same instance is a call of that service, and counts there.
- A check has at most 20 conditions, reads no [table](data-tables.md), and is given up after 5 seconds; two run at once, the next ones wait.
