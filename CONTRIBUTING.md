# Contributing to Mimicway

Thank you for helping. Bug reports, documentation fixes, translations and code are all welcome. This page says how to get a change merged quickly.

Security issues are the exception: never in a public issue, see [SECURITY.md](SECURITY.md).

## Before you start

- **Bugs**: open an issue with the bug template; a failing request (method, path, headers, body) and the service configuration that produced it save most of the back and forth.
- **Features**: open an issue first, or comment on the matching [roadmap](ROADMAP.md) item, so that the design is agreed before the code. Mimicway keeps a few promises, listed at the top of the roadmap (one program, nothing hidden, no telemetry, every outbound flow opt-in, light for the machine, usable without a developer, accessible, easy to review); a change that bends one of them needs that discussion.
- **Small fixes** (typos, wrong docs, obvious bugs): a pull request alone is fine.

## Set up

Rust 1.85 or later, Node.js 22.12 or later. The bootstrap scripts build everything: `scripts/bootstrap-windows.ps1` first installs Rust and Node.js with winget when they are missing; `scripts/bootstrap-linux.sh` checks their versions and, when one is missing or too old, says where to install it, without downloading anything itself.

```bash
cd frontend && npm ci && npm run build && cd ..
cargo build
DATA_PATH=./data ./target/debug/mimicway     # http://localhost:7342
cd frontend && npm run dev                     # UI with hot reload on http://localhost:5173
```

`npm ci` runs no install script of the dependency tree: `frontend/.npmrc` sets `ignore-scripts`, as the CI and the image do, and nothing in the build, the tests or `npx playwright install chromium` needs one.

## Checks

CI runs the ones a pull request needs: each job runs when a file it checks changes (`scripts/ci-plan.mjs` maps files to jobs), and the `CI passed` check fails when a job that had to run did not pass. Run the ones your change touches before pushing.

```bash
cargo fmt --check
cargo clippy --all-targets --features tcp-mock -- -D warnings
cargo test --features tcp-mock
cargo deny check                       # when Cargo.toml or Cargo.lock change
cd frontend && npm test                # unit tests, including translation checks
cd frontend && npm run format:check    # the interface and scripts/ follow Prettier (npm run format rewrites them)
cd frontend && npm run test:e2e        # with Mimicway running, see frontend/e2e/README.md
```

The fuzz targets (`fuzz/`; `src/fuzzing.rs` says what each one checks) build with a nightly toolchain and [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz), against the server's lock file: `cp Cargo.lock fuzz/ && cargo +nightly fuzz run config_import -- -max_total_time=300`. CI runs them five minutes on a pull request that changes the server, and an hour every week; a crash becomes a fix with its regression test.

The scale test counts, with Callgrind, the instructions that each family of inputs costs at n, 2n and 4n (rules for one request, services, requests, conflict search, configuration load and save, suggestions, script values, observed exchanges and the eviction of their endpoints), and fails when one grows faster than the growth written next to it in `src/scale_probe.rs`: `node scripts/scale-test.mjs`, with valgrind installed (`apt-get install valgrind`), about a minute. A change that can make a cost grow with the size of a configuration or of the traffic gets its family there; a change made for speed is counted before and after with the same probe, and the numbers go in its commit message ([decision 2](decisions/0002-performance-is-judged-by-growth.md)).

What Mimicway weighs has budgets, written in `scripts/budgets.mjs` with what each one counts: the release binary of each target, the image, the interface at first load, the memory an instance holds at rest, and no wake-up at rest. CI fails above a budget, and when a measure falls well under it. A budget goes down with the measure; it goes up only with a line in the changelog that says what the user gets for it, or the security update that needs it.

The Kafka feature builds librdkafka from source: it needs cmake, a C toolchain and, on Linux, the libcurl headers (`libcurl4-openssl-dev` on Debian and Ubuntu). Then `cargo test --features messaging-kafka`.

## Coding style

Each language follows a published style, applied by a tool that CI runs; a contribution follows it.

