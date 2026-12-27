[Français](../fr/record-and-replay.md)

# Record and replay

Use your application once through Mimicway while the real service answers, then work without that service: Mimicway gives the same answers to the same requests. Recording is for a snapshot in one go; to build a few general rules and judge each one, use [traffic observation](traffic-observation.md) instead.

![The "Record and replay" panel during a recording, with the rules it would become](screenshots/recording-panel.png)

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

Record with **test data**. The usual credential headers of the requests are not read, and a field of the query or of the body named like a password or a token is asked to be there, whatever its value: requests that differ by it alone get the same answer, and the panel says how many. Mimicway recognises these fields by their usual names: **read the rules the panel lists before you save them**, since a secret under a name of your own is written like any other value. So is a token **in the path** of an address. **What the answers hold is kept as it is**, a token or a customer's name included, in the configuration file and its backups.

## From a script

```bash
curl -X POST http://localhost:7342/api/services/orders/recording        # start
curl http://localhost:7342/api/services/orders/recording                # what it holds, the rules it would become
curl -X POST http://localhost:7342/api/services/orders/recording/save \
  -H 'Content-Type: application/json' -d '{"replace": true, "mock": true}'
curl -X DELETE http://localhost:7342/api/services/orders/recording      # or forget it
```

For a service of a group, the address is `/api/groups/{group}/services/{name}/recording`. The design is explained in [decision 5](../../decisions/0005-a-recording-says-what-the-requests-said.md).
