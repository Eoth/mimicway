# 9. The audit log: every change applied, written with what it changed

Accepted, 2027-01-02.

## Context

On an instance that several teams share, the first question about a mock that no longer answers as it did is who changed it, and when. The server log says some of it, in sentences that change from one version to the next, and goes wherever the logs go. A reviewer asks for a trace that no handler can forget to write.

## Options

- **A line written by each handler.** Precise words, and a route added tomorrow that forgets its line.
- **The requests themselves** (method, path, user, status), from one layer. Nothing is forgotten, but the log says that someone saved a service, not what changed in it; and automatic observation, which creates services by itself, makes no request.
- **The change, where it is applied.** Every change of the configuration goes through the store, under its lock, with the configuration before and after.

## Decision

**The store makes the entry.** What changed is read from the two configurations, never told by the handler: a route cannot forget its entry, nor misname what it did. Another name at the same place is a service renamed when somebody edits; when a whole configuration takes the place of another (an import, a backup restored, the files of `MOCKS_DIR`), it is one removed and one created. The entry goes to the task that writes the configuration in one piece with the text to write, in the place of the queue that the change took before it was applied: the order of the log is the order of the changes, and a client that leaves cannot stop a change half-way.

**An entry says** when (`at`, UTC), its number (`seq`), `who` (a person, an API token, nobody when authentication is off, or the server itself), `via` (the call, automatic observation, or the files of `MOCKS_DIR`), and each service, group, TCP service and API token created, changed or removed, with the lines that differ in the text that the configuration file has for it: the one people already read and compare. Each service is written by itself, its shared bodies in full, so that no change shows in the entry of another.

**Who is known from the call**, kept beside it while it runs, as its language is. Automatic observation acts for the person who turned it on, never for the call it relays.

**The configuration, and what opens it.** The API tokens and the TCP services are not in the configuration file, and they have their entry: one decides who may change it, the other is a mock. Their changes take turns until their entry is given, and go on to it when the client leaves. The rest has none: a state moved by a test, the observation turned on, the request log emptied change nothing that is kept.

**Four mebibytes in all** (`AUDIT_MAX_BYTES`), in eight files of `audit/` in the data directory, one JSON object per line. The oldest file goes when there is no room. The reference volume of 64 MiB leaves ten once the copies of the configuration and the files of the rules have theirs, and a file being replaced needs some of them.

**Every change has its entry, and lines have a bound.** An entry keeps at most 128 KiB of lines. An author has a share of the log, 512 KiB, which comes back evenly in an hour: everything in their entries counts, the names as well as the lines. Past it, their entries are short, two or three KiB at most, without lines. Nobody is silenced: leaving out the changes of someone who made too many was tried, and it let them hide one behind the others. The price is the number of entries. At the 1,200 calls a minute that `API_WRITES_PER_MINUTE` lets through, one author replaces the whole log in some minutes, and the traffic of a service under automatic observation, which that limit does not count, could do it too, under the name of the person who turned it on. The log is then full of that name, and what was there before is gone. Against that, and to keep the log for long, the export. Without authentication, everyone is one author.

**Super-admins read it**, page by page or whole. An admin of a group does not: an entry may name several groups.

**A disk that refuses an entry stops nobody.** The change is applied, as it is when the disk refuses the configuration; `GET /api/health` tells it, and the next entry says how many are missing, unless the server stopped in between. A line that a stop cut in two keeps its number, and reads as unreadable.

## Consequences

- The log holds what the configuration held, a password in the address of a service included, until it is rotated out. It is read by those who read the configuration whole, and it is in the same directory; whoever takes a secret out of a mock changes the secret.
- Like the configuration, it is not forced to the disk at each change: a power cut may lose the last moments of both.
- A change made by hand in the file, or in those of `MOCKS_DIR`, server stopped, is not seen; nor are those made while the log was off.
- Whoever can write in the data directory can rewrite the log. A chain of hashes will make it show, and the hash of the configuration in each entry a file changed by hand (T16).
- A group renamed or deleted is so in the tokens as well, without an entry of their own.
- An entry whose lines are cut does not say all that a service was: what brings a service back (U23) needs the whole service, kept apart.

## What would change this decision

Several processes sharing one configuration, which would have to share the order of the entries; or a rule that asks for the log to be kept for years, which is the work of a log server: the lines are made to be sent to one.
