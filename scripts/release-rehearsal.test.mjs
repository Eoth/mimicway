// A script the release runs is tried when it changes, not on the day of a tag: each one named in release.yml is among
// the paths whose push starts a rehearsal.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const workflow = readFileSync(new URL('../.github/workflows/release.yml', import.meta.url), 'utf8');

test('a change of any script the release runs starts a rehearsal', () => {
  const [, paths] = /^    paths:\n((?:      - .*\n)+)/m.exec(workflow);
  const jobs = workflow.slice(workflow.indexOf('\njobs:'));
  const run = new Set(jobs.match(/scripts\/[\w-]+\.(?:sh|mjs)/g));
  assert.ok(run.size > 3, 'the scripts of the release were not found');
  const missing = [...run].filter((script) => !paths.includes(`"${script}"`));
  assert.deepEqual(missing, []);
});
