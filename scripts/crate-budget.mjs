// How many third-party crates end up in the default Linux build, build dependencies not counted, held to a budget: each
// one is code a security team has to trust. The CI fails when the count is not the budget, so that the number written
// here, and shown on the security reviewer's page (scripts/security-review.mjs), is always the real one. Lower it when a
// crate goes; raise it only with a line in CHANGELOG.md that says what the user gets for it, or the security update that
// needs it.
// Run with: node scripts/crate-budget.mjs
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

export const CRATE_BUDGET = 153;
const TARGET = 'x86_64-unknown-linux-musl';

/** The crates of `cargo tree --prefix none --format {p}`, `name version` each, those of the repository left out. */
export function thirdPartyCrates(tree) {
  const crates = new Set();
  for (const line of tree.split('\n').filter(Boolean)) {
    const [, name, version, origin] = /^(\S+) v(\S+)(?: \((?!proc-macro|\*)(.*?)\))?/.exec(line) ?? [];
    if (!name) throw new Error(`cargo tree: a line that could not be read: ${line}`);
    if (!origin) crates.add(`${name} ${version}`);
  }
  return [...crates].sort();
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = ['tree', '--locked', '--edges', 'normal', '--target', TARGET, '--prefix', 'none', '--format', '{p}'];
  const crates = thirdPartyCrates(execFileSync('cargo', args, { encoding: 'utf8' }));
  if (crates.length !== CRATE_BUDGET) {
    console.error(crates.join('\n'));
    console.error(
      `${crates.length} third-party crates (above) in the default build, for a budget of ${CRATE_BUDGET} ` +
        '(scripts/crate-budget.mjs says when to change it).',
    );
    process.exit(1);
  }
  console.log(`${crates.length} third-party crates in the default build, the budget.`);
}
