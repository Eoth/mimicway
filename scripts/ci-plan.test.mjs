// Tests of ci-plan.mjs: a change of code runs the jobs that check it, a change of documentation runs the always-on
// jobs only, an unknown kind of file runs everything, ci.yml waits for and conditions every job the plan knows, and
// the verdict fails on a planned job that did not pass, and the plan of a push fetches the commit it starts from
// only when the checkout lacks it. Run with: node --test scripts/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  JOBS,
  MUTANT_SHARDS,
  READ_BY_UI_TESTS,
  changeBase,
  changedFiles,
  mutantShards,
  planFor,
  verdict,
} from './ci-plan.mjs';

const ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const jobsOf = (event, files) => planFor(event, files).jobs;
// Every job a change of files can schedule: the weekly campaign aside, and the fuzzing of pull requests on a push.
const BY_FILES = JOBS.filter((job) => !['fuzz', 'fuzz-batch'].includes(job));

test('a change of server code runs the Rust, Kafka, end-to-end and image jobs, and CodeQL for Rust', () => {
  const plan = planFor('push', ['src/engine/matcher.rs']);
  for (const job of ['rust', 'kafka', 'e2e', 'docker', 'codeql']) assert.ok(plan.jobs.includes(job), job);
  assert.ok(!plan.jobs.includes('ui'));
  assert.ok(!plan.jobs.includes('miri'));
  assert.deepEqual(plan.codeql, ['rust']);
});

test('a change of server code or of the mutation gate runs the mutants, a lock file or a test file does not', () => {
  for (const file of ['src/engine/matcher.rs', 'src/server/api.rs', '.cargo/mutants.toml', 'scripts/mutants-gate.sh']) {
    assert.ok(jobsOf('push', [file]).includes('mutants'), file);
  }
  for (const file of ['Cargo.lock', 'tests/script_budget.rs', 'frontend/src/App.svelte']) {
    assert.ok(!jobsOf('push', [file]).includes('mutants'), file);
  }
});

test('a change of the allocator runs Miri, the Rust jobs, the image and the release builds', () => {
  const plan = planFor('push', ['alloc/src/lib.rs']);
  for (const job of ['miri', 'rust', 'kafka', 'e2e', 'docker', 'reproducible', 'codeql']) {
    assert.ok(plan.jobs.includes(job), job);
  }
  assert.deepEqual(plan.codeql, ['rust']);
});

test('a change of the interface runs the UI, end-to-end, Kafka and image jobs, and CodeQL for JavaScript', () => {
  const plan = planFor('push', ['frontend/src/lib/components/RuleForm.svelte']);
  for (const job of ['ui', 'e2e', 'kafka', 'docker', 'codeql']) assert.ok(plan.jobs.includes(job), job);
  assert.ok(!plan.jobs.includes('rust'));
  assert.deepEqual(plan.codeql, ['javascript-typescript']);
});

test('a change of an end-to-end spec runs the end-to-end jobs, not the unit tests nor the image', () => {
  const jobs = jobsOf('push', ['frontend/e2e/rule-tester.spec.js']);
  assert.ok(jobs.includes('e2e') && jobs.includes('kafka'));
  assert.ok(!jobs.includes('ui') && !jobs.includes('docker') && !jobs.includes('rust'));
});

test('a change of the system-call trace runs the end-to-end job it judges', () => {
  for (const file of ['scripts/traced.sh', 'scripts/syscall-trace.mjs']) {
    assert.ok(jobsOf('push', [file]).includes('e2e'), file);
  }
});

test('a change of the code Prettier formats, or of what decides its format, runs the format check', () => {
  for (const file of [
    'frontend/src/lib/components/RuleForm.svelte',
    'frontend/src/app.css',
    'frontend/e2e/rule-tester.spec.js',
    'frontend/index.html',
    'frontend/prettier.config.js',
    'frontend/.prettierignore',
    'frontend/package-lock.json',
    'scripts/check-doc-links.mjs',
  ]) {
    assert.ok(jobsOf('push', [file]).includes('format'), file);
  }
  for (const file of ['src/main.rs', 'frontend/src/locales/fr.json', 'scripts/bootstrap-linux.sh', 'README.md']) {
    assert.ok(!jobsOf('push', [file]).includes('format'), file);
  }
  assert.deepEqual(planFor('push', ['scripts/check-doc-links.mjs']), {
    jobs: ['checks', 'secrets', 'format', 'codeql'],
    codeql: ['javascript-typescript'],
  });
  assert.deepEqual(jobsOf('push', ['.git-blame-ignore-revs']), ['checks', 'secrets']);
});

