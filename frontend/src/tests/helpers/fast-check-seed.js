// The seeds of the interface's property tests (fast-check): each property takes its seed from the one written beside
// it, through `seeded`, so that the CI, the local CI and a run by hand judge the same cases, and a property turns red
// on the commit that breaks it and stays red when run again. A seed drawn at each run turned the CI red on commits
// that changed nothing in the interface, and the failing case was lost with the run.
//
// New cases are explored by hand when a property or what it judges changes: `FAST_CHECK_SEED=<n>`, a 32-bit signed
// decimal integer, replaces every written seed, so that
// `for n in $(seq 1 200); do FAST_CHECK_SEED=$n npx vitest run src/tests/<file> >/dev/null || echo "seed $n"; done`
// prints the seeds that fail; each one replays the same way, and its case becomes a test of its own.
//
// setup.js installs `refuseUnseeded` in every test file: a property whose seed did not come from here fails with a
// sentence that says so (fast-check-seed.test.js shows it). Not seen: `fc.sample` and `fc.statistics`, which draw
// outside a property run, and a run with `noGlobalPlugins`; that test refuses both by reading the sources.
import * as fc from 'fast-check';

// Shared by every copy of this module: Vitest evaluates it again for each test file, while fast-check, loaded from
// node_modules, keeps one list of global plugins per worker.
const STATE = Symbol.for('mimicway.fastCheckSeeds');
globalThis[STATE] ??= { given: new Set(), installed: false };
const state = globalThis[STATE];

const LOWEST = -(2 ** 31);
const HIGHEST = 2 ** 31 - 1;

/** A seed set but unreadable stops the run: falling back on the written one would explore nothing, green. */
export function chosen(explored, written) {
  if (!Number.isInteger(written) || written < LOWEST || written > HIGHEST) {
    throw new Error(`the seed ${written} written beside a property is not a 32-bit signed integer`);
  }
  if (explored === undefined) return written;
  const seed = /^-?\d+$/.test(explored) ? Number(explored) : NaN;
  if (!Number.isInteger(seed) || seed < LOWEST || seed > HIGHEST) {
    throw new Error(
      `FAST_CHECK_SEED=${JSON.stringify(explored)} is not a decimal integer from ${LOWEST} to ${HIGHEST}`,
    );
  }
  return seed;
}

/** The parameters of `fc.assert`: `options` with the seed written here, or the one of `FAST_CHECK_SEED`. */
export function seeded(seed, options = {}) {
  const value = chosen(process.env.FAST_CHECK_SEED, seed);
  state.given.add(value);
  return { ...options, seed: value };
}

/**
 * Forgets the seeds given to the previous test file, and installs, once per worker, the plugin that fails a property
 * run whose seed `seeded` did not give.
 */
export function refuseUnseeded() {
  state.given.clear();
  if (state.installed) return;
  state.installed = true;
  fc.installGlobalPlugin(() => ({
    onAllRunsComplete(details) {
      const seed = details.runConfiguration.seed;
      if (!state.given.has(seed)) {
        throw new Error(
          `a property ran with seed ${seed}, not one given by seeded() (src/tests/helpers/fast-check-seed.js): ` +
            'pass seeded(<a seed of your own>, { numRuns }) as the parameters of fc.assert',
        );
      }
    },
  }));
}
