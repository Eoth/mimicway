// Keeps the security reviewer's page (docs/<language>/security-review.md) in step with what it repeats, each between a
// `<!-- name:start -->` and a `<!-- name:end -->`: the outbound flows of the security model, the settings and defaults of
// the README, the number of crates (crate-budget.mjs) and the advisories that do not apply (every osv-scanner.toml).
// Those sources are held to the code elsewhere: the flows and the numbers by tests/report.rs, the names of the settings
// by `settingsOfTheCode` below, the crates by the budget; who may call what is written in the page itself and held by
// src/server/api/access_tests.rs. The default of a setting that is not a number is read by nobody.
//
//   node scripts/security-review.mjs --write          rewrites those parts of both pages
//   node scripts/security-review.mjs --vex <version>  prints the advisories as an OpenVEX document, for a release;
//                                                     nothing when there is none (the format refuses an empty list)
// The check itself is a test: node --test scripts/*.test.mjs
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { osvExceptions, repositoryLists } from './check-exception-dates.mjs';
import { CRATE_BUDGET } from './crate-budget.mjs';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = (file) => readFileSync(path.join(root, file), 'utf8');

const LANGUAGES = {
  en: {
    readme: 'README.md',
    configuration: '## Configuration',
    flows: '## Every outbound network flow',
    none: 'None today.',
    advisories: ['Advisory', 'Read by', 'Why it does not apply', 'Looked at again by'],
  },
  fr: {
    readme: 'README.fr.md',
    configuration: '## Configuration',
    flows: '## Chaque flux réseau sortant',
    none: "Aucun aujourd'hui.",
    advisories: ['Avis', 'Lu dans', "Pourquoi il ne s'applique pas", 'Revu avant le'],
  },
};
export const pageOf = (language) => `docs/${language}/security-review.md`;

/** The rows of the first table under `heading`, header included, the `|---|` line left out, as lists of cells. */
export function tableUnder(page, heading) {
  const lines = page.split('\n');
  const from = lines.indexOf(heading);
  const start = lines.findIndex((line, i) => i > from && line.startsWith('|'));
  if (from < 0 || start < 0) throw new Error(`no table under "${heading}"`);
  const end = lines.findIndex((line, i) => i > start && !line.startsWith('|'));
  return lines
    .slice(start, end < 0 ? undefined : end)
    .filter((_, i) => i !== 1)
    .map((line) =>
      line
        .slice(1, line.lastIndexOf('|'))
        .split(' | ')
        .map((cell) => cell.trim()),
    );
}

const table = ([header, ...rows]) =>
  [header, header.map(() => '---'), ...rows]
    .map((cells) => `| ${cells.join(' | ')} |`)
    .join('\n')
    .replace(/\| --- /g, '|---')
    .replace(/---\ \|/g, '---|');

/** Every advisory ignored, once, with its reason, its date and the lists that ignore it. */
export function advisories(osvTexts) {
  const found = new Map();
  for (const [file, text] of Object.entries(osvTexts)) {
    for (const { id, date, reason } of osvExceptions(text)) {
      const known = found.get(id);
      if (!reason) throw new Error(`${file}: ${id} has no reason that could be read, between double quotes`);
      if (known) known.files.push(file);
      else found.set(id, { id, date, reason, files: [file] });
    }
  }
  return [...found.values()];
}

/** The parts of the page in `language`, by name. */
export function partsOf(language, osvTexts) {
  const names = LANGUAGES[language];
  const ignored = advisories(osvTexts);
  const lines = (text) => `\n${text}\n`;
  return {
    crates: String(CRATE_BUDGET),
    flows: lines(
      table(tableUnder(read(`docs/${language}/security.md`), names.flows).map((cells) => cells.slice(0, 3))),
    ),
    settings: lines(table(tableUnder(read(names.readme), names.configuration).map((cells) => cells.slice(0, 2)))),
    advisories: lines(
      ignored.length === 0
        ? names.none
        : table([names.advisories, ...ignored.map((a) => [a.id, a.files.join(', '), a.reason, a.date])]),
    ),
  };
}

/** `page` with each part written between its markers. */
export function withParts(page, parts) {
  let text = page;
  for (const [name, content] of Object.entries(parts)) {
    const [start, end] = [`<!-- ${name}:start -->`, `<!-- ${name}:end -->`];
    const pieces = [text.split(start), text.split(end)];
    if (pieces.some((p) => p.length !== 2) || pieces[0][0].length > pieces[1][0].length) {
      throw new Error(`one ${start} then one ${end} are expected`);
    }
    text = `${pieces[0][0]}${start}${content}${end}${pieces[1][1]}`;
  }
  return text;
}

/**
 * The environment variables the server's code names: text constants in capitals, with an underscore (`PORT` aside), in
 * the code compiled into the binary. Those that are no setting of Mimicway are named here, each with its reason.
 */
export function settingsOfTheCode() {
  const NOT_SETTINGS = new Set([
    // Read by the HTTP client, for the operator's proxy: the security model describes them with the flows.
    ...['HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY', 'NO_PROXY'],
    // Read when Mimicway is built.
    ...['CARGO_PKG_VERSION', 'CARGO_MANIFEST_DIR', 'OUT_DIR', 'MIMICWAY_COMMIT'],
  ]);
  const files = execFileSync('git', ['ls-files', '--cached', '--others', '--exclude-standard', '--', 'src'], {
    cwd: root,
    encoding: 'utf8',
  })
    .split('\n')
    .filter(
      (file) =>
        file.endsWith('.rs') &&
        !/(^|[/_])(tests?|judge|test_\w+|\w+_(tests?|judge)|fuzzing|scale_probe)(\/|\.rs$)/.test(file),
    );
  const names = new Set();
  for (const file of files) {
    const [code] = read(file).split(/^#\[cfg\(test\)\]\n(?:pub(?:\(crate\))? )?mod \w+ \{$/m);
    for (const [, name] of code.matchAll(/"([A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+|PORT)"/g)) {
      if (!NOT_SETTINGS.has(name)) names.add(name);
    }
  }
  return [...names].sort();
}

/** The advisories as an OpenVEX document (https://github.com/openvex/spec), or null when there is none. */
export function vex(ignored, version, timestamp) {
  if (ignored.length === 0) return null;
  return {
    '@context': 'https://openvex.dev/ns/v0.2.0',
    '@id': `https://github.com/Eoth/mimicway/releases/download/v${version}/mimicway-${version}.openvex.json`,
    author: 'Mimicway maintainers',
    timestamp,
    version: 1,
    statements: ignored.map(({ id, reason }) => ({
      vulnerability: { name: id },
      products: [
        { '@id': `pkg:cargo/mimicway@${version}` },
        { '@id': 'pkg:oci/mimicway?repository_url=ghcr.io/eoth/mimicway' },
      ],
      status: 'not_affected',
      impact_statement: reason,
    })),
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [, osvTexts] = repositoryLists(root);
  const [option, version] = process.argv.slice(2);
  if (option === '--write') {
    for (const language of Object.keys(LANGUAGES)) {
      const page = pageOf(language);
      writeFileSync(path.join(root, page), withParts(read(page), partsOf(language, osvTexts)));
    }
  } else if (option === '--vex' && version) {
    const document = vex(advisories(osvTexts), version, new Date().toISOString());
    if (document) console.log(JSON.stringify(document, null, 2));
  } else {
    console.error('usage: node scripts/security-review.mjs --write | --vex <version>');
    process.exit(2);
  }
}
