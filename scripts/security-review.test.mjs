// Tests of the security reviewer's page: its generated parts are up to date in both languages, its commands are the
// same, the README lists the settings the code reads, and what would make it lie is seen.
// Run with: node --test scripts/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { repositoryLists } from './check-exception-dates.mjs';
import { thirdPartyCrates } from './crate-budget.mjs';
import { advisories, pageOf, partsOf, settingsOfTheCode, tableUnder, vex, withParts } from './security-review.mjs';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = (file) => readFileSync(path.join(root, file), 'utf8');

test('the generated parts of both pages are up to date (node scripts/security-review.mjs --write)', () => {
  const [, osvTexts] = repositoryLists(root);
  for (const language of ['en', 'fr']) {
    const page = read(pageOf(language));
    assert.equal(page, withParts(page, partsOf(language, osvTexts)), pageOf(language));
  }
});

test('the README lists the settings the code reads, no other', () => {
  for (const readme of ['README.md', 'README.fr.md']) {
    const listed = tableUnder(read(readme), '## Configuration')
      .slice(1)
      .map(([name]) => name.replaceAll('`', ''));
    assert.deepEqual(listed.sort(), settingsOfTheCode(), readme);
  }
});

test('both pages give the same commands', () => {
  const commands = (page) => page.match(/^```bash\n[\s\S]*?^```$/gm);
  const [en, fr] = ['en', 'fr'].map((language) => commands(read(pageOf(language))));
  assert.equal(en.length, 4);
  assert.deepEqual(fr, en);
});

test('the release verified on the page is the one SECURITY.md verifies', () => {
  const versions = (text) => [
    ...new Set(text.match(/(?<=mimicway-)\d+\.\d+\.\d+(?=-x86_64)|(?<=\/v)\d+\.\d+\.\d+\b/g)),
  ];
  const known = versions(read('SECURITY.md'));
  assert.equal(known.length, 1);
  assert.deepEqual(versions(read(pageOf('en'))), known);
});

test('an advisory ignored in a list shows in the page and in the OpenVEX document', () => {
  const entry = '[[IgnoredVulns]]\nid = "RUSTSEC-2000-0001"\nignoreUntil = 2999-01-01\nreason = "Never called."\n';
  const osvTexts = { 'osv-scanner.toml': entry, 'frontend/osv-scanner.toml': entry };
  const row = '| RUSTSEC-2000-0001 | osv-scanner.toml, frontend/osv-scanner.toml | Never called. | 2999-01-01 |';
  assert.ok(partsOf('fr', osvTexts).advisories.includes(row));
  const document = vex(advisories(osvTexts), '1.2.3', '2026-01-01T00:00:00Z');
  assert.deepEqual(document.statements, [
    {
      vulnerability: { name: 'RUSTSEC-2000-0001' },
      products: [
        { '@id': 'pkg:cargo/mimicway@1.2.3' },
        { '@id': 'pkg:oci/mimicway?repository_url=ghcr.io/eoth/mimicway' },
      ],
      status: 'not_affected',
      impact_statement: 'Never called.',
    },
  ]);
  assert.equal(vex([], '1.2.3', ''), null);
  const unread = entry.replace('"Never called."', "'Never called.'");
  assert.throws(() => advisories({ 'osv-scanner.toml': unread }), /no reason/);
});

test('a page whose markers are missing, repeated or crossed is refused', () => {
  const [start, end] = ['<!-- a:start -->', '<!-- a:end -->'];
  assert.equal(withParts(`x ${start}old${end} y`, { a: 'new' }), `x ${start}new${end} y`);
  for (const page of ['x', start, `${end}${start}`, `${start}${end}${start}${end}`]) {
    assert.throws(() => withParts(page, { a: 'new' }), /are expected/, page);
  }
});

test('the crates counted are the third-party ones, each version once', () => {
  const tree = [
    'mimicway v0.5.3 (/work)',
    'mimicway-alloc v0.1.0 (/work/alloc)',
    'a v1.0.0',
    'a v1.0.0 (*)',
    'a v2.0.0',
    'm v1.0.0 (proc-macro)',
    'm v1.0.0 (proc-macro) (*)',
    '',
  ].join('\n');
  assert.deepEqual(thirdPartyCrates(tree), ['a 1.0.0', 'a 2.0.0', 'm 1.0.0']);
  assert.throws(() => thirdPartyCrates('error: nothing'), /could not be read/);
});