| Language | Style | Checked by |
|---|---|---|
| Rust | The [Rust Style Guide](https://doc.rust-lang.org/style-guide/), as `cargo fmt` applies it with its default settings, and the default lints of [Clippy](https://doc.rust-lang.org/clippy/), no warning allowed | `cargo fmt --check`, `cargo clippy -- -D warnings` |
| JavaScript, Svelte, CSS and HTML (`frontend/`, `scripts/`) | [Prettier](https://prettier.io)'s style with the settings of `frontend/prettier.config.js` (120 columns, single quotes), and no warning of the Svelte compiler | `npm run format:check`, `npm run build` |
| All | Comments, test titles and messages in English; visible texts through `t()` or `tr()`; colors, sizes and spacing from the design system's tokens | `scripts/check-french-comments.mjs`, the translation and design system tests |
| French messages (`src/locales/fr.json`, `frontend/src/locales/fr.json`) | Spelled right, `« »` around a value, a non-breaking space before `:`, `;`, `!` and `?` | `scripts/check-french-spelling.mjs`, with the dictionary of the Debian and Ubuntu package `wfrench` |

A warning that is wrong for one place is silenced there, with its reason: `#[allow(...)]` in Rust, a `svelte-ignore` comment in a component. A change of form only, such as a new formatter version, goes in a commit of its own, listed in `.git-blame-ignore-revs`.

## What a good change looks like

- **One logical change per commit**, with a [Conventional Commits](https://www.conventionalcommits.org) message in English, in the imperative (`fix(proxy): keep the query string on rule-level proxying`). The body says why: the cause, what was measured, what was traded off. Code comments are in English and explain why the code is the way it is today; history belongs in the commit message. CI fails on a French comment or test title (including the names of end-to-end scenarios) in the paths listed by `scripts/check-french-comments.mjs`.
- **A new feature comes with its tests**, in the automated suites the CI runs: unit tests for its logic (Rust or Vitest), and an end-to-end scenario when it changes what someone does in the interface. A pull request that adds a feature without them is not merged.
- **A bug fix comes with the test that failed before it.**
- **Tests sit next to the code**: Rust tests below `#[cfg(test)]` or in a sibling `tests.rs`, UI tests in `frontend/src/tests/`, end-to-end scenarios in `frontend/e2e/`.
- **No `unsafe`**, tests included: the crate forbids it. The global allocator in `alloc/` is the one exception, kept to what an allocator cannot do without; another need for `unsafe` code is a decision for the maintainers. A setting read from an environment variable goes through a lookup (`src/settings.rs`), so that a test passes its own values instead of changing the environment that the tests running beside it share.
- **A new dependency is justified** in the commit message (what it replaces, its size, its license); `cargo deny` must pass.
- **Every visible text is translatable.** Write the English sentence once, where it is used: `t("...")` in the UI, `tr("...", &[...])` in the server, with `{0}`, `{1}` placeholders for values. Add the French translation to `frontend/src/locales/fr.json` or `src/locales/fr.json`; the tests fail on a missing or unused entry. Data (names, URLs, values typed by users) is never translated: mark it `translate="no"` in the UI.
- **The docs follow the code.** Update the README, the guide and `CHANGELOG.md` (section `Unreleased`) in the same pull request. A new environment variable goes into the README's configuration table; a new outbound connection into the security model (`docs/en/security.md`).
- **The docs exist in English and French, page for page.** `docs/en/` and `docs/fr/` hold the same file names, `README.md` and `README.fr.md` mirror each other, and each page starts with a link to its other language. Change both languages in the same pull request: CI fails when a page, a screenshot, a heading or an image exists in one language only (`node scripts/check-doc-translations.mjs`). If you do not write French, say so in the pull request and a maintainer completes the translation before merging. Screenshots are never edited by hand: `npm run docs:screenshots` (see `frontend/e2e/README.md`) takes each one in both languages. A text of the interface that is reworded or removed may show in several of them: take them all again, look at each image that changed, and keep those whose content did (the Kafka ones need a binary built with `--features messaging-kafka`, the raw TCP ones with `--features tcp-mock`).
- **The interface follows its design system**, Phasme ([frontend/design-system.md](frontend/design-system.md)): colors, sizes and spacing come from `frontend/src/tokens.css`, a class two components need lives once in `frontend/src/app.css`, and `npm test` fails on a literal color, a variable defined nowhere or a contrast under WCAG AA. `npm run design:preview` shows every token and shared class in both themes.
- **Accessibility holds**: visible labels, keyboard access, a visible focus, 4.5:1 contrast for text and 3:1 for the boundaries of controls, in both themes.

## Adding a language

1. Copy `frontend/src/locales/fr.json` and `src/locales/fr.json` to `<code>.json` and translate the values, keeping every `{0}` placeholder.
2. Register the language: `loaders` and `LOCALES` in `frontend/src/lib/i18n.svelte.js`, the `Language` enum and its catalogue in `src/i18n.rs`.
3. `npm test` and `cargo test` check that the catalogues are complete.

A native speaker's review is welcome on every translation pull request.

## Releasing

1. Rehearse: push a change of `.github/workflows/release.yml`, or of a script it runs, to `develop`, or run the Release workflow by hand (Actions > Release > Run workflow). It then does everything a tag does except publish: the binaries of the five targets, their archives (named by the commit), an installation with Homebrew and with Scoop, the second builds compared with the first, the SBOMs. Only the push of a tag runs the `release`, `image`, `channels` and `docker-hub` jobs.
2. Set the new version in `Cargo.toml`, `frontend/package.json` and `charts/mimicway/Chart.yaml` (run `cargo build` and `npm install` to update the lockfiles), and in the examples of README.md (download section, Helm), k8s/README.md, SECURITY.md (verifying a release) and docs/*/security-review.md.
3. In `CHANGELOG.md`, rename the `Unreleased` section to `[x.y.z] - YYYY-MM-DD` and add a new empty `Unreleased` above it.
4. Commit, then push a tag `vx.y.z` on that commit.
5. Approve the deployment: the `release` and `image` jobs run in the `release` environment, which waits for a maintainer's approval (Actions > the run > Review deployments). Nothing is published before it.

The release workflow checks that the tag, both versions and the changelog agree, builds the binaries for every platform with the UI inside, builds the Linux ones a second time on other machines and stops if a byte differs, publishes the image to GHCR, attaches SBOMs and checksums, a signature per file and the provenance of all of them, attests everything, signs the image, and creates the GitHub release with the changelog section as notes. The first time, make the `mimicway` package public in the GitHub package settings, and create the `release` environment with a required reviewer (Settings > Environments). No checkout of the workflows keeps the job's token, and no job that may write the contents or the packages of this repository runs outside that environment: `node scripts/check-workflows.mjs`, run by the CI, fails otherwise.

The Helm chart has the version of the release too (`charts/mimicway/Chart.yaml`, `version` and `appVersion`), and is published to GHCR by the `image` job: the first time, make the `charts/mimicway` package public as well.

The package managers get the release from the `channels` and `docker-hub` jobs, once it is published. Each place is named by a variable of the `channels` environment (Settings > Environments, limited to the tags `v*`), next to a token that may write there and nowhere else; a place without a name gets nothing.

| Place | To create | Variables | Secret |
|---|---|---|---|
| Homebrew | a repository `homebrew-tap` | `HOMEBREW_TAP` = `<owner>/homebrew-tap` | `HOMEBREW_TAP_TOKEN`, fine-grained, contents of that repository |
| Scoop | a repository `scoop-bucket` | `SCOOP_BUCKET` = `<owner>/scoop-bucket` | `SCOOP_BUCKET_TOKEN`, the same |
| winget | a fork of `microsoft/winget-pkgs` | `WINGET_FORK` = `<owner>/winget-pkgs` | `WINGET_FORK_TOKEN`, the same; the job prints the address where you open the pull request |
| Docker Hub | a public repository | `DOCKERHUB_IMAGE` = `docker.io/<owner>/mimicway`, `DOCKERHUB_USERNAME` | `DOCKERHUB_TOKEN`, an access token that reads and writes |

A rehearsal installs the archives with Homebrew and Scoop, from the same files (`scripts/check-channels.sh`), without any of these accounts.

Every binary is built with the Rust version of the Dockerfile's base image (`FROM rust:…`), the Linux ones by the Dockerfile itself, so that anyone can rebuild them ([SECURITY.md](SECURITY.md#rebuilding-a-release)). Dependabot proposes a newer image every month: to release with a newer Rust, merge that pull request first.

## Licensing

Mimicway is under the [MIT license](LICENSE). By contributing, you agree that your contribution is licensed under the same terms, and you certify what the [Developer Certificate of Origin 1.1](https://developercertificate.org) states: you wrote the contribution, or otherwise have the right to submit it under an open source license, and you accept that it and the record of it are public. Opening the pull request is that certification; no `Signed-off-by` line is needed.

## Conduct and governance

Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md). Who decides what, and how a decision is contested: [GOVERNANCE.md](GOVERNANCE.md).
