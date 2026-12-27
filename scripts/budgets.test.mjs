import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { interfaceBytes, judge, kib, SLACK, switches } from './budgets.mjs';

test('a change that adds 1 % is over the budget, wherever the measure stood', () => {
  for (let budget = 1000; budget < 20_000_000; budget = Math.round(budget * 1.7)) {
    const accepted = [];
    for (const measure of [Math.ceil(budget * (1 - SLACK)) + 1, Math.round(budget * 0.995), budget]) {
      assert.equal(judge(measure, budget), null, `${measure} for ${budget}`);
      accepted.push(measure);
    }
    for (const measure of accepted) assert.match(judge(Math.ceil(measure * 1.01), budget), /over by/);
  }
});

test('a measure well under its budget asks to lower it', () => {
  assert.match(judge(900, 1000), /lower the budget to 900/);
});

test('the interface weighs what is sent: the compressed copy when there is one, never both', () => {
  const dist = mkdtempSync(path.join(tmpdir(), 'budgets-'));
  try {
    mkdirSync(path.join(dist, 'assets'));
    writeFileSync(path.join(dist, 'index.html'), 'x'.repeat(10));
    assert.throws(() => interfaceBytes(dist), /npm run build/);
    writeFileSync(path.join(dist, 'assets', 'index.js'), 'x'.repeat(1000));
    writeFileSync(path.join(dist, 'assets', 'index.js.gz'), 'x'.repeat(300));
    writeFileSync(path.join(dist, 'assets', 'small.css'), 'x'.repeat(20));
    assert.equal(interfaceBytes(dist), 330);
  } finally {
    rmSync(dist, { recursive: true });
  }
});

test('the memory and the wake-ups are read in the status of a process', () => {
  const status =
    'Name:\tmimicway\nRssAnon:\t    1600 kB\nvoluntary_ctxt_switches:\t41\nnonvoluntary_ctxt_switches:\t2\n';
  assert.equal(kib(status, 'RssAnon'), 1600);
  assert.throws(() => kib(status, 'VmRSS'), /VmRSS/);
  assert.equal(switches([status, status]), 86);
});
