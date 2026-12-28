[Français](../fr/mocks-as-files.md)

# Mocks written as files

Mocks may live in the repository of the application, reviewed and versioned with it, and be the same in every environment. Mimicway then reads them from a directory, follows its changes, and changes nothing itself.

## Start

Give the directory in `MOCKS_DIR`:

```sh
MOCKS_DIR=./mocks ./mimicway
```

Each `.yaml`, `.yml` or `.json` file under it holds one service, one group, or a whole configuration, as **Export** gives it. The names of the files and their directories are yours: a name that starts with a dot is passed over, and so is every other kind of file.

A service, `mocks/orders.yaml`:

```yaml
name: orders
group_name: shop
is_mocked: true
rules:
  - name: An order
    method: GET
    sub_path: /orders/{id}
    response:
      headers:
        - { name: Content-Type, value: application/json }
      body:
        - type: Template
          template: '{"id": "{{path.id}}", "status": "paid"}'
```

Its group, `mocks/shop.yaml`, whose code is the first part of the address of its services (`/shop1/orders/orders/42`):

```yaml
name: shop
code: shop1
```

What a file leaves out has its usual value: `listen_path`, the target of a service that only mocks, `status: 200`, no condition. A text that reads as a number or as a date has its quotes: `value: '42'`. The easiest way to a first file is to make the mock in the interface of an instance without `MOCKS_DIR`, then to export it.

The [files that rules answer with](responses-and-templates.md#a-response-that-is-a-file-pdf-image-archive) come with an export, or stand under any name in the directory `files` at the root of the mocks: a rule finds one by its SHA-256 (`sha256sum invoice.pdf`).

## What changes when mocks are files

- **The files are read again when one of them changes**, whether it was saved, checked out by Git, or replaced behind a link, as Kubernetes does for a ConfigMap and git-sync for a revision. What did not change keeps its [state](service-state.md), its [collections](collections.md) and its place in the request log.
- **Everything or nothing.** When one file is wrong, the mocks stay those of the last good reading: the log and the interface say which file, and why. A server that starts on wrong files stops at once and says the same.
- **A key that nothing reads is refused**, with its place, as in `Unknown key: rules[0].methd.`: a misspelt one would otherwise be dropped in silence.
- **The interface and the API change no mock**: a change is answered with a 409 that says so. Reading, testing a rule, the request log, [checks](verify-calls.md), resets between two tests, states and situations work as usual. So do the observation and the recording of a service, except saving what they propose, and automatic mode.
- The configuration kept in `DATA_PATH` is neither read nor changed: without `MOCKS_DIR`, it is back as it was. The [API tokens](authentication.md#api-tokens) keep the groups they were given, by their names alone: a token opens again a group that goes and comes back, and opens nothing of a group that has another name. Started without `MOCKS_DIR`, Mimicway takes from the tokens the groups that only the files had. `DATA_PATH` still holds the API tokens and the files that rules answer with. Raw TCP mocks have a file of their own there, which the interface still changes.

## Check the files in CI

```sh
mimicway validate mocks
```

The command reads the directory as the server does, starts nothing and connects nowhere. It exits with 0 when the server would load it, else with 1 and a line per problem, in the words of the interface:

```text
orders.yaml: The rule name is required.
team/pay.yaml: A service named "pay" already exists in this group.
```

## Completion in the editor

`mimicway schema` prints the JSON Schema of these files. Kept beside the mocks, under a name that ends with `.schema.json` and is therefore not read as mocks, it gives an editor their keys, their values and their mistakes:

```sh
mimicway schema > mocks/mimicway.schema.json
```

A JSON file names it with `"$schema": "./mimicway.schema.json"`. For the YAML extension of Visual Studio Code, the first line of a file names it:

```yaml
# yaml-language-server: $schema=./mimicway.schema.json
```

## Requirements and limits

- No requirement: available in every installation. Without `MOCKS_DIR`, nothing changes.
- A change is seen when the system tells it. It does not for a file changed on another machine of a network file system, nor in some shared folders of Docker Desktop. A system also has a number of files it can watch, which an editor open on a large project may take: the interface then says that changes are not seen. In these cases, `POST /api/config/reload` (super-admin), or the button of the interface, reads the files again; it answers 204, or 400 with the problems.
- A link to a file is followed, and so is what it leads to; a link to a directory is not, except on the way to `MOCKS_DIR` and for `files`. `DATA_PATH` is passed over when it is under the mocks. Directories nest 16 levels deep, a file of mocks holds at most 64 MiB, and a file that a rule answers with 10 MiB, `MAX_FILES_BYTES` together.
- With [authentication](authentication.md) on, the admins and the members of a group are those its file names.
- A change of the files is not checked against `PROXY_ALLOWED_TARGETS`: a call to a target out of the list is refused when it is made.
