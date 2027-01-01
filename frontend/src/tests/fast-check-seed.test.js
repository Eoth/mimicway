// Tests of the seeds of the interface's property tests: a property whose seed did not come from
// helpers/fast-check-seed.js fails, and no source draws cases where that check cannot see it.
import { describe, it, expect } from 'vitest';
import * as fc from 'fast-check';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { chosen, seeded } from './helpers/fast-check-seed.js';

const frontend = join(__dirname, '..', '..');

function sources(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === 'node_modules' ? [] : sources(path);
    return /\.(?:m?js|svelte)$/.test(entry.name) ? [path] : [];
  });
}

const always = fc.property(fc.nat(), () => true);

describe('the seed of a property test', () => {
  it('refuses a property that draws its own seed, or one written without seeded()', async () => {
    await expect(fc.assert(always)).rejects.toThrow(/not one given by seeded\(\)/);
    await expect(fc.assert(always, { numRuns: 5 })).rejects.toThrow(/not one given by seeded\(\)/);
    await expect(fc.assert(always, { seed: 1234567, numRuns: 5 })).rejects.toThrow(/seed 1234567, not one given/);
  });

  it('refuses an asynchronous property without its seed too', async () => {
    await expect(fc.assert(fc.property(fc.nat(), async () => true))).rejects.toThrow(/not one given by seeded/);
  });

  it('accepts a property whose seed seeded() gave, and replays the same cases', async () => {
    const drawn = async () => {
      const seen = [];
      await fc.assert(
        fc.property(fc.string(), (text) => {
          seen.push(text);
        }),
        seeded(-1983741, { numRuns: 20 }),
      );
      return seen;
    };
    expect(await drawn()).toEqual(await drawn());
  });

  it('takes the written seed, or a readable FAST_CHECK_SEED, and stops on an unreadable one', () => {
    expect(chosen(undefined, 42)).toBe(42);
    expect(chosen('7', 42)).toBe(7);
    expect(chosen('-2147483648', 42)).toBe(-(2 ** 31));
    for (const text of ['', 'abc', '1e3', '0x10', '1.5', '2147483648', ' 7']) {
      expect(() => chosen(text, 42), text).toThrow(/FAST_CHECK_SEED/);
    }
    expect(() => chosen(undefined, 2 ** 31)).toThrow(/not a 32-bit signed integer/);
    expect(() => chosen(undefined, 1.5)).toThrow(/not a 32-bit signed integer/);
  });

  it('no source draws cases outside a property run, or turns the check off', () => {
    const files = [...sources(join(frontend, 'src')), ...sources(join(frontend, 'e2e'))];
    expect(files.length).toBeGreaterThan(100);
    const problems = [];
    let properties = 0;
    for (const file of files) {
      const text = readFileSync(file, 'utf8');
      if (!text.includes('fast-check')) continue;
      const where = relative(frontend, file);
      // A property test runs under Vitest, whose setup installs the check; Playwright's specs do not.
      if (!where.startsWith('src/')) problems.push(`${where}: fast-check outside the unit tests`);
      if (['src/tests/fast-check-seed.test.js', 'src/tests/helpers/fast-check-seed.js'].includes(where)) continue;
      for (const [pattern, what] of [
        [/\bnoGlobalPlugins\b/, 'a run that skips the check of its seed'],
        [/\b(?:sample|statistics)\s*\(/, 'cases drawn outside a property run'],
        [/(?<!\bawait )\bfc\.assert\(/, 'a property that its test does not wait for: it would pass whatever it finds'],
        [/\b(?:configureGlobal|resetConfigureGlobal)\s*\(/, 'a configuration shared outside the helper'],
      ]) {
        if (pattern.test(text)) problems.push(`${where}: ${what}`);
      }
      properties += (text.match(/\bfc\.assert\(/g) ?? []).length;
    }
    expect(problems).toEqual([]);
    // The check reads the real property tests.
    expect(properties).toBeGreaterThanOrEqual(16);
  });
});
