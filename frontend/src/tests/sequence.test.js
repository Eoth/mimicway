import * as fc from 'fast-check';
import { describe, expect, it } from 'vitest';
import { actionsOf, layoutOf, servicesOf, visible } from '../lib/sequence.js';
import { seeded } from './helpers/fast-check-seed.js';

const trace = (letter) => letter.repeat(32);
const call = (service, answered, duration, more = {}) => ({
  service_name: service,
  method: 'GET',
  path: `/${service}`,
  mode: 'mock',
  status: 200,
  timestamp: answered,
  duration_ms: duration,
  ...more,
});
const nameOf = (log) => log.service_name;
const shown = (action) => action.calls.map(({ log }) => log.service_name);

describe('the actions read in the request log', () => {
  it('puts the calls of a trace together, in the order they arrived, among those of another one', () => {
    const logs = [
      // Asked first, answered last.
      call('slow', 5000, 4000, { trace: trace('a') }),
      call('other', 2100, 50, { trace: trace('b') }),
      call('fast', 2000, 100, { trace: trace('a') }),
    ];
    const [latest, first] = actionsOf(logs, 1000);
    expect(shown(latest)).toEqual(['other']);
    expect(shown(first)).toEqual(['slow', 'fast']);
    expect(first.calls.map(({ number }) => number)).toEqual([1, 2]);
  });

  it('parts the calls without a trace where nothing is asked for longer than the pause', () => {
    const logs = [call('d', 5000, 10), call('c', 3400, 100), call('b', 2500, 1400), call('a', 1000, 0)];
    expect(actionsOf(logs, 1000).map(shown)).toEqual([['d'], ['a', 'b', 'c']]);
    expect(actionsOf(logs, 5000).map(shown)).toEqual([['a', 'b', 'c', 'd']]);
  });

  it('follows the order of arrival at the same millisecond, whichever was answered first', () => {
    const logs = [call('first', 1300, 300, { arrival: 1 }), call('second', 1000, 0, { arrival: 2 })];
    expect(actionsOf(logs, 1000).map(shown)).toEqual([['first', 'second']]);
    expect(actionsOf(logs.reverse(), 1000).map(shown)).toEqual([['first', 'second']]);
  });

  it('keeps the name of an action when an older one leaves the log', () => {
    const logs = [call('b', 9000, 0, { arrival: 2 }), call('a', 1000, 0, { arrival: 1 })];
    expect(actionsOf(logs.slice(0, 1), 1000)[0].key).toBe(actionsOf(logs, 1000)[0].key);
  });

  it('gives each call once, in an action of its trace, whatever the log', async () => {
    const drawn = fc.record({
      service: fc.constantFrom('a', 'b', 'c'),
      answered: fc.integer({ min: 0, max: 20_000 }),
      duration: fc.option(fc.integer({ min: 0, max: 5000 }), { nil: undefined }),
      trace: fc.option(fc.constantFrom(trace('a'), trace('b')), { nil: undefined }),
    });
    await fc.assert(
      fc.property(fc.array(drawn, { maxLength: 30 }), fc.integer({ min: 0, max: 5000 }), (calls, pause) => {
        const logs = calls.map((c, at) => call(c.service, c.answered, c.duration, { trace: c.trace, arrival: at + 1 }));
        const actions = actionsOf(logs, pause);
        const all = actions.flatMap((action) => action.calls.map(({ log }) => log));
        expect(all).toHaveLength(logs.length);
        expect(new Set(all)).toEqual(new Set(logs));
        expect(new Set(actions.map(({ key }) => key)).size).toBe(actions.length);
        const traces = actions.map((action) => action.trace).filter(Boolean);
        expect(new Set(traces).size).toBe(traces.length);
        for (const action of actions) {
          expect(action.calls.every(({ log }) => (log.trace ?? null) === action.trace)).toBe(true);
          const starts = action.calls.map(({ start }) => start);
          expect(starts).toEqual([...starts].sort((a, b) => a - b));
        }
      }),
      seeded(0x5e9e, { numRuns: 300 }),
    );
  });
});

describe('the drawing', () => {
  it('has one lifeline for each service, and each call reaches its own', () => {
    const logs = [call('b', 1200, 0), call('a', 1100, 0, { path: `/${'long'.repeat(50)}` }), call('b', 1000, 0)];
    const [action] = actionsOf(logs, 1000);
    const names = ['Your application', ...servicesOf(action, nameOf)];
    expect(names).toEqual(['Your application', 'b', 'a']);
    const { lanes, rows, height, width } = layoutOf(action, names, nameOf);
    expect(rows.map((row) => lanes.findIndex((lane) => lane.x === row.to))).toEqual([1, 2, 1]);
    expect(rows.every((row) => row.y < height && row.to < width)).toBe(true);
    // A request is cut before the lifeline it goes to.
    for (const row of rows) expect(row.request.length * 7.3).toBeLessThan(row.to - row.from);
  });

  it('tells apart two services of one name by their group, and leaves room for wider characters', () => {
    const logs = [
      call('customer-account-service-long (Alpha)', 1000, 0, { arrival: 1, path: `/${'注文'.repeat(40)}` }),
      call('customer-account-service-long (Beta)', 1100, 0, { arrival: 2 }),
    ];
    const [action] = actionsOf(logs, 1000);
    const { lanes, rows } = layoutOf(action, ['Your application', ...servicesOf(action, nameOf)], nameOf);
    expect(lanes.map(({ name }) => name)).toEqual([
      'Your application',
      'customer-ac…long (Alpha)',
      'customer-ac…-long (Beta)',
    ]);
    expect(lanes[1].whole).toBe('customer-account-service-long (Alpha)');
    // An ideogram is as wide as the text is high, 12.
    const ideograms = [...rows[0].request].filter((one) => one > '\u2e7f').length;
    expect(ideograms).toBeGreaterThan(5);
    expect(ideograms * 12 + (rows[0].request.length - ideograms) * 7.3).toBeLessThan(rows[0].to - rows[0].from);
  });

  it('is made at once for the longest paths a call may have', () => {
    const logs = [1, 2, 3].map((arrival) => call('a', 1000, 0, { arrival, path: `/${'a'.repeat(60_000)}` }));
    const [action] = actionsOf(logs, 1000);
    const start = performance.now();
    const { rows } = layoutOf(action, ['Your application', 'a'], nameOf);
    // A few milliseconds; two minutes when each character taken off had the others counted again.
    expect(performance.now() - start).toBeLessThan(5000);
    expect(rows.map((row) => row.request.slice(0, 9))).toEqual(['1. GET /a', '2. GET /a', '3. GET /a']);
  });

  it('writes by its number what shows nothing, and makes a file any reader opens', async () => {
    expect(visible('/a\uffff/\u202egnp.exe\n\0 é 注 😀')).toBe('/a\\u{ffff}/\\u{202e}gnp.exe\\u{a}\\u{0} é 注 😀');
    await fc.assert(
      fc.property(fc.string({ unit: 'binary', maxLength: 30 }), (path) => {
        const [action] = actionsOf([call('a', 1000, 0, { path })], 1000);
        const [row] = layoutOf(action, ['Your application', 'a'], nameOf).rows;
        const text = document.implementation.createDocument(null, 'text');
        text.documentElement.textContent = row.request;
        const read = new DOMParser().parseFromString(new XMLSerializer().serializeToString(text), 'text/xml');
        expect(read.documentElement.textContent).toBe(row.request);
        expect(row.request).not.toMatch(/[\p{C}\p{Zl}\p{Zp}]/u);
      }),
      seeded(0x5e9f, { numRuns: 300 }),
    );
  });
});
