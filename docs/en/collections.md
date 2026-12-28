[Français](../fr/collections.md)

# A service that keeps what is created in it

Many applications create something, then read it back: an order, a customer, a file. A rule always gives the same answer; a **collection** keeps the items in memory and answers as the real service would, with no rule written.

## Add a collection

In the form of a service, open **"Collections (optional)"** and click **"+ Collection"**:

- **Path of an item**, such as `/orders/{id}`. It ends with the name of the field that identifies an item, between braces. The collection itself is at `/orders`.
- **Items at the start**: a JSON list of objects. An item without identifier is given one.
- **Table it starts from**, when the service or its group has [data tables](data-tables.md): each row is an item, whose fields are the columns, all of them texts. A row whose identifier is already taken, by an item of the JSON list or by another row, or holds a slash, is left out. The column that identifies an item has the name between the braces.

![The fields of a collection: the path /orders/{id}, and two orders as a JSON list](screenshots/collections-form.png)

The application can then call:

| Call | Answer |
|---|---|
| `GET /orders` | 200, every item, in the order of their creation |
| `POST /orders` | 201, the item created with its `id`, and its address in `Location`; 409 when an item has this `id` already |
| `GET /orders/3` | 200, the item |
| `PUT /orders/3` | 200, the item replaced; its `id` stays |
| `PATCH /orders/3` | 200, the item with the fields of the body changed, and those at `null` removed ([RFC 7396](https://www.rfc-editor.org/rfc/rfc7396)); its `id` stays |
| `DELETE /orders/3` | 204 |

An item that does not exist gets 404, a body that is not a JSON object 400, another method 405. A new identifier is the number after the highest one there was; when an identifier is a text, new ones are UUIDs.

```bash
curl -i -X POST http://localhost:7342/shop/orders \
  -H 'Content-Type: application/json' -d '{"customer": "Linus"}'
curl http://localhost:7342/shop/orders/3
```

**A rule answers first.** To test an error, add a [rule](matching-rules.md) on the same path, `POST /orders` answered with 503 for instance: the collection answers every call that no rule takes.

In the file of the configuration, or in an export:

```json
"collections": [{ "path": "/orders/{id}", "items": [{ "id": 1, "customer": "Ada" }] }]
```

## See what it holds, and start again

- **The page of the service** says how many items each collection holds. "Put the items of the start back" forgets everything else.
- **The [request log](request-log.md)** says what each call did: `/orders/{id}: 3 created`.
- **The API** does the same, before each test for instance:

```bash
curl http://localhost:7342/api/services/shop/collections
curl -X POST http://localhost:7342/api/services/shop/collections/reset
```

![The page of a service whose collection holds 3 items, with the buttons to count again and to put the items of the start back](screenshots/collections-page.png)

## Requirements and limits

- No requirement: available in every installation, for services in mock mode.
- The items are held in memory. The items of the start come back when Mimicway restarts, when the service changes (its rules included) or a table of its group that a collection starts from does, and when the whole configuration is replaced. What the calls create is never written to the configuration.
- All the clients of a service share its items: give each run of tests that goes on at the same time its own service.
- An item weighs 1 MiB at most, a collection 10,000 items and 10 MiB, all the collections of an instance 128 MiB. The examples written in the services hold lists and objects at most 64 deep, and 50,000 of them for the whole configuration. What a service starts from weighs 20 MiB at most for all its collections, about 256 bytes beside its JSON for each item included. The items of the JSON lists come first, then the rows of the tables, which weigh more as items since they say the names of the columns again. What does not fit is left out of the start, and the page of the service says how much. Past that, a creation or a change gets 413 or 507 and changes nothing. The answers on their way to clients that have not read them yet hold 24 MiB for a service and 48 MiB together: past that, a call gets 503 with `Retry-After`.
- A list has every item: no page, no filter, no sort.
- The path has at most 200 bytes (an accented letter takes two) and one parameter, the last one: `/customers/{customer}/orders/{id}` is refused. An identifier is a whole number or a text without a slash.
