[Français](../fr/record-and-replay.md)

# Record and replay

Use your application once through Mimicway while the real service answers, then work without that service: Mimicway gives the same answers to the same requests. Recording is for a snapshot in one go; to build a few general rules and judge each one, use [traffic observation](traffic-observation.md) instead.

![The "Record and replay" panel during a recording, with the rules it would become and the fields it replaces](screenshots/recording-panel.png)

## Recording a session

1. Open a service **in proxy mode** and click **"Record this service"** in the "Record and replay" panel.
2. Use your application, or run your tests, with the address of the service in Mimicway. The application gets the answers of the real service as usual.
3. Click **"Refresh the recording"**: the panel lists the rules the recording would become, the calls it left out and why, and says when a request got several answers.
4. Click **"Save and answer with the recording"**. The rules are saved and the service switches to mock mode: the real service can be stopped. **"Save the rules only"** leaves the service in proxy mode.

If the service already has rules, choose whether they stay first or are replaced. A backup is made before the change, as always (see [Backups](backups-and-restore.md)). **"Discard the recording"** forgets everything and changes nothing.

## What a recorded rule asks for

Each distinct request becomes a rule on its exact path, with a condition per value it held (24 at most): parameters of the query, fields of a JSON, XML or form body, SOAP operation; the whole body where its fields do not say all of it (a list, a plain text). A request that differs by one value gets no recorded answer rather than a wrong one.

A value is left out only when the recording shows that it changes nothing: at least three requests that differ by it, all with the same answer. If your application sends a date or a random identifier on each call, record the same action three times, and that field is ignored at replay. The number of requests asked is the setting `TRAFFIC_OBSERVATION_MIN_SAMPLES`.

The rules are ordinary rules: open, change, reorder or delete them as you like.

## What is not recorded

| Left out | Why |
|---|---|
| Images, archives, any answer that is not UTF-8 text | A rule holds text. |
| An answer compressed although Mimicway asked for a plain one | It could not be read. |
| A part of a document (`206`), or "nothing changed" (`304`) | It is not the whole answer. |
| A redirect to the same address with or without its final `/` | A rule answers both addresses alike: the application would go round for ever. |
| A call cut before its end, or that got no answer | There is nothing to replay. |
| Past 1,000 distinct requests or 2 MB for a recording, or 8 MB for all recordings together | A recording is held in memory, then in the configuration file. |

The panel counts these calls by reason; the application got its answer all the same. It also says beforehand when the configuration has no room for the rules (see the [limits](security.md#who-is-trusted-with-what)).

- When a request got several answers, the last one that could be recorded is kept: a recording does not replay a sequence. Of a query parameter sent several times, only the last value is read.
- While a service is recorded, Mimicway asks the real service for answers that are not compressed, and reads documents without "only if it changed".
- An address of a backend that a service of Mimicway stands in front of is replaced by that service's in the recorded answers, as in [suggested rules](traffic-observation.md#following-the-services-a-response-points-to); the panel says where.
- Recording and [automatic observation](traffic-observation.md#sending-the-application-through-mimicway-automatic-mode) exclude each other on one service.
- A recording is forgotten when Mimicway restarts, or when the service is renamed, moved to another group or deleted.

## Passwords and personal data

What Mimicway recognises is never written, neither in the rules nor in their backups:

| Recognised | How |
|---|---|
| E-mail addresses, IBANs, phone numbers written `+33 6…` or `06 12 34 56 78` | anywhere in an answer, links included, by their shape |
| Payment cards, national identifiers (France, United Kingdom, Spain, Italy, United States) | a whole value, by its shape and its check digit |
| First, last and full names, streets, cities, postcodes, birth dates, other phone numbers and identifiers | by the name of their field, in English, French, German, Spanish and Italian (`lastName`, `date_naissance`) |
| Passwords and tokens | by their shape (`Bearer …`, a JWT), or by the name of their field; in an answer, only a value of one word with a digit (`"password": "required"` is a message) |

In an answer, such a value gives way to [fake data that comes back the same](responses-and-templates.md#fake-data-that-comes-back-the-same), in the country of the service: the same customer has the same name, address and phone number in every answer of the recording. A token, a card number, a birth date become others of the same length. Every other byte of the answer is kept. In a request, a rule asks for the shape of the value, not for the value: any e-mail address gets the answer recorded for one. Two requests that differ only there get the last answer, and the panel counts them.

What is **not** recognised, and is written as it is:

- a name in a sentence (`Dear Ms Smith`) or in an image; in a path, a last name that the recording also has in a field of its own is recognised, a first name is not;
- a field whose name says nothing, or says it in another language; a plain `name` with nothing beside it that says a person;
- an account name, a customer number: they are kept, since the next requests are made with them;
- any body that is not JSON, XML, HTML or a form, but for the shapes of the first line of the table.

The panel lists under **"What is replaced"** each field replaced, with the kind given to its values, never a value. **"Keep as it is"** leaves a field alone (a product line named `street`), and **"Replace this field"** adds one Mimicway missed, under its name: `pseudo`, by a first name. A choice holds for every field of that name in the recording, and is forgotten with it. A name in several parts is written as the rules show it (`user.pseudo`, `filter[pseudo]`). A credential in a request is never written, neither in a condition nor in a path, whatever is chosen.

So **read the rules the panel lists before you save them**, and record with **test data** whenever you can. An application that reads what is inside its token (the claims of a JWT) can no longer do so: keep that field as it is, or write a token by hand in the rule.

## From a script

```bash
curl -X POST http://localhost:7342/api/services/orders/recording        # start
curl http://localhost:7342/api/services/orders/recording                # what it holds, the rules it would become
curl -X PUT http://localhost:7342/api/services/orders/recording/fields \
  -H 'Content-Type: application/json' -d '{"field": "pseudo", "as": "first_name"}'   # or "kept", or "detected"
curl -X POST http://localhost:7342/api/services/orders/recording/save \
  -H 'Content-Type: application/json' -d '{"replace": true, "mock": true}'
curl -X DELETE http://localhost:7342/api/services/orders/recording      # or forget it
```

For a service of a group, the address is `/api/groups/{group}/services/{name}/recording`. The design is explained in [decision 5](../../decisions/0005-a-recording-says-what-the-requests-said.md), what is replaced and how in [decision 6](../../decisions/0006-personal-values-are-replaced-where-they-stand.md).