test('a change of documentation runs the always-on jobs only', () => {
  const docs = ['README.md', 'docs/en/matching-rules.md', 'docs/fr/screenshots/rule-form.png', 'frontend/README.md'];
  assert.deepEqual(planFor('push', docs), { jobs: ['checks', 'secrets'], codeql: [] });
});

test('a change of the API tour of the guide, or of the check that runs it, runs the Rust job too', () => {
  for (const file of ['docs/en/api-tour.md', 'docs/fr/api-tour.md']) {
    assert.deepEqual(planFor('push', [file]), { jobs: ['checks', 'secrets', 'rust'], codeql: [] }, file);
  }
  // The check that runs the tour is a shell script, which the workflows job lints.
  assert.deepEqual(jobsOf('push', ['docs/fr/verify-calls.md']), ['checks', 'secrets', 'e2e']);
  assert.deepEqual(planFor('push', ['scripts/check-api-tour.sh']), {
    jobs: ['checks', 'secrets', 'rust', 'workflows'],
    codeql: [],
  });
  assert.deepEqual(jobsOf('push', ['README.md', 'docs/en/api-tour.png']), ['checks', 'secrets']);
});

test('a change of a page whose tables the Rust tests hold to the code runs the Rust job', () => {
  for (const file of ['docs/en/security.md', 'docs/en/security-review.md', 'docs/fr/security-review.md']) {
    assert.ok(jobsOf('push', [file]).includes('rust'), file);
  }
});

test('a pull request of documentation also has its workflows analysed by CodeQL, for the SAST check', () => {
  assert.deepEqual(planFor('pull_request', ['docs/en/services.md']), {
    jobs: ['checks', 'secrets', 'codeql'],
    codeql: ['actions'],
  });
});

test('a pull request that changes Rust or the fuzz targets is fuzzed; a push is not', () => {
  assert.ok(jobsOf('pull_request', ['src/tcp/hex.rs']).includes('fuzz'));
  assert.ok(jobsOf('pull_request', ['fuzz/fuzz_targets/tcp_hex.rs']).includes('fuzz'));
  assert.ok(jobsOf('pull_request', ['.clusterfuzzlite/build.sh']).includes('fuzz'));
  assert.ok(!jobsOf('push', ['src/tcp/hex.rs']).includes('fuzz'));
  assert.ok(!jobsOf('pull_request', ['frontend/src/App.svelte']).includes('fuzz'));
});

test('a lock file or a policy runs the supply chain job', () => {
  const files = [
    'Cargo.lock',
    'frontend/package-lock.json',
    'deny.toml',
    'osv-scanner.toml',
    'frontend/osv-scanner.toml',
    'scripts/npm-audit.mjs',
    'scripts/check-exception-dates.mjs',
    '.npmrc',
    'frontend/.npmrc',
  ];
  for (const file of files) {
    assert.ok(jobsOf('push', [file]).includes('supply-chain'), file);
  }
  assert.ok(!jobsOf('push', ['src/main.rs']).includes('supply-chain'));
  assert.ok(!jobsOf('push', ['scripts/npm-audit.test.mjs']).includes('supply-chain'));
  assert.ok(!jobsOf('push', ['frontend/osv-scanner.toml.bak']).includes('supply-chain'));
});

test('the Kubernetes manifests and the workflows run their own checks', () => {
  assert.deepEqual(jobsOf('push', ['k8s/base/deployment.yaml']), ['checks', 'secrets', 'kubernetes']);
  // The chart is rendered, then installed from the image.
  assert.deepEqual(jobsOf('push', ['charts/mimicway/values.yaml']), ['checks', 'secrets', 'docker', 'kubernetes']);
  assert.deepEqual(jobsOf('push', ['compose.yaml']), ['checks', 'secrets', 'docker']);
  assert.deepEqual(planFor('push', ['.github/workflows/release.yml']), {
    jobs: ['checks', 'secrets', 'reproducible', 'workflows', 'codeql'],
    codeql: ['actions'],
  });
});

