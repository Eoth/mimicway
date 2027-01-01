import { describe, it, expect } from 'vitest';
import * as fc from 'fast-check';
import { readReport, requestOf, writeReport } from '../lib/problem-report.js';
import { explanation } from './helpers/screens.js';
import { seeded } from './helpers/fast-check-seed.js';

const about = { version: '1.2.3', service: 'g/s', answer: '404 (no-rule)', sentence: 'When…' };
const text = fc.string({ unit: 'binary' });
const pairs = fc.dictionary(text, text);
const request = fc.record({
  method: fc.constantFrom('GET', 'POST'),
  path: text,
  remaining_path: text,
  path_params: pairs,
  query_params: pairs,
  headers: pairs,
  body: text,
  body_truncated: fc.boolean(),
  content_type: fc.option(text),
});

describe('a problem report', () => {
  it('is read back whatever the request holds and whatever a ticket writes around it', async () => {
    await fc.assert(
      fc.property(request, fc.string(), (sent, around) => {
        const written = writeReport({ request: sent, explanation, about });
        const before = around.replaceAll('{"mimicway_report"', '');
        const read = readReport(`${before}\n${written}\n${around.replaceAll('}', '')}`);
        expect(JSON.stringify(read)).toBe(
          JSON.stringify({ rule: explanation.rule, request: sent, service: about.service }),
        );
      }),
      seeded(1812, { numRuns: 300 }),
    );
  });

  it('says the request, each verdict, the rule and the version', () => {
    const sent = { method: 'GET', path: '/s/x', remaining_path: '/x' };
    const lines = writeReport({ request: sent, explanation, about }).split('\n');
    expect(lines.slice(2, 14)).toEqual([
      'Request: GET /s/x',
      'Service: g/s',
      'Answer: 404 (no-rule)',
      'Rule: r1. When…',
      '  ✗ State "1" (the service was in the state "start")',
      '  ✓ Query parameter "q" = "1" (value found: 1)',
      '  ✗ Query parameter "q" = "1" (value found: 2)',
      '  ✗ Query parameter "q" = "1"',
      '  ⚠ Query parameter "q" = "1"',
      '  ⚠ Raw body is present (one is enough)',
      'Version: 1.2.3',
      '',
    ]);
  });

  it('says the state that kept the rule from answering', () => {
    const rule = { ...explanation.rule, state: { only_in: 'finished' } };
    for (const [state, state_matches, said] of [
      [undefined, false, '  ✗ State "finished" (the service was in the state "start")'],
      ['finished', true, '  ✓ State "finished" (the service was in the state "finished")'],
    ]) {
      const sent = { method: 'GET', path: '/s/x', remaining_path: '/x', state };
      const report = writeReport({ request: sent, explanation: { ...explanation, rule, state_matches }, about });
      expect(report.split('\n')).toContain(said);
    }
  });

  it('is refused when it is no report, or cut', () => {
    const whole = writeReport({ request: { method: 'GET', path: '/', remaining_path: '/' }, explanation: null, about });
    expect(readReport(whole)).toMatchObject({ rule: null });
    for (const other of ['', 'hello', '{"mimicway_report":1}', whole.slice(0, -2), whole.replace('"method"', '"m"')]) {
      expect(readReport(other), other).toBeNull();
    }
  });

  it('has the request of a log line, none for a call relayed without being read', () => {
    expect(requestOf({ method: 'GET', path: '/s', captured: null })).toBeNull();
    expect(requestOf({ method: 'GET', path: '/s', captured: { remaining_path: '/' } })).toEqual({
      method: 'GET',
      path: '/s',
      remaining_path: '/',
    });
  });
});
