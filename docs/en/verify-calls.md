[Français](../fr/verify-calls.md)

# Check what the application called

A mock says what the application receives. A test often has to know what the application **sent** as well: was the payment asked for, once, with the right amount? `POST /api/verify` looks for calls in the [request log](request-log.md) and compares their number with the one you expect.

## In a test

Mimicway comes with two small clients, for Java and for JavaScript, which load the mocks, [start again](#start-again-between-two-tests) and check. Copy their source files into your tests: they need nothing beyond the test framework. The examples run as they are against [examples/payment-flow.json](../../examples/payment-flow.json); `placeOrder` is the place of your application.

### Java and JUnit

Copy [`Mimicway.java`, `Calls.java` and `MimicwayExtension.java`](../../helpers/java/src/main/java/io/github/eoth/mimicway/) (Java 11 or later, JUnit 5 or 6). The extension loads the mocks once, and starts again before each test:

```java
import static io.github.eoth.mimicway.Calls.to;

import io.github.eoth.mimicway.MimicwayExtension;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpRequest.BodyPublishers;
import java.net.http.HttpResponse.BodyHandlers;
import java.nio.file.Path;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.extension.RegisterExtension;

class PaymentTest {
    @RegisterExtension
    static final MimicwayExtension mimicway =
        MimicwayExtension.at("http://localhost:7342").loading(Path.of("payment-flow.json"));

    @Test
    void anOrderIsPaidOnce() throws Exception {
        placeOrder(42);

        mimicway.verify(to("POST", "/payments/payments").withJson("/amount", 42).times(1));
    }

    /** Stands for the application under test: it calls the payment API, which Mimicway mocks. */
    void placeOrder(int amount) throws Exception {
        var request = HttpRequest.newBuilder(URI.create(mimicway.url() + "/payments/payments"))
            .header("Content-Type", "application/json")
            .POST(BodyPublishers.ofString("{\"amount\": " + amount + "}"));
        HttpClient.newHttpClient().send(request.build(), BodyHandlers.discarding());
    }
}
```

With [Testcontainers](https://testcontainers.com/), add `MimicwayContainer.java`, and the class starts an instance of its own:

```java
    static final MimicwayContainer container = new MimicwayContainer("ghcr.io/eoth/mimicway:0.6.0");

    @RegisterExtension
    static final MimicwayExtension mimicway =
        MimicwayExtension.with(container::started).loading(Path.of("payment-flow.json"));
```

### JavaScript

Copy [`mimicway.mjs`](../../helpers/js/mimicway.mjs) (Node 20 or later). With the test runner of Node:

```js
import { before, beforeEach, test } from 'node:test';
import { Mimicway, calls } from './mimicway.mjs';

const mimicway = new Mimicway('http://localhost:7342');

// Stands for the application under test: it calls the payment API, which Mimicway mocks.
const placeOrder = (amount) =>
  fetch(`${mimicway.url}/payments/payments`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ amount }),
  });

before(() => mimicway.load('payment-flow.json'));
beforeEach(() => mimicway.reset());

test('an order is paid once', async () => {
  await placeOrder(42);

  await mimicway.verify(calls('POST', '/payments/payments').withJson('/amount', 42).times(1));
});
```

With another runner, only the first line changes:

- Vitest: `import { beforeAll as before, beforeEach, test } from 'vitest';`
- Playwright: `import { test } from '@playwright/test'; const { beforeAll: before, beforeEach } = test;`

These runners play several test files at the same time, and each file would start the others again. Files that share an instance run one at a time: `node --test --test-concurrency=1`, `vitest --no-file-parallelism`, `playwright test --workers=1`. Otherwise, a check that comes after another file has started again is refused, and says so.

### Another language

Three calls do the same: `PUT /api/config` with the exported file, `POST /api/runtime/reset`, then `POST /api/verify`, whose answer has the sentence of the failure:

```sh
curl -s http://localhost:7342/api/verify -H 'Content-Type: application/json' -d '{
  "method": "POST",
  "path": "/payments/payments",
  "conditions": {"all_of": [
    {"source": {"type": "JsonPointer", "key": "/amount"}, "operator": {"type": "Eq", "value": "42"}}
  ]},
  "count": 1
}'
```

On an instance with authentication, the three want an [API token](authentication.md#api-tokens): `Mimicway.at(url).withToken(token)` in Java, `new Mimicway(url, { token })` in JavaScript. Replacing the configuration takes an admin token.

## What to ask

| Field | Meaning |
|---|---|
| `method` | Any method when left out |
| `path` | The path as the application calls it, name of the service included: `/payments/payments/{id}/capture`. `{id}` stands for one segment, `*` at the end for all the rest. Any path when left out |
| `service`, `group` | The calls of this service only. The name is needed with its group, when it has one |
| `conditions` | Those of a [rule](matching-rules.md), all of `all_of` and one of `any_of`: a header, a parameter, a field of the body |
| `count` | The exact number of calls, `0` for "never called" |
| `at_least`, `at_most` | A minimum, a maximum, or both |
| `reset` | The number that `POST /api/runtime/reset` answered: the check is refused with a 409 when the calls of its services were forgotten since, by another test, an import or a cleared log. The clients send it |

Without a number, one call is enough. A mistake that would make "never called" true is refused with a 400 or a 422: a field or a service that does not exist, those of a condition included, a `null`, a method misspelled, a path that no service in reach answers or that no call could have (`{id}.json`, a `*` before the end), a JSON pointer without its `/`, an XPath that is more than names of elements.

A condition reads a call as a rule does:

- Of a parameter or a header sent twice it reads the last value, of a form field the first, and of an XML element repeated the first, with its spaces.
- A header that is not made of ASCII text is absent.
- "Equals" compares a number of a JSON body by its value: `42.50`, `42.5` and `4.25e1` are the same. Anywhere else, in a text, a form, a parameter or an XML body, it compares the text: `42.50` is not `42.5`.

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

- `undecided` counts the calls of this method and path whose condition cannot be checked: the body was cut in the log, the header is a credential, the call was relayed without being read, its body has not come yet, a field is asked of a form sent in parts (`multipart/form-data`), or a regular expression would read more than 64 KiB. So is a call read for a path parameter that neither `path` nor the service names.
- `dropped` counts the calls that left a full log since it was last cleared: "exactly 1" and "at most 1" can then no longer be told, "at least 1" still can.

## Start again between two tests

`POST /api/runtime/reset` puts the services back as they were before their first call: the request log and its counts, the [state](service-state.md) of each service, its [collections](collections.md), its call limits, `{{seq}}`, and the [situations](situations.md) that are on. A call still being answered belongs to what was before: it is forgotten too, though what it writes in a collection once the services are back stays there. The services and their rules do not change, nor does what is being observed or recorded. A [callback](callbacks.md) that was waiting still leaves. With authentication on, the reset is that of the services the caller can access.

The answer, `{"reset": 12}`, is the number to give to the checks that follow.

## Several test runs at once

Starting again does it for everybody. When runs share an instance, do not reset: have the application send a header or a parameter of the run, and add it to the conditions.

## Requirements and limits

- No requirement: available in every installation. With authentication on, a user checks the calls of the services they can access.
- The log holds the 200 latest calls, up to 10,000 with `REQUEST_LOG_MAX_ENTRIES`, and 16 KiB of each body, or more with `REQUEST_LOG_MAX_BODY_SIZE`. Multiply the two for the memory it may take.
- A call counts as soon as it reaches its service, even while it waits for its answer, and even when the application gives up before it: its status is then 0. An application that calls in the background may not have called yet: wait for the sign that it has finished, or check again.
- A call that reaches no service is not in the log: an unknown service, a path with `..`, an `OPTIONS` (Mimicway answers it itself, for browsers, and a check that asks for one is refused), and a call refused with a 503 because too many are in progress (`MAX_REQUESTS_IN_FLIGHT`). Nor are Kafka messages.
- The calls of a service go with its name: renaming it, or its group, forgets them.
- With an [abuse limit](security.md) of 1,200 calls that change something at once, then 20 a second (`API_WRITES_PER_MINUTE`), a reset and a check being two of them, a very fast series of tests gets a 429: raise it for the instance of the tests.
- A [callback](callbacks.md) does not count, since Mimicway makes it; one sent to a service of the same instance is a call of that service, and counts there.
- A check has at most 20 conditions, reads no [table](data-tables.md), and is given up after 5 seconds; two run at once, the next ones wait.
