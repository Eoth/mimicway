[Français](../fr/administration.md)

# Administration: import, export, reset, dark mode

Open **Configuration** in the top bar to export, import, restore a backup or reset the instance, depending on your permissions. On narrow screens, open **Menu** instead. It also contains language and theme settings. Press **Escape** to close it.

## Export: save the whole configuration to a file

**"Export"** downloads a file holding the whole current configuration (every service, group and rule): handy to share a configuration with a colleague, version it, or keep a copy before a risky change.

![The Export button in the Configuration menu](screenshots/administration-export-button.png)

### Export one service or one group

The page of a service and each group of the "Groups" screen have their own **"Export"** button: the file holds that service, or every service of that group, with their rules. It is what another team needs to call the same mocks on their instance. It leaves out the members of the group and what automatic observation notes for itself. It holds the rules as they are, with the credentials you may have written in them: read it before you share it.

## Import: load a configuration from a file

**"Import"** loads a file exported earlier, whole or in part, or a [ready-made pack](#ready-made-packs). Before anything changes, the server compares the file with what is here, and the dialog says it for each group and each service:

- **New**: it will be added. A new group whose code is already taken here gets another one, and the dialog says under which address its services will answer.
- **Already here**: the same, nothing to do. A group of the same name stays as it is, its code, its members and its [data tables](data-tables.md) included.
- **Different here**: a service of that name exists with other settings or rules; the dialog names them. It stays as it is, unless you check **"Replace the one here"**.
- **Cannot be imported**: with the reason, a right you do not have for instance.

![The import of a file against changed services: one differs, with the rules that changed and a box to replace it, the other is already here](screenshots/administration-import-differences.png)

Then choose:

- **Add what is missing** (**Add and replace** once a box is checked) adds the new groups and services and replaces the ones you picked. The rest is left alone.
- **Replace everything**: the file replaces the whole configuration. The file has to follow the rules that creating its groups and services one by one would: if two of its services share a name in one group, for instance, the import is refused with that conflict and nothing changes. With authentication on, only super-admins have this button.
- **Cancel** leaves the configuration untouched.

![The import dialog for a file holding 1 service and 1 group, both new: Cancel, Replace everything or Add what is missing](screenshots/administration-import-dialog.png)

> An [automatic backup](backups-and-restore.md) of the previous state is written before the import (adding shares it with the changes of the same minute): a mistake can be undone.

## Ready-made packs

The `examples/` directory of the repository holds files to import as they are, then to change:

| Pack | What it answers |
|---|---|
| [oauth2-provider.json](../../examples/oauth2-provider.json) | An OAuth 2.0 and OpenID Connect provider: discovery, authorization with a code, tokens, user information, introspection, revocation. The client secret `wrong`, the code `expired` and the token `expired` give the errors. The tokens are opaque: no signed `id_token`. |
| [payment-flow.json](../../examples/payment-flow.json) | A payment API: create, read, list, capture, refund. The card `4000000000000002` is refused, an amount left out is an error, and the payment `unknown` does not exist. |
| [language-model.json](../../examples/language-model.json) | A language model behind the usual chat API: streamed answers, the same for the same question, and the failures an application has to live with. See [its page](language-model.md). |
| [devops-toolchain.json](../../examples/devops-toolchain.json) | The tools of a CI chain: GitLab, Jenkins, Wiki.js and Keycloak, in one group, with errors and delays now and then. |

Each payment and token is made up on the spot: a pack keeps nothing from one call to the next.

## Full reset

**"Reset"** deletes **every** service and group at once. It is destructive, so it is doubly guarded:

- An **explicit confirmation** is required: the confirm button only unlocks once you type an exact keyword, so it cannot be clicked by accident.
- A [special backup](backups-and-restore.md), out of reach of the normal rotation for 30 days, is written right before, to allow going back.

The keyword is `RESET`: the confirm button stays greyed out until it is typed exactly, in capitals.

![The reset confirmation with the keyword RESET typed: the "Reset everything" button is unlocked](screenshots/administration-reset-confirmation.png)

## Dark mode

The **"Dark"/"Light"** button of the navigation bar switches the visual theme. Your choice is remembered for your next visits; until you choose, the theme follows your browser or system preference.

## Language

The language selector of the navigation bar switches the interface between the available languages (English and French today). Your choice is remembered; until you choose, the interface follows your browser's language, and falls back to English. Error messages from the server follow the same choice.

## Requirements and limits

- No requirement: available in every installation.
- "Reset" is only shown to users allowed to use it (super-admins when [authentication](authentication.md) is on; otherwise, its display depends on a setting chosen by whoever runs your instance). Either way, the server checks the permission itself: hiding or showing the button is never the protection.
- The import of a part goes through one request per group and per service: if one fails, those before it stay, and importing the file again adds what is missing.
- Replacing a service replaces it whole, rules included: the import does not mix the rules of two versions.
