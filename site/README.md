# The site

<https://eoth.github.io/mimicway/> shows what Mimicway does, with a demonstration to try in the page. It is built from this folder and published by [the Site workflow](../.github/workflows/site.yml), at each change of it on `develop` and after each release.

```sh
node site/build.mjs
python3 -m http.server --directory site/dist 8080      # then open http://localhost:8080
```

It says only what the latest release does: a feature still in development waits for its release. Someone who has never heard of a mock must understand it: no word of the trade outside the parts folded "For developers".

## Add or correct a language

Each file of [`languages/`](languages/) holds every sentence of the site in one language.

1. Copy `languages/en.json` or `languages/fr.json` under the code of the language: `es.json`, `de.json`.
2. Translate the text on the right of each line. The name on the left stays as it is, and so do the parts in `{braces}` and in `<tags>`.
3. Run `node site/build.mjs`. It names each sentence that is missing.

Nothing else has to change: the build finds the file, writes the page in the folder of the language and adds it to the menu of the others.

## Where things are

| File | Holds |
|---|---|
| `languages/*.json` | The words. |
| `theme.css` | The look alone, on the [colors of the interface](../frontend/design-system.md). |
| `index.html` | The page, with the names of the sentences that fill it. |
| `demo.mjs`, `weather.json` | The demonstration: the states to choose from, and the mocks that answer. |
| `choices.css` | Which state the choice shows. |
| `recorded.json` | What a real Mimicway answered. Never edited: `node site/record.mjs` writes it, and the CI compares it with the current binary. |
| `service/` | The real API of the demonstration, for whoever loads its mocks. |
