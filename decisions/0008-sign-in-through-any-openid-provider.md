# 8. Signing in through any OpenID Connect provider

Accepted, 2026-12-29.

## Context

With authentication on, people sign in through Keycloak only, and by its password grant: Mimicway shows a form, sees the password, and exchanges it for an access token, which the page then sends with each call. OAuth 2.1 drops that grant, a second factor cannot go through it, and who uses Entra ID, Okta, Auth0, Google or GitLab cannot sign in at all.

Three facts of the providers shape what follows:

- An access token is for the API it was asked for, not for Mimicway. Several providers make it opaque, and one of them makes the ID token last two minutes (GitLab, 120 s by default). Neither can be what the page sends with each call.
- Once an access token is issued, the name and the e-mail address come from the UserInfo endpoint (Core, section 5.4), and the groups, which no standard describes, from wherever the provider puts them. Some repeat them in the ID token, others do not.
- Google and Entra ID want a web application to prove itself, with a client secret most often, PKCE or not.
- The only stable name of a person is the pair of the issuer and `sub` (Core, section 5.7), which nobody can read: `preferred_username` may change, and one day name someone else.

And two of Mimicway itself: the services it serves share the origin of its interface, and their responses are written by backends nobody here controls; and it is often served in plain HTTP on an internal network, where a page has no `crypto.subtle`.

## Options

**Who exchanges the code.** The page (a public client, as single-page applications do), or the server. The page cannot hold a client secret, needs the provider to answer its origin, and cannot compute a PKCE challenge without HTTPS.

**What the page sends with each call.** The tokens of the provider; a cookie; or a secret of Mimicway's own, kept in the memory of the page.

- A cookie would survive a reload. But a backend behind the proxy may answer with `Set-Cookie` for the origin of the interface: it could put its own session in the browser of a user, who would then work in someone else's name. A cookie is also sent to every port of the host, and to an interface served from another origin it is a third-party one.
- A secret in the memory of the page is what the password form does today: a script slipped in by a service finds nothing, and a reload asks to sign in again, which takes one click while the provider remembers the person.

**Where a sign-in under way is remembered.** In the server, where anyone could fill the list without signing in, or in the browser.

## Decision

**The server is the client.** `OIDC_ISSUER`, `OIDC_CLIENT_ID` and `OIDC_REDIRECT_URI` turn the new mode on, with `OIDC_CLIENT_SECRET` when the provider wants one. The password form is gone in that mode, and the route that takes a password answers no one.

**Which way in is on** follows from the settings alone, in the program and in the Helm chart:

| `AUTH_ENABLED` | `KEYCLOAK_URL`, `_REALM`, `_CLIENT_ID` | `OIDC_ISSUER`, `_CLIENT_ID`, `_REDIRECT_URI` | Mimicway |
|---|---|---|---|
| not `true` | any | any | is open to whoever reaches it, as today |
| `true` | none | none | refuses to start, and names both sets |
| `true` | all | none | signs in by password, as today |
| `true` | none | all | signs in by the provider's page |
| `true` | some | none | refuses to start, and names what is missing |
| `true` | none | some | refuses to start, and names what is missing |
| `true` | one or more | one or more | refuses to start: it does not choose between two ways in |

An empty variable counts as not set. In the program, an optional variable of one way in counts as a part of it: `OIDC_SCOPES` next to the `KEYCLOAK_*` ones is refused, not ignored.

**The authorization code flow, always with PKCE (S256), a state and a nonce.** Without a client secret, the provider must announce PKCE: one that ignored it would give the tokens to whoever holds the code (RFC 9700, section 4.5.3.2). With a secret, a provider that says nothing of PKCE is accepted, as Entra ID: the code is worth nothing without the secret, and the nonce ties it to the sign-in.

1. The page asks to start. The server draws 256 random bits, the *attempt*, and derives from them, with a key it drew at its own start, the state, the nonce and the PKCE verifier. It returns the address of the provider and the attempt, and keeps nothing.
2. The page puts the attempt in its session storage, and goes to the provider.
3. The provider sends the browser back to `OIDC_REDIRECT_URI`, the address of the interface. The page takes the code and the state out of the address bar and sends them with the attempt.
4. The server checks that the state is the one of this attempt, less than 15 minutes old, then exchanges the code, checks the ID token, and opens a session.

A code taken from a log is worth nothing without the attempt, which never leaves the browser that started; and a link made by someone else signs nobody in under their account. One way is left: someone sends the link of their own sign-in, and reads in the log of a proxy the code that came back with the person who followed it. PKCE does not see it, the verifier being that of the sender. The logs of a proxy in front of Mimicway are thus for those who run it, who see every session anyway. The session storage is used, not a cookie, for the reason above: a service response runs in an opaque origin and cannot write there. What it holds opens nothing by itself.

**The redirect address is a setting**, not guessed from the request: a provider set up with a wildcard would otherwise let someone receive the code of another person elsewhere and redeem it here. It must be `https`, except on the machine itself, since a code never travels in clear (RFC 9700, section 2.6): this mode wants TLS in front of Mimicway.

**What is asked for** is `openid profile`, and `email` when that names the person; `OIDC_SCOPES` replaces it, for a provider that wants a scope for the groups (Okta). `openid` is always asked.

**What the provider says is checked, always:**

