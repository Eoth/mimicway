// Tests of check-exception-dates.mjs: every date from a year before to a year after a given day, judged by the day
// arithmetic of Date; each way of leaving an exception undated, unmatched or unreadable; and the files of the
// repository today. Run with: node --test scripts/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  checkExceptions,
  denyExceptions,
  osvExceptions,
  repositoryLists,
  HORIZON_DAYS,
} from './check-exception-dates.mjs';

const deny = (reason, id = 'RUSTSEC-2000-0001') => `[advisories]
version = 2
ignore = [
    # a comment
    { id = "${id}", reason = "${reason}" },
]

[licenses]
allow = ["MIT"]
`;
const osv = (date, id = 'RUSTSEC-2000-0001') => `# header
[[IgnoredVulns]]
id = "${id}"
${date ? `ignoreUntil = ${date}\n` : ''}reason = "why"
`;
const shift = (iso, days) => new Date(Date.parse(`${iso}T00:00:00Z`) + days * 86_400_000).toISOString().slice(0, 10);

test('a date passes only after today and within the horizon, in both files', () => {
  for (const today of ['2026-10-30', '2027-02-28', '2028-12-31']) {
    for (let days = -366; days <= 366; days++) {
      const date = shift(today, days);
      const { problems, count } = checkExceptions(
        deny(`no fix; review by ${date}`),
        { 'osv-scanner.toml': osv(date) },
        today,
      );
      const expected = days > 0 && days <= HORIZON_DAYS ? 0 : 2;
      assert.equal(problems.length, expected, `${date} seen on ${today}`);
      assert.equal(count, 2);
    }
  }
});

test('an exception with no date, or dated differently in the two files, fails', () => {
  const today = '2026-10-30';
  assert.equal(checkExceptions(deny('no fix'), { 'osv-scanner.toml': osv('2027-01-01') }, today).problems.length, 1);
  assert.equal(
    checkExceptions(deny('review by 2027-01-01'), { 'osv-scanner.toml': osv(null) }, today).problems.length,
    1,
  );
  assert.equal(
    checkExceptions(deny('review by 2027-01-01'), { 'osv-scanner.toml': osv('2027-01-02') }, today).problems.length,
    1,
  );
});

test('what deny.toml ignores, the root osv-scanner.toml ignores too; OSV may ignore more, in any directory', () => {
  const today = '2026-10-30';
  const elsewhere = { 'osv-scanner.toml': '', 'frontend/osv-scanner.toml': osv('2027-01-01') };
  const onlyDeny = checkExceptions(deny('review by 2027-01-01'), elsewhere, today);
  assert.match(onlyDeny.problems.join('\n'), /not by the root osv-scanner.toml/);
  const ghsa = { 'osv-scanner.toml': '', 'frontend/osv-scanner.toml': osv('2027-01-01', 'GHSA-xxxx-xxxx-xxxx') };
  const onlyOsv = checkExceptions('[advisories]\nversion = 2\n', ghsa, today);
  assert.deepEqual(onlyOsv.problems, []);
  assert.equal(onlyOsv.count, 1);
  const expired = { 'osv-scanner.toml': '', 'frontend/osv-scanner.toml': osv('2026-10-01', 'GHSA-xxxx-xxxx-xxxx') };
  assert.match(checkExceptions('[advisories]\n', expired, today).problems.join('\n'), /frontend.*expired/);
});

test('a list it cannot read whole is refused, never passed', () => {
  assert.throws(() => denyExceptions('[licenses]\n'), /no \[advisories\]/);
  assert.throws(() => denyExceptions('[advisories]\nignore = [\n    { reason = "x" },\n]\n'), /could not be read/);
  assert.throws(() => osvExceptions('[[IgnoredVulns]]\nreason = "x"\n'), /no id/);
  // A header osv-scanner would read and this reading would skip, its date with it.
  const entry = 'id = "RUSTSEC-2000-0001"\nignoreUntil = 2999-01-01\nreason = "x"\n';
  for (const header of ['[[IgnoredVulns]] # why', '[[ IgnoredVulns ]]', '  [[IgnoredVulns]]', '[[IgnoredVulns ]]']) {
    assert.throws(() => osvExceptions(`${header}\n${entry}`), /not alone on its line/, header);
    assert.throws(() => osvExceptions(`[[IgnoredVulns]]\n${entry}${header}\n${entry}`), /not alone/, header);
  }
  assert.equal(osvExceptions(`# [[IgnoredVulns]] in a comment\n[[IgnoredVulns]]\n${entry}`).length, 1);
  assert.equal(osvExceptions(`[[IgnoredVulns]]  \n${entry}`).length, 1);
  assert.deepEqual(denyExceptions('[advisories]\nignore = [\n    "RUSTSEC-2000-0002",\n]\n'), [
    { id: 'RUSTSEC-2000-0002', date: null },
  ]);
});

test('a package ignored whole is refused', () => {
  assert.throws(() => osvExceptions('[[PackageOverrides]]\nname = "x"\nignore = true\n'), /PackageOverrides/);
});

test('an ignore list written on one line is refused, unless it is empty', () => {
  assert.deepEqual(denyExceptions('[advisories]\nignore = []\n[licenses]\n'), []);
  assert.deepEqual(denyExceptions('[advisories]\nversion = 2\n[licenses]\n'), []);
  for (const list of ['ignore = ["RUSTSEC-2000-0001"]', 'ignore = [{ id = "RUSTSEC-2000-0001" }]', ' ignore = ["x"]']) {
    assert.throws(() => denyExceptions(`[advisories]\n${list}\n[licenses]\n`), /one entry per line/, list);
  }
});

test('the exceptions of the repository are dated, today', () => {
  const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
  const today = new Date().toISOString().slice(0, 10);
  const [denyText, osvTexts] = repositoryLists(root);
  assert.ok('frontend/osv-scanner.toml' in osvTexts);
  const { problems, count } = checkExceptions(denyText, osvTexts, today);
  assert.deepEqual(problems, []);
  // None is a good answer, provided that none is written: identifiers counted without the reader, comments aside.
  const written = [denyText, ...Object.values(osvTexts)].flatMap((text) =>
    text.split('\n').filter((line) => !line.trimStart().startsWith('#') && /"(RUSTSEC|GHSA|CVE)-/.test(line)),
  );
  assert.equal(count, written.length);
});
