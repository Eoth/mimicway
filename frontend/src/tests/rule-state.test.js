import { describe, it, expect } from 'vitest';
import { ruleState, statesOf } from '../lib/rule-state.js';

describe('the state of a rule, from the fields of the form', () => {
  for (const [onlyIn, goTo, after, state] of [
    ['', '', 1, undefined],
    [' ', '', 5, undefined],
    [' paid ', '', 5, { only_in: 'paid' }],
    ['', 'paid', 1, { go_to: 'paid' }],
    ['', 'paid', null, { go_to: 'paid' }],
    ['', 'paid', -2, { go_to: 'paid' }],
    ['start', 'paid', 2.7, { only_in: 'start', go_to: 'paid', after: 2 }],
  ]) {
    it(`"${onlyIn}", "${goTo}", ${after}`, () => {
      expect(ruleState({ onlyIn, goTo, after })).toEqual(state);
    });
  }

  it('names each state once, the start first', () => {
    const rules = [{ state: { only_in: 'b', go_to: 'a' } }, {}, { state: { only_in: 'a', go_to: 'start' } }];
    expect(statesOf(rules)).toEqual(['start', 'b', 'a']);
    expect(statesOf(undefined)).toEqual(['start']);
  });
});