test('a change of any shell script the repository tracks runs the workflows job, which lints them all', () => {
  const scripts = execFileSync('git', ['ls-files', '-z', '--', '*.sh'], { encoding: 'utf8' })
    .split('\0')
    .filter(Boolean);
  assert.ok(scripts.length > 0);
  for (const file of scripts) {
    assert.ok(jobsOf('push', [file]).includes('workflows'), file);
  }
  assert.ok(!jobsOf('push', ['scripts/check-doc-links.mjs']).includes('workflows'));
});

test('what decides how the release binary is built runs the two builds compared, the code it builds does not', () => {
  for (const file of [
    'Dockerfile',
    '.dockerignore',
    'Cargo.toml',
    'Cargo.lock',
    'build.rs',
    '.cargo/config.toml',
    'frontend/package.json',
    'frontend/package-lock.json',
    'frontend/vite.config.js',
    'frontend/svelte.config.js',
    'scripts/release-archive.sh',
    'scripts/check-security-review.sh',
    'docs/en/security-review.md',
    '.github/workflows/release.yml',
  ]) {
    assert.ok(jobsOf('push', [file]).includes('reproducible'), file);
  }
  for (const file of ['src/main.rs', 'frontend/src/App.svelte', 'Dockerfile.release', 'scripts/bootstrap-linux.sh']) {
    assert.ok(!jobsOf('push', [file]).includes('reproducible'), file);
  }
});

test('an unknown kind of file, the CI workflow or the plan itself runs every job', () => {
  for (const file of ['tool-of-tomorrow.toml', '.github/workflows/ci.yml', 'scripts/ci-plan.mjs']) {
    assert.deepEqual(jobsOf('push', ['README.md', file]), BY_FILES, file);
  }
  assert.deepEqual(jobsOf('push', null), BY_FILES);
  assert.deepEqual(jobsOf('workflow_dispatch', []), BY_FILES);
  assert.deepEqual(
    jobsOf('pull_request', null),
    JOBS.filter((job) => job !== 'fuzz-batch'),
  );
  assert.deepEqual(planFor('workflow_dispatch', []).codeql, ['actions', 'javascript-typescript', 'rust']);
});

test('a change of server code, of a dependency or of the scale test runs the scale test, a change of the UI does not', () => {
  for (const file of ['src/server/intercept.rs', 'tests/scale.rs', 'Cargo.lock', 'scripts/scale-test.mjs']) {
    assert.ok(jobsOf('push', [file]).includes('scale'), file);
  }
  assert.ok(!jobsOf('push', ['frontend/src/App.svelte']).includes('scale'));
});

test('the weekly run checks the advisories, compares two release builds, runs CodeQL, fuzzing and mutants', () => {
  assert.deepEqual(planFor('schedule', []), {
    jobs: ['supply-chain', 'reproducible', 'codeql', 'fuzz-batch', 'mutants'],
    codeql: ['actions', 'javascript-typescript', 'rust'],
  });
});

test('the weekly or manual run and unknown changes split the mutants into shards, a known change judges its diff alone', () => {
  const whole = Array.from({ length: MUTANT_SHARDS }, (_, k) => `${k}/${MUTANT_SHARDS}`);
  assert.ok(MUTANT_SHARDS > 1);
  assert.deepEqual(mutantShards('schedule', []), whole);
  assert.deepEqual(mutantShards('workflow_dispatch', []), whole);
  assert.deepEqual(mutantShards('push', null), whole);
  assert.deepEqual(mutantShards('push', ['src/engine/matcher.rs']), ['0/1']);
  assert.deepEqual(mutantShards('pull_request', ['src/engine/template.rs']), ['0/1']);
});

test('ci.yml runs one mutants job per shard the plan gives, and hands the shard to the gate', () => {
  const jobs = workflowJobs();
  assert.match(jobs.get('changes'), /^ {6}mutantShards: \$\{\{ steps\.plan\.outputs\.mutantShards \}\}$/m);
  const mutants = jobs.get('mutants');
  assert.match(mutants, /^ {8}shard: \$\{\{ fromJSON\(needs\.changes\.outputs\.mutantShards\) \}\}$/m);
  assert.match(mutants, /^ {10}SHARD: \$\{\{ matrix\.shard \}\}$/m);
  assert.match(mutants, /MUTANTS_SHARD=\$SHARD scripts\/mutants-gate\.sh/);
  // The one shard of a diff, which the job names and judges apart.
  const [diffShard] = mutantShards('push', ['src/engine/matcher.rs']);
  assert.match(mutants, new RegExp(`matrix\\.shard != '${diffShard}'`));
  assert.match(mutants, new RegExp(`if \\[ "\\$SHARD" != ${diffShard} \\]`));
});