- the discovery document must name the configured issuer, letter for letter, as the specification says; the message of the log gives the name it holds, since a final slash is easily forgotten. The shared addresses of Entra ID (`common`, `organizations`), where the accounts of any company sign in, are refused by this rule;
- the issuer and every endpoint it names must be `https`, except on the loopback. No redirect is followed, answers are read up to a bound, and calls have a time limit;
- the ID token is signed with an asymmetric key the provider publishes, although the specification lets a client skip this after a direct exchange; its issuer, audience, authorized party, nonce, issue and expiry times are checked;
- the UserInfo endpoint is asked only when a claim that is needed is not in the ID token, with the access token that came in the same answer, and is believed only about the same subject.

**The session is Mimicway's own**: a random secret of 256 bits whose SHA-256 the server keeps in memory, for 8 hours at most. It ends when its person signs out, or when the server stops. The API accepts it and the API tokens of [decision 7](0007-api-tokens.md), nothing else: no token of the provider opens the API in this mode, so that one issued for another use never does.

**Who the person is, and what they may do:**

- `OIDC_USERNAME_CLAIM`, `preferred_username` by default, is the name that groups and `SUPER_ADMINS` hold: whoever fills a group must be able to read it. It is the name of a claim, never a path: a path could lead to an address whose verification nobody asks for. It must be a name that the provider gives to one person at a time and that people do not choose: otherwise whoever comes first takes it, and Mimicway cannot tell. With `email`, a provider that does not say the address is verified is refused: an address anyone can type is not an identity.
- **A name belongs to one account.** The first account that signs in under a name keeps it: Mimicway notes the `sub` (its SHA-256) next to the name, in a file of its own. Another account that comes later under the same name is refused while the name opens something: a group or `SUPER_ADMINS` holds it, or the provider makes a super-admin of the one who is signed in under it. A name given to someone else at the provider thus opens nothing here, but for one case below. A name that opens nothing goes to whoever comes, and the sessions of the account before end in the same step: no name ever has the sessions of two accounts. Whoever signs in may make a group and be in it, which would be enough to keep a name: a group alone therefore does not hold it against someone the provider makes a super-admin, who could change that group anyway. The member who had the name then loses it: their sessions end, and the name and what its groups open are the newcomer's until it is taken out of them. Someone without rights thus keeps out no super-admin; between two people without any, the account that used the name last keeps it once a group holds it, and an admin looks at who made the group. Taking the name out of the groups frees it. A person renamed at the provider keeps nothing of the former name: an admin adds the new one.
- These accounts are those of one issuer. When `OIDC_ISSUER` changes, the groups still hold names that the new provider may give to other people: Mimicway refuses to start until `OIDC_FORMER_ISSUER` names the one that is left, which says that the groups were looked at.
- `OIDC_GROUPS_CLAIM`, `groups` by default, names the claim that holds groups or roles; one that starts with `/` is a path inside the claims (`/realm_access/roles`).
- `OIDC_ADMIN_GROUPS` lists the values of that claim that make a super-admin, besides `SUPER_ADMINS`.
- `OIDC_SIGN_IN_GROUPS` lists the values without which nobody signs in. Empty, whoever the provider lets in may sign in, and a line of the log says so at each start: right for the provider of a company, wrong for one where anyone opens an account.

**A certificate authority of the company** is given by `OIDC_CA_FILE`, for the calls to the provider only: the binary trusts the public authorities, and an internal provider often has none.

**The `KEYCLOAK_*` variables keep working** as they do today, password form included, and a line of the log advises the new mode.

## Judges

- A provider written by others, `oidc-provider` (certified by the OpenID Foundation), behind the end-to-end tests: it refuses a wrong verifier, a wrong redirect address, a code used twice. The tests sign in through the redirect, find neither the password form nor its route in that mode, and find both, working, with the `KEYCLOAK_*` variables alone.
- The table above, line by line, in the program and in the chart.
- The rule of the names, by a table: the first account, the same one again, another one while the name opens something and once it no longer does, several at once, after a restart, with another issuer; and, end to end, two accounts of the provider that take the same name one after the other.
- The conformance suite of the OpenID Foundation for clients, run by hand: a provider that misbehaves on purpose, one test for each check of the ID token above.
- A real Keycloak, run by hand, in both modes.

None of them sees a person renamed at the provider, nor the providers that need an account to be tried: Entra ID, Okta, Auth0, Google, GitLab. What is known of those comes from their documentation and the discovery documents they publish.

## Consequences

- Rights come from the provider at sign-in and last as long as the session: someone removed from a group there keeps them for 8 hours at most, or until the server restarts.
- Whoever fills a group with a name trusts the provider not to give it to two people: the name is then that of the account that used it last. It is what the password form trusts today, at each sign-in.
- A restart signs everyone out. So does a reload of the page, as before.
- Signing out ends the session here, not the one of the provider: on a shared machine, sign out there too.
- The page of the provider is reached by the browser, and its endpoints by the server: both need the way open. The server calls the hosts that the discovery document names, which may differ from the issuer's (Google has three).
- A provider reached inside a cluster under another address than its issuer is not covered: `KEYCLOAK_ISSUER` still is, in the former mode.

## What would change this decision

Several instances behind one address, which would have to share sessions and the key of the attempts; a need to end sessions from the provider (back-channel logout); groups of Mimicway that follow those of the provider.
