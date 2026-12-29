#!/usr/bin/env node
// Decides which jobs of the CI workflow a change needs, and gives the verdict of the "CI passed" job, the one check
// branch protection requires.
//
// Each job runs only when a file it checks changes: a change to the guide does not rebuild the container image. A path
// that no rule below claims, and that is not documentation, makes every job run: a new kind of file is checked by
// everything until a rule says otherwise. The verdict fails when a planned job did not pass, skipped included, so a
// job that a wrong condition skips cannot pass for a green run.
//
// Usage (in .github/workflows/ci.yml):
//   node scripts/ci-plan.mjs plan      writes `jobs`, `codeql` and `mutantShards` (JSON arrays: jobs, CodeQL
//                                      languages, shards of the mutants job) to $GITHUB_OUTPUT. Reads GITHUB_EVENT_NAME
//                                      and BEFORE (the commit a push starts from).
//   node scripts/ci-plan.mjs base      prints the commit the change starts from (the same one `plan` diffs against),
//                                      nothing when it is unknown. Reads GITHUB_EVENT_NAME and BEFORE.
//   node scripts/ci-plan.mjs verdict   reads NEEDS (toJSON(needs)) and PLANNED (the `jobs` output), exits 1 on a
//                                      planned job that did not pass, or on any failed or cancelled job.
//   GITHUB_EVENT_NAME=push BEFORE=<sha> node scripts/ci-plan.mjs plan
//                                      previews, in a clone, the plan of a push from <sha> to HEAD.
import { execFileSync } from 'node:child_process';
import { appendFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// Jobs of ci.yml that the plan schedules, besides `changes` (which computes the plan) and `ci-passed` (the verdict).
export const JOBS = [
  'checks',
  'secrets',
  'rust',
  'miri',
  'kafka',
  'supply-chain',
  'ui',
  'format',
  'e2e',
  'docker',
  'reproducible',
  'kubernetes',
  'workflows',
  'codeql',
  'fuzz',
  'fuzz-batch',
  'mutants',
  'scale',
];

// Always run on a push or a pull request: any file can hold a secret, a broken link or the former design system's
// name, and both jobs take seconds.
const ALWAYS = ['checks', 'secrets'];

const CODEQL_LANGUAGES = ['actions', 'javascript-typescript', 'rust'];

// Read and checked by people only: a change to these runs the always-on jobs alone.
const DOCUMENTATION = [/\.md$/, /^docs\//, /^LICENSE$/, /^\.github\/ISSUE_TEMPLATE\//];
// Documentation that the Rust job judges: it replays "The API in six steps" against the binary it builds, and its tests
// hold the flows of the security model and the access table of the security reviewer's page to the code. The defaults
// written in the README reach that page too: a change to them changes it (scripts/security-review.mjs).
const SECURITY_PAGES = [/^docs\/en\/security\.md$/, /^docs\/[^/]+\/security-review\.md$/];
const API_TOUR = [/^docs\/[^/]+\/api-tour\.md$/, /^scripts\/check-api-tour\.sh$/];

// Its example tests are run by the end-to-end suite.
const EXAMPLE_TESTS = [/^docs\/[^/]+\/verify-calls\.md$/];

const RUST = [
  /^src\//,
  /^alloc\//,
  /^tests\//,
  /^examples\//,
  /^build\.rs$/,
  /^Cargo\.(toml|lock)$/,
  /^\.cargo\//,
  /^rust-toolchain(\.toml)?$/,
  /^\.?(rustfmt|clippy)\.toml$/,
];
const MANIFESTS = [/^Cargo\.(toml|lock)$/, /^frontend\/package(-lock)?\.json$/];
const FUZZING = [/^fuzz\//, /^\.clusterfuzzlite\//];
// Files outside frontend/ that the UI's unit tests read: frontend/src/tests/UrlHealthBadge.test.js compares the
// server's PING_TTL_MS with its own, service-name.test.js the reserved names and characters of a service name,
// condition-labels.test.js the sources and operators of a condition with the words the interface has for them.
// ci-plan.test.mjs fails when a UI test reads another file that is not listed here.
export const READ_BY_UI_TESTS = ['src/models/mod.rs', 'src/server/ping.rs', 'src/server/validation.rs'];

// For each job, the paths it checks. A path may belong to several jobs.
const RULES = {
  // With the answers that the site shows, compared with those of the binary.
  rust: [...RUST, ...API_TOUR, ...SECURITY_PAGES, /^site\/((demo|record)\.mjs|(weather|recorded)\.json|service\/.*)$/],
  // The allocator's tests under Miri, which checks every unsafe operation they reach: only its crate has any.
  miri: [/^alloc\//],
  // Builds the UI too: the Kafka and raw TCP specs of the end-to-end suite run against this job's binary.
  kafka: [...RUST, /^frontend\//],
  // The lock files, the exceptions of each tool (an osv-scanner.toml per directory with a lock file), the audit of
  // the interface's packages, which reads its exceptions with check-exception-dates.mjs, and the settings npm reads.
  'supply-chain': [
    ...MANIFESTS,
    /^deny\.toml$/,
    /^helpers\/java\/pom\.xml$/,
    /^(.*\/)?osv-scanner\.toml$/,
    /^scripts\/(npm-audit|check-exception-dates|crate-budget)\.mjs$/,
    /^(.*\/)?\.npmrc$/,
  ],
  ui: [
    /^frontend\/(?!e2e\/)/,
    /^scripts\/budgets\.mjs$/,
    ...READ_BY_UI_TESTS.map((file) => new RegExp(`^${escape(file)}$`)),
  ],
  // What `npm run format:check` reads: the code of the interface, end-to-end tests included, of the test helpers, of the
  // site and of the repository's scripts, and what decides the formatting (its configuration, and its version in the lock file).
  format: [
    /^frontend\/.*\.(js|mjs|cjs|svelte|css|html)$/,
    /^frontend\/(\.prettierignore|package(-lock)?\.json)$/,
    /^scripts\/.*\.(js|mjs)$/,
    /^helpers\/.*\.(mjs|json)$/,
    /^site\//,
  ],
  e2e: [...RUST, ...EXAMPLE_TESTS, /^helpers\//, /^frontend\//, /^scripts\/(traced\.sh|syscall-trace\.mjs)$/],
  // What the Dockerfile copies: the UI (its end-to-end suite aside) and the server.
  docker: [
    /^Dockerfile$/,
    /^\.dockerignore$/,
    /^Cargo\.(toml|lock)$/,
    /^build\.rs$/,
    /^src\//,
    /^alloc\//,
    /^frontend\/(?!e2e\/)/,
    // Its budgets.
    /^scripts\/budgets\.mjs$/,
    // The Testcontainers helper starts the image.
    /^helpers\/java\//,
    // What installs it, with Docker Compose and in a cluster.
    /^compose\.yaml$/,
    /^charts\//,
    /^scripts\/check-installs\.sh$/,
  ],
  // What decides how the release's Linux binary and its archive are built, not the code they are built from: two builds
  // without cache cost twice the image's slowest build, too much for every change of code, which the weekly run covers.
  reproducible: [
    /^Dockerfile$/,
    /^\.dockerignore$/,
    /^Cargo\.(toml|lock)$/,
    // The allocator decides how every allocation of the binary is made.
    /^alloc\//,
    /^build\.rs$/,
    /^\.cargo\//,
    /^frontend\/package(-lock)?\.json$/,
    /^frontend\/(vite|svelte)\.config\.js$/,
    /^scripts\/release-archive\.sh$/,
    // The commands of the security reviewer's page run on that binary, and on the published release.
    /^docs\/en\/security-review\.md$/,
    /^scripts\/check-security-review\.sh$/,
    /^\.github\/workflows\/release\.yml$/,
  ],
  kubernetes: [/^k8s\//, /^charts\//, /^scripts\/(check-k8s-defaults\.mjs|chart-every-option\.yaml)$/],
  // Any shell script: the workflows job runs shellcheck on every one the repository tracks.
  workflows: [/^\.github\/workflows\//, /^\.github\/actions\//, /\.sh$/],
  fuzz: [...RUST, ...FUZZING],
  // cargo-mutants on the engine files the gate covers (scripts/mutants-gate.sh), limited to the lines a change touches:
  // a change elsewhere in src/ may remove a test that caught a mutant, which the weekly run of the whole scope finds.
  mutants: [/^src\//, /^\.cargo\/mutants\.toml$/, /^scripts\/mutants-gate\.sh$/],
  // How the cost of each family of inputs grows (scripts/scale-test.mjs): any server code or dependency can change it.
  scale: [...RUST, /^scripts\/scale-test\.mjs$/],
};
// For each language CodeQL analyses, its files.
const CODEQL_RULES = {
  actions: [/^\.github\/workflows\//, /^\.github\/actions\//],
  'javascript-typescript': [
    /^frontend\/.*\.(js|mjs|cjs|ts|svelte|html)$/,
    /^scripts\/.*\.(js|mjs)$/,
    /^helpers\/.*\.mjs$/,
    /^site\/.*\.(js|mjs|html)$/,
  ],
  rust: [
    /^src\/.*\.rs$/,
    /^alloc\/.*\.rs$/,
    /^tests\/.*\.rs$/,
    /^build\.rs$/,
    /^fuzz\/.*\.rs$/,
    /^Cargo\.(toml|lock)$/,
  ],
};
// Checked by the always-on jobs, or by no job at all: claimed so that changing them does not run everything.
// Dockerfile.release is built by the release workflow only, on a tag; the bootstrap scripts are run by people;
// .git-blame-ignore-revs lists the commits that git blame skips.
const ALWAYS_ONLY = [
  /^scripts\//,
  /^Dockerfile\.release$/,
  /^\.gitignore$/,
  /^\.gitattributes$/,
  /^\.git-blame-ignore-revs$/,
  /^\.editorconfig$/,
  /^\.github\/dependabot\.yml$/,
];
// Define what runs: a change to them runs every job, the proof that the CI still works.
const EVERYTHING = [/^\.github\/workflows\/ci\.yml$/, /^scripts\/ci-plan\.mjs$/];

function escape(text) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

const matches = (patterns, file) => patterns.some((pattern) => pattern.test(file));

// The jobs and CodeQL languages a set of changed files needs, for a push or a pull request. `files` null means the
// changes are unknown (a new branch, a force push whose start is gone): everything runs.
export function planFor(event, files) {
  if (event === 'schedule') {
    // The weekly run: advisories published against unchanged lock files, the queries CodeQL added since, the long
    // fuzzing campaign, two builds of the release binary, which the changes of code since may have made differ, and
    // every mutant of the engine files the mutation gate covers.
    return {
      jobs: ['supply-chain', 'reproducible', 'codeql', 'fuzz-batch', 'mutants'],
      codeql: [...CODEQL_LANGUAGES],
    };
  }
  const jobs = new Set(ALWAYS);
  const codeql = new Set();
  const everything = event === 'workflow_dispatch' || files === null || files.some((f) => matches(EVERYTHING, f));
  if (everything) {
    for (const job of Object.keys(RULES)) jobs.add(job);
    for (const language of CODEQL_LANGUAGES) codeql.add(language);
  } else {
    for (const file of files) {
      if (matches(DOCUMENTATION, file) && !matches([...API_TOUR, ...SECURITY_PAGES, ...EXAMPLE_TESTS], file)) continue;
      let claimed = matches(ALWAYS_ONLY, file);
      for (const [job, patterns] of Object.entries(RULES)) {
        if (matches(patterns, file)) {
          jobs.add(job);
          claimed = true;
        }
      }
      for (const [language, patterns] of Object.entries(CODEQL_RULES)) {
        if (matches(patterns, file)) codeql.add(language);
      }
      if (!claimed) return planFor(event, null);
    }
  }
  // Scorecard's SAST check counts the merged pull requests that carry a successful CodeQL check: the workflows are
  // analysed on every pull request, documentation included, which takes about a minute.
  if (event === 'pull_request') codeql.add('actions');
  // ClusterFuzzLite fuzzes what a pull request changes; what reaches develop otherwise waits for the weekly campaign.
  if (event !== 'pull_request') jobs.delete('fuzz');
  if (codeql.size > 0) jobs.add('codeql');
  return {
    jobs: JOBS.filter((job) => jobs.has(job)),
    codeql: CODEQL_LANGUAGES.filter((language) => codeql.has(language)),
  };
}

// The mutants job judging every mutant of the gate's scope runs for hours, and a GitHub job stops at six: it is split
// into this many shards, one job each. scripts/mutants-gate.sh draws what a shard can hold from what a mutant costs,
// fails every shard at once with the number needed when the scope outgrows this one, and warns when a shard nears its
// deadline: 1,318 mutants in December 2026, 132 a shard, about 3 h 22 at the slowest cost seen (92 s), and room for
// 1,510 at the 100 s a mutant is assumed to cost.
export const MUTANT_SHARDS = 10;

// The shards of the mutants job, each `k/n` as `cargo mutants --shard` reads it: the weekly or manual run, and a change
// whose files are unknown, judge every mutant of the scope, in MUTANT_SHARDS jobs; a push or a pull request judges the
// lines it changes, in one job.
export function mutantShards(event, files) {
  const whole = event === 'schedule' || event === 'workflow_dispatch' || files === null;
  const total = whole ? MUTANT_SHARDS : 1;
  return Array.from({ length: total }, (_, k) => `${k}/${total}`);
}

// What is wrong with a finished run: `needs` is the workflow's needs context, `planned` the jobs the plan scheduled.
export function verdict(needs, planned) {
  const problems = [];
  for (const job of planned) {
    if (!(job in needs)) problems.push(`${job}: planned, but "CI passed" does not wait for it`);
  }
  for (const [job, { result }] of Object.entries(needs)) {
    if (result === 'failure' || result === 'cancelled') problems.push(`${job}: ${result}`);
    else if ((planned.includes(job) || job === 'changes') && result !== 'success') {
      problems.push(`${job}: planned, but ${result}`);
    }
  }
  return problems;
}

const defaultGit = (...args) => execFileSync('git', args, { encoding: 'utf8' });

function hasCommit(sha, git) {
  try {
    git('cat-file', '-e', `${sha}^{commit}`);
    return true;
  } catch {
    return false;
  }
}

// The commit a push or a pull request starts from, present in the clone; null when it is unknown (a new branch, a
// force push whose start is gone, another event). Throws when it cannot be fetched.
export function changeBase(event, before, git = defaultGit) {
  // A pull request is checked out as a merge commit: its first parent is the target branch.
  if (event === 'pull_request') return 'HEAD^1';
  if (event === 'push' && before && !/^0+$/.test(before)) {
    // A CI checkout (fetch-depth 2) lacks the commit a push of several commits starts from: it is fetched alone,
    // shallow. A full clone, where a developer previews the plan, already has it, and that same fetch would mark
    // the clone shallow at that commit, hiding every older one (merges and tags fail) until `git fetch --unshallow`.
    if (!hasCommit(before, git)) git('fetch', '--no-tags', '--depth=1', 'origin', before);
    return before;
  }
  return null;
}

export function changedFiles(event, before, git = defaultGit) {
  try {
    const base = changeBase(event, before, git);
    if (base !== null) return git('diff', '--name-only', base, 'HEAD').split('\n').filter(Boolean);
  } catch (error) {
    console.log(`Changed files unknown (${error.message.split('\n')[0]}): every job runs.`);
  }
  return null;
}

function main(command) {
  if (command === 'plan') {
    const event = process.env.GITHUB_EVENT_NAME;
    const files = ['push', 'pull_request'].includes(event) ? changedFiles(event, process.env.BEFORE) : [];
    const plan = { ...planFor(event, files), mutantShards: mutantShards(event, files) };
    console.log(`${event}, ${files === null ? 'unknown changes' : `${files.length} changed files`}`);
    for (const file of files ?? []) console.log(`  ${file}`);
    const lines = Object.entries(plan).map(([name, value]) => `${name}=${JSON.stringify(value)}`);
    console.log(lines.join('\n'));
    if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `${lines.join('\n')}\n`);
    return 0;
  }
  if (command === 'base') {
    const base = changeBase(process.env.GITHUB_EVENT_NAME, process.env.BEFORE);
    if (base !== null) console.log(base);
    return 0;
  }
  if (command === 'verdict') {
    const needs = JSON.parse(process.env.NEEDS);
    const planned = JSON.parse(process.env.PLANNED || '[]');
    for (const [job, { result }] of Object.entries(needs)) console.log(`${job}: ${result}`);
    const problems = verdict(needs, planned);
    for (const problem of problems) console.error(`::error::${problem}`);
    return problems.length === 0 ? 0 : 1;
  }
  console.error('usage: node scripts/ci-plan.mjs plan|base|verdict');
  return 2;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv[2]);
}
