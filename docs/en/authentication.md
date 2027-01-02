[Français](../fr/authentication.md)

# Authentication

By default, Mimicway is **open to everyone** who can reach it: anyone can see and change everything, without logging in. That suits a developer's machine or a closed test environment, and it is why the binary only listens on the local machine by default. Authentication can be **turned on** when needed, for an environment shared by several teams, for instance.

## How it works once on

With authentication on, Mimicway relies on the **identity provider** your organization already runs (Keycloak, Entra ID, Okta, Auth0, Google, GitLab, or any other that speaks OpenID Connect). A login screen appears; its button leads to the page of the provider, where people sign in as they do for their other tools, second factor included, and come back signed in. Mimicway never sees a password.

![The login screen, whose button leads to the page of the provider](screenshots/authentication-provider-screen.png)

A Keycloak set up for an earlier version of Mimicway keeps its own way in, [a password typed in Mimicway](#signing-in-with-a-keycloak-password).

Access rights then depend on:

- The user's membership of [service groups](groups.md): group admins manage the group and its services, members work on its services.
- A list of **super-admins**, who can do everything, including sensitive actions (full reset, restoring backups, ungrouped services, raw TCP mocks, the Kafka message log and simulator).

The exact rights of each endpoint are listed in the [reviewer guide](../../REVIEWING.md#authorization-matrix).

![The navigation bar once logged in, with the user name badge](screenshots/authentication-user-badge.png)

After sign-in, the navigation bar shows your username. Super-admins can open **Configuration** to find **Reset**. On a narrow screen, **Menu** contains the username and the actions available to that user.

## Connecting your provider

Whoever runs Mimicway does this once, with environment variables read at startup:

1. At the provider, declare a **web application** that uses the *authorization code* flow, and give it one redirect address: the one of Mimicway, such as `https://mimicway.example.com/`. It must be `https`, except on your own machine (`http://localhost:7342/`).
2. Give Mimicway what the provider shows:

   ```sh
   AUTH_ENABLED=true
   OIDC_ISSUER=https://keycloak.example.com/realms/my-realm
   OIDC_CLIENT_ID=mimicway
   OIDC_CLIENT_SECRET=…            # when the provider gives one
   OIDC_REDIRECT_URI=https://mimicway.example.com/
   OIDC_SIGN_IN_GROUPS=testers     # who may sign in: everyone, when it is not set
   OIDC_ADMIN_GROUPS=platform      # who has every right, besides SUPER_ADMINS
   ```

3. Start it, and read its log: it says that the provider was found, or what is wrong.

| Provider | `OIDC_ISSUER` | To know |
|---|---|---|
| Keycloak | `https://keycloak.example.com/realms/my-realm` | For the groups, add a *Group Membership* mapper named `groups` to the client, without the full path. For the roles of the realm, set `OIDC_GROUPS_CLAIM=/realm_access/roles` and turn on *Add to ID token* in the *realm roles* mapper of the `roles` scope. |
| Entra ID | `https://login.microsoftonline.com/<tenant id>/v2.0` | Needs a client secret. The addresses `common` and `organizations`, where the accounts of any company sign in, are refused. The groups come as identifiers, not names; app roles are easier to read: `OIDC_GROUPS_CLAIM=roles`. |
| Okta | `https://<company>.okta.com` | For the groups, add a *Groups claim filter* to the application, and `OIDC_SCOPES=openid profile groups`. |
| Auth0 | `https://<tenant>.auth0.com/` | The final slash is part of the name. Groups and roles come in a claim that an Action adds, under the name you give it. |
| Google | `https://accounts.google.com` | Needs a client secret, and `OIDC_USERNAME_CLAIM=email`. To let in your company alone: `OIDC_GROUPS_CLAIM=hd` and `OIDC_SIGN_IN_GROUPS=example.com`. |
| GitLab | `https://gitlab.com`, or yours | Needs a client secret. The groups are the paths of those the person belongs to. |

Keycloak is tried by hand for each change of this part, and the rules of OpenID Connect by [the conformance suite of the OpenID Foundation](https://openid.net/certification/testing/). The other lines come from what each provider publishes: nobody has tried them with a real account yet, so [tell us](https://github.com/Eoth/mimicway/issues) what differs.

**Who is who.** Your groups and `SUPER_ADMINS` hold names: by default the `preferred_username` of the provider. The first account that signs in under a name keeps it. If the provider later gives that name to someone else, Mimicway refuses the newcomer as long as a group holds the name (unless the provider makes them a super-admin): take it out of the groups, let the newcomer sign in, then add it again. Choose a name that your provider gives to one person at a time and that people cannot change themselves: one that anybody may take goes to whoever comes first. These accounts are in `accounts.json`, in the data directory; exports and backups leave them out: copy that file too when you move Mimicway to another machine. After restoring an old backup, read its groups again: a name in them may have changed hands since.

**When you change provider**, a name may belong to someone else over there. Mimicway refuses to start until `OIDC_FORMER_ISSUER` holds the former address: look at your groups first. With Entra ID, another application (`OIDC_CLIENT_ID`) changes the identity of everyone too, and nobody gets their name back: look at your groups, stop Mimicway, delete `accounts.json` and start it again.

### Signing in with a Keycloak password

With the `KEYCLOAK_*` variables in place of the `OIDC_*` ones, Mimicway shows a form of its own and Keycloak judges the password. It keeps working, but a second factor cannot go through it, and the current standard (OAuth 2.1) drops it: prefer the page of Keycloak.

![The form that takes a Keycloak password](screenshots/authentication-login-screen.png)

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
- It needs an identity provider that both Mimicway and the browsers can reach. When authentication is on but its settings are missing, Mimicway refuses to start rather than run half-protected.
- **Mimicway needs no authentication gateway in front of it.** It serves its own login screen, including when authentication is on: the page itself (HTML, script, styles) is reachable without a token, and only the management API (services, groups, backups…) requires one. Running behind a reverse proxy or gateway is possible, never required.
- The mocked services themselves never require a Mimicway token: they carry the credentials of the applications under test.
- What the provider says is checked by Mimicway itself against the keys the provider publishes; see the [security model](security.md#authentication).
- The interface keeps the session in the page's memory, never in the browser's storage: reloading the page or opening it in another tab asks to sign in again, which takes one click while the provider remembers you. A script that a mocked page or a backend would slip in finds no token to steal.
- A session lasts 8 hours at most, and ends when you sign out or when Mimicway restarts. The rights that the groups of the provider give are read at sign-in: someone taken out of one there keeps them until the end of the session. Those of the groups of Mimicway change at once. With a Keycloak password, a session ends with Keycloak's access token (5 minutes by default, set in the realm).
- Signing out ends the session of Mimicway, not the one of the provider: on a shared machine, sign out there too.
- The "Reset" button (full reset, see [Administration](administration.md)) can be shown or hidden independently of authentication, but its presence on screen is **never** the protection: the server always checks the permission.
