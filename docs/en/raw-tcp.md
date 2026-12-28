[Français](../fr/raw-tcp.md)

# Raw TCP mocks (optional)

Beyond HTTP requests, Mimicway can also stand in for a server that speaks a **simple binary protocol** straight over TCP: a payment terminal's heartbeat, a fixed handshake. This feature is **optional** and not part of every Mimicway build.

## Is it available on your instance?

**"TCP mock"** only appears in the navigation bar when the running Mimicway binary was built with it (`cargo build --release --features tcp-mock`). When it is missing, the feature is simply not part of your installation: it is not an error.

## How it works

Each TCP mock listens on **a port of its own**, on the same interface as Mimicway itself (`BIND_ADDRESS`). A client connects, sends **one message**, gets **one fixed answer**, and the connection closes. The list says whether each mock is listening; when it is not, the port is most often taken by another program.

![The list of TCP mocks, with one mock listening on port 9000](screenshots/tcp-mock-list.png)

## Creating a mock

Open **"TCP mock"**, then **"+ Add a service"**: a name, a port, and rules. Port 0 lets the system choose a free one, shown in the list; it may change each time a TCP mock is created, changed or deleted, or Mimicway restarts.

![The form of a TCP mock, with a rule that answers PONG to PING](screenshots/tcp-mock-form.png)

The rules are tried from top to bottom, and **the first match wins**:

| Condition | The message |
|---|---|
| **Starts with** | begins with exactly this text, or these bytes written in hexadecimal. |
| **Regular expression (on the bytes)** | matches a regular expression, applied to its raw bytes. |
| **Anything (fallback rule)** | is always accepted: put it last, for what no other rule took. |

The answer is typed as text, or in hexadecimal for a binary protocol. An empty answer, or a message that no rule matches, closes the connection without sending anything.

To try the mock above from a terminal (Ctrl+C if your version of `nc` stays open):

```bash
printf 'PING' | nc 127.0.0.1 9000   # answers PONG
```

## Limits

- **One message per connection.** LDAP, SMTP and any protocol that exchanges several messages on one connection cannot be mocked this way.
- **No relay**: a TCP mock never connects to a real server, and the traffic is not in the [request log](request-log.md).
- Saving, adding or deleting a TCP mock restarts the listening of all of them; the HTTP services are not affected.
- A message is read up to `TCP_MOCK_MAX_MESSAGE_SIZE` (16 KiB by default), and a client that sends nothing is disconnected after 5 seconds.
- TCP mocks are kept in a file of their own, `tcp-config.yaml`: [export, reset](administration.md) and [backups](backups-and-restore.md) of the configuration leave them out.
- With [authentication](authentication.md) on, only super-admins see and change TCP mocks. The ports themselves ask for no login: whoever reaches them gets the answer.
