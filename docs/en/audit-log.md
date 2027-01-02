[Français](../fr/audit-log.md)

# Who changed what: the audit log

Mimicway writes down every change of its mocks: who made it, when, and the lines that differ. On an instance that a team shares, it answers "it worked yesterday".

## Read it in the interface

Open **Configuration**, then **Changes**. The latest change is first; open one to see the lines that left (`-`) and those that came (`+`), in the text that the configuration file has for that service or group.

![The list of changes, one of them open on the lines that differ](screenshots/audit-log.png)

The author is the person signed in, or the [API token](authentication.md#api-tokens) of a script. Without authentication, the server knows nobody: the log still says what changed, and when, and everyone counts as one author.

## What is written

- Each service, group and API token created, changed or removed, and each [TCP service](raw-tcp.md). An import or a full reset is one entry, with all that it changed.
- What [automatic observation](traffic-observation.md) creates by itself, under the name of the person who turned it on.
- What changes in the files of [`MOCKS_DIR`](mocks-as-files.md), under the name of Mimicway: who changed them is for the repository to say. When someone has them read again (`POST /api/config/reload`), under that person's name.

What the calls to the services move (a state, the items of a collection) is no change of the mocks, nor is turning the observation or a recording on.

## Keep it elsewhere

**Export the log** saves all of it, one JSON object per line, the oldest first (a line that a stop of the server cut in two is there as it is). A script does the same with an admin token:

```bash
curl -H "Authorization: Bearer $TOKEN" https://mimicway.example.com/api/audit/export > audit.jsonl
```

One line reads:

```json
{"seq":42,"at":"2027-01-02T10:15:04.120Z","who":{"kind":"user","name":"marie"},"via":"PUT /api/groups/team-a/services/users","changes":[{"kind":"service","group":"team-a","name":"users","did":"changed","diff":"@@ -7,4 +7,5 @@\n   action: mock\n   conditions: {}\n   response:\n+    status: 503\n     body: []\n"}]}
```

`did` is `created`, `changed` or `removed`; `was` holds the former name of what has another one, `cut` says that the lines stop before the end, `more` how many changes the entry has no room for, `reordered` that the order of the services or of the groups changed, and `missed` how many entries the disk refused just before. As long as nobody touches its files, a number (`seq`) is never given twice: one that is missing between two others is an entry that is gone.

## Requirements and limits

- Always on. The log is for **super-admins** when [authentication](authentication.md) is on, and for everyone without it, as the rest of the interface in that mode.
- It is in `audit/`, in the data directory, and takes 4 MiB at most (`AUDIT_MAX_BYTES`): the oldest entries go first. `0` keeps none, and less than 64 KiB counts as 64 KiB. To keep it longer, export it regularly.
- A very long change is cut, and the entry says so.
- Every change has its entry. Each author may take 512 KiB of the log, which come back in an hour; past that, their entries are short: what changed, without the lines. The log has room for some thousands of ordinary changes, far fewer large ones. A script that changes the mocks without stopping can push all the older ones out in minutes, and leaves its own name in their place: export the log when it has to last. What automatic observation writes counts as the person who turned it on.
- It holds what the mocks held: a password written in a mock stays in the log after it left the mock. Change that password.
- A change made by hand in `mock-config.yaml` or in the files of `MOCKS_DIR` while Mimicway is stopped is not seen. Whoever can write in the data directory can also change the log.
- If the disk refuses an entry, the change is made all the same: `GET /api/health` says so (`write_queue.last_audit_error`), and the next entry, if the server was not stopped before it, says how many are missing.
