[Français](../fr/api-description.md)

# Starting from an API description

When the API to mock already has a description, its mocks do not have to be written by hand. Mimicway reads an **OpenAPI 3** or **Swagger 2** document, in JSON or YAML, and turns it into a service with its rules, which you adjust like any other.

## Creating the service

On the home screen, **"Import an API"** asks for the document: choose its file, or paste its text and press **"Read the document"**.

Reading creates nothing. It shows a draft:

- **The rules to create**, one per operation and status code. Uncheck those you do not need.
- **What could not be taken** from the document, when there is something to say, with its place and the reason.
- **The form of any new service**: name, group, target. The name comes from the title of the document, and the target from its server address when it gives a complete one.

**"Add"** creates the service. Without a target it is [purely mocked](services.md#purely-mocked-service-no-target); with one, it starts in mock mode, and the switch of its card sends its requests to the real API instead.

![A draft: the rules read in the document, and a remark](screenshots/api-import-draft.png)

## Which answer a call gets

An operation often describes several answers: `200`, `404`, `422`. The first success code answers by default. To get another one, the caller names it in the `Prefer` header:

```bash
curl localhost:7342/orders/orders/7                          # 200, an order
curl -H 'Prefer: code=404' localhost:7342/orders/orders/7    # 404, the error of the document
```

Each of these is an ordinary rule with a condition on `Prefer`: change the condition to choose the answer in another way, for example by an identifier.

The addresses of the mock hold the paths of the document (`/orders/{id}`), without the path of its server (`/api/v3`): the address of the mock stands for the whole address of the server.

## What the answers hold

- The **example** of the document, when it gives one.
- Otherwise a value made from the **schema**: its types, bounds, lists of values, formats and patterns are respected. Dates, identifiers, names, e-mail addresses or cities are [fake data](responses-and-templates.md), different at each call.

Text of the document is never run: `{{…}}` in an example is returned as it is written.

## What is not taken

- A reference to another file or another address (`$ref: "./common.yaml#/Order"`) is not followed: Mimicway sends nothing to anyone during an import. Gather the document into one file first; most OpenAPI tools can do it.
- A body that is not JSON and has no example, such as a PDF file, is left empty.
- A few keywords of a schema (`not`, `if`, `patternProperties`…) are not read: a remark names them.
- One document gives 1,000 rules at most and holds 2 MiB at most. Beyond, split it. Reading the largest ones takes up to 50 MiB of memory for a moment, one document at a time.

The same import is available [from a script](api-tour.md).
