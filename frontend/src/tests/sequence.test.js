import fc from 'fast-check';
import { describe, expect, it } from 'vitest';
import { actionsOf, layoutOf, servicesOf } from '../lib/sequence.js';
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

  it('keeps the order of the log at the same millisecond, and calls without a duration', () => {
    const logs = [call('second', 1000), call('first', 1000)];
    expect(actionsOf(logs, 1000).map(shown)).toEqual([['first', 'second']]);
  });

  it('gives each call once, in an action of its trace, whatever the log', () => {
    const drawn = fc.record({
      service: fc.constantFrom('a', 'b', 'c'),
      answered: fc.integer({ min: 0, max: 20_000 }),
      duration: fc.option(fc.integer({ min: 0, max: 5000 }), { nil: undefined }),
      trace: fc.option(fc.constantFrom(trace('a'), trace('b')), { nil: undefined }),
    });
    fc.assert(
      fc.property(fc.array(drawn, { maxLength: 30 }), fc.integer({ min: 0, max: 5000 }), (calls, pause) => {
        const logs = calls.map((c) => call(c.service, c.answered, c.duration, { trace: c.trace }));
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
});
