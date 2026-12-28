# 6. Recording: a personal value is replaced where it stands

Accepted, 2026-12-28, after a second reading that asked for changes; all are below.

## Context

A recording (decision 5) writes in its rules what the requests asked and what the backend answered. Credentials of the requests are left out; people are not. A mock recorded from a real backend therefore carries names, e-mail addresses, phone and account numbers into the configuration file, its backups, its exports and the repositories they end in (U24). A token held by an answer is written too.

The answer must still be the one the application knows: same structure, same bytes everywhere else, since the promise of a recording is judged byte for byte. And the same person must stay the same person from one answer to the next, or the screens of the application no longer hold together.

## Options

How a value is found and replaced in a body:

1. **Read the body, change the values, write it again.** Short to write, but a JSON or XML document written again is another document: order of keys, spaces, escapes, numbers (`1.0`, `1e3`), entities, comments, namespace prefixes.
2. **Collect the values, then search and replace them in the text.** Every byte that is not a value found is kept, but a first name (`Rose`, `Martin`) is also a word, a city, a part of an identifier: other fields change with it.
3. **Read the body to know where each value stands, and replace those bytes only.**

What takes the place of a value: a fixed mask (`***`), which breaks the forms that check it and makes all customers one; the value itself hashed, which has not its shape; or fake data of the same kind.

What a request that held a personal value asks for at replay: the value (it is then in the file), nothing (the request is taken for any other), or the shape of the value.

## Decision

**A value is replaced where it stands** (option 3). A reader goes over the text once and gives, for each field, the names it is under and the place of its value in the bytes: the strings and numbers of a JSON text, the texts and attributes of an XML or HTML one, the pairs of a form, and, inside a value, the document it may itself hold (JSON in a string, XML in a CDATA section). The reader goes without recursion and climbs four names at most from a field, so that a text costs its length whatever its depth; it never refuses a text: one it cannot follow is read as plain text, and whatever it says, only the bytes of a recognised value change. A value written with escapes (`\u0040`, `&#64;`, `%40`) is recognised by what it says and replaced as it is written.

**A value is recognised by the name of its field, by its shape, or by both.** The table is at the top of `src/server/recording/personal.rs`:

| Kind | By its shape alone, anywhere in a text | By the name of its field |
|---|---|---|
| E-mail address | yes, but for the name of an image (`logo@2x.png`) and the address of a repository (`git@github.com:…`) | |
| IBAN | yes, its check digits right | |
| Payment card | a whole value of the prefix and length of a network, its Luhn digit right | |
| Phone number | written with `+` and a country, or ten digits after a `0`, in pairs, or as a whole value | any other form |
| National identifier (NIR, NINO, DNI and NIE, codice fiscale, SSN with its dashes) | a whole value, its check digit right where it has one | Steuer-ID, SSN without dashes |
| First, last, full name | | yes; `name` alone only beside something else that says a person; not `userName`, an account, nor a word that names nobody (`Admin`) |
| Street line, birth date | | yes |
| City and postcode | | beside a street line or a name of a person |
| Credential held by an answer | a JWT, `Bearer …`, a private key, an address with a password | the names decision 5 already knows, when the value is one word with a digit, but for what they say of a credential (`passwordChangedAt`) |

**A value recognised once is recognised everywhere in the recording**, where it is a whole field or a whole segment of a path: a token read in an answer comes back in the next address, a name in the box of a search. A city alone and a credential of fewer than eight signs are not looked for that way: `Paris` and `123` are too often something else. So is a name of one word: a last name is not looked for in a field whose name says something else, and a first name only in the fields of a request, where a search is written.

**An address is read by its parts**, wherever it is written in a text or in a header: each segment of its path, decoded, by its shape or because it is known, and the fields of its query and of its fragment.

**What holds texts about fields is not read by the names of those fields** (`{"errors": {"lastName": ["is required"]}}`).

**What takes its place is a seeded placeholder**, `{{"<seed>" | fake(LastName)}}`, whose value follows the country of the service and which the user can edit like any other. The seed is a keyed hash (HMAC-SHA-256, cut to 50 bits) of the value, its case, spaces and separators set aside; the key is drawn when the recording starts, stays in memory and is forgotten with it. The same person gets the same name in every answer of a recording, another one in the next recording, and nobody who reads the file can try the names of a directory against the seeds. A full name is the first name and the last name of its words, so that it agrees with the answers that give them apart; a city and its postcode, read side by side, share one seed.