test('every file outside frontend/ that a UI test reads runs the UI job', () => {
  // A test reads a file of the repository through a relative path that leaves frontend/ ("../../../src/...").
  const dir = path.join(ROOT, 'frontend/src/tests');
  const read = new Set();
  for (const name of readdirSync(dir, { recursive: true })) {
    if (!/\.(js|mjs)$/.test(name)) continue;
    const text = readFileSync(path.join(dir, name), 'utf8');
    for (const [, relative] of text.matchAll(/['"`]((?:\.\.\/){3,}[^'"`]+)['"`]/g)) {
      const file = path
        .relative(ROOT, path.resolve(dir, path.dirname(name), relative))
        .split(path.sep)
        .join('/');
      if (!file.startsWith('frontend/')) read.add(file);
    }
  }
  assert.ok(read.size > 0, 'the scan found none: it no longer sees how the tests read files');
  for (const file of read) {
    assert.ok(READ_BY_UI_TESTS.includes(file), `${file} is read by a UI test: list it in READ_BY_UI_TESTS`);
    assert.ok(jobsOf('push', [file]).includes('ui'), file);
  }
});

test('every directory a Rust test reads through CARGO_MANIFEST_DIR runs the Rust job', () => {
  const dirs = new Set();
  const visit = (dir) => {
    for (const entry of readdirSync(path.join(ROOT, dir), { withFileTypes: true })) {
      const relative = `${dir}/${entry.name}`;
      if (entry.isDirectory()) visit(relative);
      else if (entry.name.endsWith('.rs')) {
        const text = readFileSync(path.join(ROOT, relative), 'utf8');
        for (const [, joined] of text.matchAll(/CARGO_MANIFEST_DIR"\)\)\s*\.join\("([^"]+)"\)/g)) dirs.add(joined);
      }
    }
  };
  visit('src');
  assert.ok(dirs.size > 0, 'the scan found none: it no longer sees how the tests read files');
  for (const dir of dirs) assert.ok(jobsOf('push', [`${dir}/any-file`]).includes('rust'), dir);
});

// The jobs of ci.yml, with the text of each, read line by line: the workflow keeps one job per two-space key.
function workflowJobs() {
  const text = readFileSync(path.join(ROOT, '.github/workflows/ci.yml'), 'utf8').replace(/\r\n/g, '\n');
  const body = text.slice(text.indexOf('\njobs:\n'));
  const jobs = new Map();
  let current = null;
  for (const line of body.split('\n').slice(2)) {
    const key = line.match(/^ {2}([a-z0-9-]+):\s*$/);
    if (key) jobs.set((current = key[1]), '');
    else if (current) jobs.set(current, `${jobs.get(current)}${line}\n`);
  }
  return jobs;
}

function needsOf(jobText) {
  const inline = jobText.match(/^ {4}needs: \[([^\]]*)\]/m);
  if (inline) return inline[1].split(',').map((name) => name.trim());
  const single = jobText.match(/^ {4}needs: ([a-z0-9-]+)\s*$/m);
  if (single) return [single[1]];
  const block = jobText.match(/^ {4}needs:\n((?: {6}- [a-z0-9-]+\n)+)/m);
  return block
    ? block[1]
        .split('\n')
        .filter(Boolean)
        .map((line) => line.replace(/^ {6}- /, ''))
    : [];
}

test('ci.yml runs every job of the plan only when planned, and "CI passed" waits for all of them', () => {
  const jobs = workflowJobs();
  assert.deepEqual([...jobs.keys()].filter((job) => !['changes', 'ci-passed'].includes(job)).sort(), [...JOBS].sort());
  for (const job of JOBS) {
    const text = jobs.get(job);
    assert.ok(needsOf(text).includes('changes'), `${job} needs the plan`);
    const condition = `contains\\(fromJSON\\(needs\\.changes\\.outputs\\.jobs\\), '${job}'\\)`;
    assert.match(text, new RegExp(`^ {4}if: .*${condition}`, 'm'), `${job} runs only when planned`);
  }
  const verdictJob = jobs.get('ci-passed');
  assert.deepEqual(needsOf(verdictJob).sort(), ['changes', ...JOBS].sort());
  assert.match(verdictJob, /^ {4}if: always\(\)\s*$/m);
});

test('the verdict fails on a planned job that failed, was cancelled or was skipped, and on a failed plan', () => {
  const needs = (results) => Object.fromEntries(Object.entries(results).map(([job, result]) => [job, { result }]));
  const all = { changes: 'success', checks: 'success', rust: 'skipped', docker: 'skipped' };
  assert.deepEqual(verdict(needs(all), ['checks']), []);
  assert.deepEqual(verdict(needs(all), ['checks', 'rust']), ['rust: planned, but skipped']);
  assert.deepEqual(verdict(needs({ ...all, rust: 'failure' }), ['checks', 'rust']), ['rust: failure']);
  assert.deepEqual(verdict(needs({ ...all, docker: 'cancelled' }), ['checks']), ['docker: cancelled']);
  assert.deepEqual(verdict(needs({ ...all, changes: 'failure' }), []), ['changes: failure']);
  assert.deepEqual(verdict(needs(all), ['checks', 'e2e']), ['e2e: planned, but "CI passed" does not wait for it']);
});

// A fake git for changedFiles: records every call, answers `diff` with two files and `cat-file -e` as `present` says.
function fakeGit(present) {
  const calls = [];
  const git = (...args) => {
    calls.push(args);
    if (args[0] === 'cat-file' && !present) throw new Error('fatal: Not a valid object name');
    if (args[0] === 'diff') return 'README.md\nsrc/main.rs\n';
    return '';
  };
  return { git, calls };
}

test('the plan of a push in a full clone diffs against the commit it starts from without fetching it', () => {
  const { git, calls } = fakeGit(true);
  assert.deepEqual(changedFiles('push', 'abc123', git), ['README.md', 'src/main.rs']);
  assert.deepEqual(
    calls.map((call) => call[0]),
    ['cat-file', 'diff'],
  );
  assert.deepEqual(calls[1], ['diff', '--name-only', 'abc123', 'HEAD']);
});

test('a checkout that lacks the commit a push starts from fetches that commit alone, then diffs', () => {
  const { git, calls } = fakeGit(false);
  assert.deepEqual(changedFiles('push', 'abc123', git), ['README.md', 'src/main.rs']);
  assert.deepEqual(
    calls.map((call) => call[0]),
    ['cat-file', 'fetch', 'diff'],
  );
  assert.deepEqual(calls[1], ['fetch', '--no-tags', '--depth=1', 'origin', 'abc123']);
});

test('a pull request diffs against its first parent, and a push of a new branch has no known changes', () => {
  const { git, calls } = fakeGit(true);
  assert.deepEqual(changedFiles('pull_request', undefined, git), ['README.md', 'src/main.rs']);
  assert.deepEqual(calls, [['diff', '--name-only', 'HEAD^1', 'HEAD']]);
  assert.equal(changedFiles('push', '0000000000000000000000000000000000000000', git), null);
  assert.equal(calls.length, 1);
});

test('the base of a change is the commit the plan diffs against, null for a new branch or another event', () => {
  const { git, calls } = fakeGit(false);
  assert.equal(changeBase('pull_request', undefined, git), 'HEAD^1');
  assert.equal(changeBase('push', 'abc123', git), 'abc123');
  assert.deepEqual(calls[1], ['fetch', '--no-tags', '--depth=1', 'origin', 'abc123']);
  assert.equal(changeBase('push', '0000000000000000000000000000000000000000', git), null);
  assert.equal(changeBase('push', undefined, git), null);
  assert.equal(changeBase('schedule', 'abc123', git), null);
  assert.equal(calls.length, 2);
});

test('a change of the site runs the format check, and the Rust jobs only for the answers it shows', () => {
  assert.deepEqual(jobsOf('push', ['site/theme.css', 'site/languages/fr.json']), ['checks', 'secrets', 'format']);
  assert.ok(!jobsOf('push', ['site/build.mjs']).includes('rust'));
  for (const file of ['site/demo.mjs', 'site/record.mjs', 'site/weather.json', 'site/recorded.json']) {
    assert.ok(jobsOf('push', [file]).includes('rust'), file);
  }
});
