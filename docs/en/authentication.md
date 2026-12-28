[Français](../fr/authentication.md)

# Authentication

By default, Mimicway is **open to everyone** who can reach it: anyone can see and change everything, without logging in. That suits a developer's machine or a closed test environment, and it is why the binary only listens on the local machine by default. Authentication can be **turned on** when needed, for an environment shared by several teams, for instance.

## How it works once on

With authentication on, Mimicway relies on **Keycloak** (an identity server your organization may already run) to check identities: a login screen appears, and access then follows the logged-in user.

![The login screen shown when authentication is on](screenshots/authentication-login-screen.png)

Access rights then depend on:

- The user's membership of [service groups](groups.md): group admins manage the group and its services, members work on its services.
- A list of **super-admins**, who can do everything, including sensitive actions (full reset, restoring backups, ungrouped services, raw TCP mocks, the Kafka message log and simulator).

The exact rights of each endpoint are listed in the [reviewer guide](../../REVIEWING.md#authorization-matrix).

![The navigation bar once logged in, with the user name badge](screenshots/authentication-user-badge.png)

After sign-in, the navigation bar shows your username. Super-admins can open **Configuration** to find **Reset**. On a narrow screen, **Menu** contains the username and the actions available to that user.

## API tokens

A CI job or a test suite does not sign in: it calls Mimicway with an **API token**. A super-admin creates one in **Configuration**, then **API tokens**:

![Creating a token, and its secret, shown once](screenshots/api-tokens.png)

- **What it may do**: read, read and change, or everything. The first two work in the groups you choose, nowhere else. For a test that only [checks what the application called](verify-calls.md), reading is enough.
- **Until when**: 366 days at most. A token that has expired is refused, and the answer says so.

Mimicway shows the token once: copy it into the secrets of your CI. The script sends it with each call:

```sh
curl -H "Authorization: Bearer $MIMICWAY_TOKEN" https://mimicway.example.com/api/services
```

A leaked or useless token is **revoked** on the same screen, from its next call on. The [table of the reviewer's page](security-review.md#who-may-call-what) says what each kind may call. Four things to know:

- A token other than "everything" never changes a group itself: its name, its members, its existence. No token creates or revokes tokens.
- When a group is renamed, its tokens follow. When it is deleted, they lose it, and a new group of the same name does not give it back. A full reset deletes the groups: the tokens that read or change then open nothing.
- A token does not end when the person who created it leaves: the screen names who created each one.
- Exports and backups never hold the tokens. They are in `api-tokens.json`, in the data directory: copy that file too when you move Mimicway to another machine.

## Requirements and limits

- **Off by default.** Turning it on is a decision of whoever runs Mimicway (environment variables at startup, see the README), not an option of the interface. If you do not know whether it is on for your instance, check whether a login screen appears when you open it.
- It needs a Keycloak server that Mimicway can reach. When authentication is on but its settings are missing, Mimicway refuses to start rather than run half-protected.
- **Mimicway needs no authentication gateway in front of it.** It serves its own login screen, including when authentication is on: the page itself (HTML, script, styles) is reachable without a token, and only the management API (services, groups, backups…) requires one. Running behind a reverse proxy or gateway is possible, never required.
- The mocked services themselves never require a Mimicway token: they carry the credentials of the applications under test.
- Tokens are checked by Mimicway itself against the realm's published keys (signature, issuer, expiry, client); see the [security model](security.md#authentication).
- The interface keeps the session in the page's memory, never in the browser's storage: reloading the page or opening it in another tab asks to sign in again, and a session ends when Keycloak's access token expires (5 minutes by default, set in the realm). A script that a mocked page or a backend would slip in finds no token to steal.
- Only Keycloak is supported today, through its password login. Other OpenID Connect providers and a browser redirect login (authorization code with PKCE) are on the [roadmap](../../ROADMAP.md).
- The "Reset" button (full reset, see [Administration](administration.md)) can be shown or hidden independently of authentication, but its presence on screen is **never** the protection: the server always checks the permission.
