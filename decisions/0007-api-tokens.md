# 7. API tokens: what a script may do, and what it never keeps

Accepted, 2026-12-28.

## Context

With authentication on, only a person who signs in through Keycloak calls the management API. A CI job that prepares mocks, or a test that checks what the application called, had to hold someone's password. It needs a credential of its own, that does less and ends.

A credential in a CI leaks more often than a password: in a log, a fork, an old job. So the question is less what a token may do than what is left once it is found and revoked.

## Options

- **Accounts of the identity provider** (Keycloak's client credentials). Nothing to build here, but each team asks the administrators of the realm for a client per job, and the rights still have to be written here.
- **Signed tokens** (JWT made by Mimicway). Nothing to keep on the server but a key; but a revoked token needs a list all the same, and whoever reads the key makes any token.
- **Random secrets, kept as hashes.** The server reads a list at each call; revoking is removing a line.

## Decision

**A random secret of 256 bits, of which the server keeps the SHA-256.** A slow hash protects a password someone chose; there is nothing to guess here. It starts with `mimicway_`, so that a scanner of leaked secrets finds it, and so that it is never taken for a token of a person, nor sent to Keycloak.

**An end is mandatory**, 366 days at most. A token without an end is the one nobody remembers.

**What it may do is what a person may do, less.** `read` is a member of its groups who only asks; `write` is an admin of its groups; `admin` is a super-admin. A test tries every route of the API with each of them and with the person it is compared to. Two differences, so that nothing of a stolen token outlives it:

- only an admin token changes a group itself: a `write` token that could add members would make its thief one;
- no token, not even an admin one, creates or lists tokens; and automatic observation, which goes on by itself, is refused to a `write` token.

An admin token can still do lasting harm, as a super-admin can: it names members and replaces the configuration. It is there for whoever restores or resets an instance from a script.

**Super-admins create them**, not the admins of a group: one place to see and revoke them all. This can be widened later without changing a token.

**They are in a file of their own**, outside the configuration: a file someone exports and shares, or a backup restored, neither gives a token away nor brings a revoked one back. A file that cannot be read stops the server, which would otherwise write an empty list over it.

**A token holds names of groups, and follows them.** Anyone who signs in may create a group: if a token kept the name of a deleted group, whoever took that name would fall under it. So a group that goes leaves the tokens at once, and one that is renamed is renamed in them. A configuration replaced whole keeps the groups whose names are in the new one. When the configuration is read from files (`MOCKS_DIR`), nobody who signs in creates a group, and the files come and go with the branches of a repository: a token then keeps the names it was given, and opens the groups that have them.

**A call is judged twice**: when it arrives, and once its body has come, which takes as long as the caller wants. Revoking stops at once what has not begun to act.

**A revocation the disk refuses is said, and stays in the list** until the file no longer holds the token: it is refused meanwhile, but a restart would bring it back.

## Consequences

- A token does not end with the account of the person who created it: the list says who that was.
- The groups are in two files. A server killed between a group renamed in the configuration and the same change in the tokens starts with tokens that name a group no longer there: they lose it, and an admin creates them again. They never gain one.
- Moving an instance means copying `api-tokens.json` too.
- Nothing yet says who changed what: the audit log to come will name the token (`token:<name>`, as the server log does already).

## What would change this decision

A need for tokens per service, or for admins of groups to make their own; an instance spread over several processes, which would have to share the list.
