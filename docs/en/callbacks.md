[Français](../fr/callbacks.md)

# Call back after the answer: webhooks

Many APIs answer "accepted", then call you later: the payment is done, the document is ready. With **callbacks**, a rule answers, then Mimicway makes that call, with the values of the request it answered.

## Write a callback

In the [form of a rule](matching-rules.md), open **"Callbacks (optional)"**, under the response, and click **"+ Callback"**:

![A callback in the form of a rule: POST to the address the request gave, 300 ms after the response, with the number of the payment in its body](screenshots/callbacks-form.png)

- **Address to call**: written whole (`http://localhost:3000/hooks/paid`), or taken from the request (`{{body.callback_url}}`), as many payment APIs do.
- **Wait before it**: counted from the end of the response, or of the callback before it. The response is over once it is on its way: a client that reads slowly may still have its last few hundred kilobytes to receive.
- **Method, headers and body**: the address, the values of the headers and the body are [templates](responses-and-templates.md#variables), as in the response: `{{body.id}}` is a field of the request, and a value computed by the [script](rhai-scripts.md) of the rule, a signature for instance, is there as well. A body in JSON goes with `Content-Type: application/json` when no header says otherwise.

A rule may make several calls ("processing", then "paid"): they leave one after the other, in the order written.

## Try it

This rule of a service `pay` answers 202, then calls the address that the request gives:

```json
"response": {
  "status": 202,
  "headers": [],
  "body": [{ "type": "Template", "template": "{\"id\": \"{{body.id}}\", \"status\": \"accepted\"}" }],
  "callbacks": [
    {
      "url": "{{body.callback_url}}",
      "delay_ms": 2000,
      "headers": [{ "name": "X-Event", "value": "payment.paid" }],
      "body": "{\"id\": \"{{body.id}}\", \"status\": \"paid\"}"
    }
  ]
}
```

```bash
curl http://localhost:7342/pay -d '{"id": "p-42", "callback_url": "http://localhost:3000/hooks/paid"}'
```

Two seconds later, `http://localhost:3000/hooks/paid` receives `{"id": "p-42", "status": "paid"}`.

## See what became of it

Each callback has a line of its own in the [request log](request-log.md), once it is answered or has failed: its mode is "callback", its details give the address, the status of the answer and the body sent. When nothing answered, they say why: nothing listens at this address, no answer in time, an address that is none once the values of the request are in it.

## A scenario with its own callbacks

Each [scenario](scenarios.md) has the callbacks of its own response: "refused" may call back with another body, or not at all. A new scenario starts with those of the usual response, and its card removes them in one click. To give a scenario others, write them in the file of the configuration.

## Requirements and limits

- No requirement: available in every installation, for rules that answer with a mocked response. A [Kafka message](kafka-messaging.md) makes none, nor does the [rule tester](rule-tester-and-conflicts.md).
- A response has at most 5 callbacks, each of 1 MiB at most with an address of 8 KiB at most, and each waits 10 minutes at most. Its server has 10 seconds to answer. Nothing is sent again after a failure, and a redirection is not followed.
- A call that the [chaos mode](responses-and-templates.md#chaos-mode-failures-and-slowness-on-demand) refuses, fails or cuts makes no callback.
- Those that wait are in memory: they are lost when Mimicway stops, or when their service is deleted, renamed or moved. Together, those of all the services hold 32 MiB at most, each counting for 8 KiB at least (some 4,000 small ones); past it, a callback is not sent and the log says so.
- When the administrator lists the allowed targets (`PROXY_ALLOWED_TARGETS`), callbacks obey the list. Without a list, they go anywhere but to link-local addresses and to those where clouds keep their metadata; and once Mimicway serves other machines than its own, an address **that the request gives** cannot be a loopback one (`localhost`, `127.0.0.1`): write such an address in the rule. The other addresses of the machine stay open to it. The [security model](security.md) gives the reasons.
- A callback never calls the management API of a Mimicway. One that reaches a rule with callbacks makes them too, three times over at most: a rule that calls itself stops by itself.
