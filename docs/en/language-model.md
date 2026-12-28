[Français](../fr/language-model.md)

# Test an application that calls a language model

Such tests pay for each call, wait for it, and get a different answer each time. The pack [language-model.json](../../examples/language-model.json) answers in place of the model: at once, the same text for the same question, and its failures on demand. It speaks the chat format that most providers accept (`/chat/completions`), streamed or not.

## Point the application at it

1. Import [examples/language-model.json](../../examples/language-model.json) with the **Import** button (see [Administration](administration.md)).
2. In the settings of the application, or of its client library, replace the address of the provider, often called "base URL", with this one. Any API key is accepted.

```
http://localhost:7342/dha3h/model/v1
```

```bash
curl http://localhost:7342/dha3h/model/v1/chat/completions \
  -d '{"model": "mock-large", "seed": 1, "stream": true, "messages": [{"role": "user", "content": "What is a mock?"}]}'
```

The answer comes in pieces, as from a model, then `data: [DONE]`. Without `"stream": true`, the same text comes in one block.

## The same question, the same answer

The model, the messages and the `seed` choose the text: the same three give the same answer, byte for byte, on any Mimicway. Change one, and the text may change. It is one of a few made-up answers: it says nothing about the question.

To choose what is answered to a question, add a rule before the two others, on the same path, with a condition on the body such as `/messages/0/content` "contains" `refund` (see [Matching rules](matching-rules.md)), and paste the answer you want.

## Its failures

| Scenario | What the application gets |
|---|---|
| `rate-limited` | 429, with `Retry-After: 1` |
| `overloaded` | 503 |
| `wrong-key` | 401 |
| `slow-first-token` | Nothing for 10 seconds, then the answer |
| `stream-cut` | The first pieces of the stream, then the connection is lost; an answer in one block is not cut |

One test asks for its failure with a header, which most client libraries let you add to every call: `X-Mimicway-Scenario: stream-cut` (see [the other ways](scenarios.md#ask-for-one)). To see the whole application fail, by hand, turn the [situation](situations.md) of the same name on from the home screen:

![The situations of the group language-model on the home screen, with stream-cut turned on](screenshots/language-model-situations.png)

Look at `slow-first-token` with care: in a stream, the headers arrive at once and the first piece 10 seconds later. A client whose time limit stops at the headers waits the 10 seconds without a word.

## A client to copy from

[examples/language-model-client.mjs](../../examples/language-model-client.mjs) reads a stream with nothing but Node (22 or later), and tells a refusal, a lost connection and a silence apart. It asks the same question twice, then for each failure:

```bash
node examples/language-model-client.mjs http://localhost:7342/dha3h/model/v1
```

## Requirements and limits

- No requirement: available in every installation, without a key nor access to the Internet.
- The pack answers `POST /chat/completions` and `GET /models`. It calls no tool, follows no format asked for the answer, and has no embeddings: add a rule for these.
- A request without messages gets a 400. The other fields (`temperature`, `max_tokens`…) are accepted and change nothing.
- The counts of tokens are an estimate, one for four characters. A stream gives them in its last piece, asked for or not.
- The `created` date is always the same, so that two answers are equal.