**Where no kind of fake data fits, the value is drawn at once**: a token, a card number, a national identifier, a birth date and any number that a JSON text writes without quotes become a value of the same length and the same signs (a digit for a digit, a letter for a letter), drawn from the same keyed hash and written in the rule. A birth date stays a date in the same form, a number keeps its length without a leading zero. The check digit of a card or of an identifier is not computed again: a valid one could be somebody's.

**A condition on a personal value asks for its shape.** A field recognised by its shape is asked to match the pattern of its kind, which takes no value of another kind; one recognised by its name is asked to be there. A segment of the path that is or holds such a value becomes a parameter of the sub-path with the same condition; the requests are grouped by the path so written, so that the last answer is kept and the others counted, and such a rule comes after those of a path written literally. Every replacement has the shape its condition asks for, in the six countries: the application may send back what it read. A body that holds a personal value is never compared as a whole, as for a credential. Two requests that differ by nothing else get the same rule, and the panel counts them, as it does today.

**The headers of an answer** are all read by shape, and by the names of the parameters of an address they hold; there, a name is drawn letter by letter, since an address takes neither a space nor an accent. The names of the fields themselves are read by shape too (`{"someone@example.com": …}`); a request's condition is never written on such a name.

**The addresses that lead to a service of Mimicway are rewritten first** (decision 5): cut by a placeholder, an address would no longer be recognised.

**It is always done**, whatever the recording: who records does not know what the backend will answer. The panel lists the fields replaced, by name and kind, never a value; the user keeps one or adds one, by its name, for the whole recording. The choices live and are forgotten with it, and a credential of a request is never written, neither in a condition nor in a path, whatever they say: the user keeps what the answers hold. What a request gives as a credential, by its name or its form, counts wherever it comes back in the requests, even one plain word (a password without a digit), which is no reason to change that word in the answers. A field is chosen by its own name or by a longer one, as the rules show it (`user.pseudo`), the longest first, in the requests and in the answers alike. The panel shows a name of a field that the traffic wrote beside a value (`{"name": "lastName", "value": …}`) only when it is made of known words and nothing else.

**A recorded exchange counts for what it weighs once replaced**: the promise that what was recorded without a word can be saved holds, but for a value known from another answer and repeated thousands of times under a name that says nothing: the panel then says, before it is asked, that the save would be refused.

**The rules suggested from observed traffic go through the same step** (`src/server/recording/suggested.rs`), those automatic mode saves included, with no choice of fields: a user edits the rule in its form. One key serves all the services, drawn when Mimicway starts, so that a customer keeps one name along a chain of services and a rule stays the same from one save of automatic mode to the next. A suggestion chooses the field that tells the answers apart: one that holds nothing personal wins. When only a personal value does, one rule is left, chosen by what it answers alone: the lowest status, then the longest body (the last answer, or the one most calls got, would change the rule from one call to the next). The others are counted. A script that would write a personal value gives way to the suggestion without lists, and a field whose very name is personal is never repeated in an answer nor asked for by a condition. The name of somebody counts there as it was written: `page` stays a field, whoever Mr Page is. Paths that become one route bring rules that ask for more or for less: those that ask for more are read first, and automatic mode puts a new rule before the one it saved that would hide it.

## What is not seen

The page of the documentation and the panel say it: a name in a sentence, an image, a field whose name says nothing or is in another language, a name in a path, an account name or an internal number that designates a person, a body in a format that is neither JSON, XML, HTML nor a form (only shapes are read there), an address at a domain that starts with `odata.`, `microsoft.graph.` or `microsoft.dynamics.` (OData writes `orders@odata.count` for the name of a field). The placeholder is ASCII or UTF-8: an answer that declares another charset may show an accent wrongly.

## Consequences

- The proof is a search in the bytes of the saved file, for values drawn under every name and in every format of the table, not a reading of the code.
- An application that decodes the token it receives (the claims of a JWT) no longer can. It needs a token written by hand in the rule, or that field kept as it is.
- A placeholder is longer than most values: an answer of 450 kB that lists 3,000 customers may weigh twice as much in the configuration, and a recording holds fewer of them.
- Two customers looked up by their e-mail address alone get the last answer: the file cannot tell them apart without holding something of the address.
- The fake e-mail address of a customer does not repeat their fake name.

## Reversible

The replacement is one step between the recorded exchanges and their rules: without it, recordings are written as before. Rules already saved are ordinary rules and need nothing.

## What would change this

- Users who record look-ups by e-mail address and need each answer: a condition on the fake value itself, which the application sends back once it has read it in an answer.
- A field replaced by mistake often enough to break the replay of an application (users say it by the fields they keep).
