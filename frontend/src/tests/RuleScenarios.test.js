// The scenarios of a rule in its form. Which one a request gets is judged by src/server/scenarios/tests.rs.
import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi } from 'vitest';
import * as fc from 'fast-check';
import RuleForm from '../lib/components/RuleForm.svelte';
import { chaosText, fromCard, toCard } from '../lib/scenarios.js';
import { checkRuleConflicts } from '../lib/api.js';
import { seeded } from './helpers/fast-check-seed.js';

vi.mock('../lib/api.js', () => ({
  validateScript: vi.fn(),
  getLogs: vi.fn().mockResolvedValue([]),
  checkRuleConflicts: vi.fn().mockResolvedValue({ conflicts: [] }),
}));

const template = (text) => [{ type: 'Template', template: text }];
const usual = {
  status: 200,
  headers: [{ name: 'X-A', value: 'a:b' }],
  body: template('ok'),
  chaos: null,
  events: null,
  file: null,
};
const chaos = { delay_ms: 5, delay_min_ms: 1, delay_max_ms: 9, error_rate: 0.5, error_status: 503 };
const rule = {
  name: 'order',
  method: 'GET',
  action: 'mock',
  conditions: { all_of: [], any_of: [] },
  response_mode: 'advanced',
  response: usual,
};

async function save(container, onSave) {
  await fireEvent.submit(container.querySelector('form'));
  await waitFor(() => expect(onSave).toHaveBeenCalled());
  return onSave.mock.calls.at(-1)[0];
}
const type = (el, value) => {
  el.value = value;
  return fireEvent.input(el);
};

describe('what a response says of its failures', () => {
  it('names the network failure, the speed and the limit', () => {
    const limit = { calls: 2, seconds: 60 };
    expect(chaosText({ error_rate: 1, error_status: 500, fault: 'NoResponse', bytes_per_second: 9, limit })).toBe(
      'fails 100 % of the time with connection closed without a response, sends 9 bytes per second, takes 2 calls every 60 s',
    );
    expect(chaosText({ error_rate: 0, fault: 'MidBody' })).toBe('');
  });
});

describe('The scenarios of a rule', () => {
  it('come back unchanged from cards that nobody touched, whatever their response holds', async () => {
    const text = fc.string({ maxLength: 8 });
    const fragment = fc.oneof(
      text.map((value) => ({ type: 'Literal', value })),
      text.map((value) => ({ type: 'Template', template: value })),
      fc.constant({ type: 'Uuid' }),
    );
    const scenario = fc.record({
      name: fc.stringMatching(/^[A-Za-z0-9._-]{1,9}$/),
      response: fc.record({
        status: fc.integer({ min: 100, max: 599 }),
        headers: fc.array(fc.record({ name: text, value: text }), { maxLength: 3 }),
        body: fc.array(fragment, { maxLength: 2 }),
        chaos: fc.option(fc.constant(chaos)),
        events: fc.option(fc.constant({ events: [{ event: null, data: 'x', delay_ms: 0 }], cut_at: null })),
        file: fc.option(fc.constant({ sha256: 'ab'.repeat(32), name: 'a.pdf' })),
        callbacks: fc.constant([{ url: '{{body.url}}', method: 'POST', delay_ms: 5, headers: [], body: 'x' }]),
      }),
    });
    await fc.assert(
      fc.property(scenario, (one) => {
        expect(fromCard(toCard(one))).toEqual(one);
      }),
      seeded(0x5ce9a, { numRuns: 300 }),
    );
  });

  it('start from a copy of the usual response, and are saved with the rule', async () => {
    const onSave = vi.fn();
    const { container, getByTestId, findByTestId, queryByTestId } = render(RuleForm, { props: { rule, onSave } });
    expect(queryByTestId('rule-form-scenario-add-button')).toBeNull();
    getByTestId('rule-form-scenarios').open = true;
    await fireEvent(getByTestId('rule-form-scenarios'), new Event('toggle'));
    await fireEvent.click(await findByTestId('rule-form-scenario-add-button'));
    await waitFor(() => expect(getByTestId('rule-form-scenario-name-0')).toHaveFocus());
    expect(getByTestId('rule-form-scenario-headers-0')).toHaveValue('X-A: a:b');
    await type(getByTestId('rule-form-scenario-name-0'), 'timeout');
    await type(getByTestId('rule-form-scenario-status-0'), '504');
    await type(getByTestId('rule-form-scenario-delay-0'), '3000');
    await type(getByTestId('rule-form-scenario-headers-0'), 'Retry-After: 5\n\nX-B:');
    await type(getByTestId('rule-form-scenario-body-0'), '');
    const saved = await save(container, onSave);
    expect(saved.response).toEqual(usual);
    expect(saved.scenarios).toEqual([
      {
        name: 'timeout',
        response: {
          status: 504,
          headers: [
            { name: 'Retry-After', value: '5' },
            { name: 'X-B', value: '' },
          ],
          body: [],
          chaos: { delay_ms: 3000, delay_min_ms: null, delay_max_ms: null, error_rate: 0, error_status: 500 },
          events: null,
          file: null,
        },
      },
    ]);
  });

  it('show the failures they hold, and start without those of the usual response', async () => {
    const onSave = vi.fn();
    const often = { ...usual, chaos };
    const props = { rule: { ...rule, response: often, scenarios: [{ name: 'a', response: often }] }, onSave };
    const { container, findByTestId, getByTestId, queryByTestId } = render(RuleForm, { props });
    const card = await findByTestId('rule-form-scenario-0');
    expect(card).toHaveTextContent('fails 50 % of the time with 503, waits from 1 to 9 ms');
    expect(getByTestId('rule-form-scenario-usual')).toHaveTextContent('fails 50 % of the time with 503');
    await fireEvent.click(getByTestId('rule-form-scenario-chaos-0'));
    expect(queryByTestId('rule-form-scenario-chaos-0')).toBeNull();
    await fireEvent.click(getByTestId('rule-form-scenario-add-button'));
    await waitFor(() => expect(getByTestId('rule-form-scenario-name-1')).toHaveFocus());
    await type(getByTestId('rule-form-scenario-name-1'), 'b');
    const saved = await save(container, onSave);
    expect(saved.response.chaos).toEqual(chaos);
    // The delay is a field of the card: what it shows is what is kept.
    const delayed = { ...chaos, delay_min_ms: null, delay_max_ms: null, error_rate: 0, error_status: 500 };
    expect(saved.scenarios.map(({ response }) => response.chaos)).toEqual([delayed, null]);
  });

  it('answer with the text that replaces their file or their events', () => {
    const events = { events: [{ event: null, data: 'x', delay_ms: 0 }], cut_at: null };
    for (const held of [{ file: { sha256: 'ab'.repeat(32), name: 'a.pdf' } }, { events }]) {
      const card = toCard({ name: 'a', response: { ...usual, body: [], ...held } });
      expect(card.body).toBeNull();
      const { response } = fromCard({ ...card, body: 'text' });
      expect(response).toEqual({ ...usual, body: template('text') });
    }
  });

  it('never keep a rule that relays from being saved', async () => {
    const onSave = vi.fn();
    const scenarios = [{ name: 'a', response: usual }];
    const { container, findByTestId } = render(RuleForm, { props: { rule: { ...rule, scenarios }, onSave } });
    await type(await findByTestId('rule-form-scenario-name-0'), '');
    await fireEvent.click(await findByTestId('rule-form-action-proxy-radio'));
    const saved = await save(container, onSave);
    expect([saved.action, saved.scenarios]).toEqual(['proxy', scenarios]);
  });

  it('are refused under one name, or with a header that has none', async () => {
    const onSave = vi.fn();
    const scenarios = ['a', 'b'].map((name) => ({ name, response: usual }));
    const props = { rule: { ...rule, scenarios }, onSave };
    const { container, findByTestId, getByTestId, findByText } = render(RuleForm, { props });
    await type(await findByTestId('rule-form-scenario-name-1'), 'a ');
    await fireEvent.submit(container.querySelector('form'));
    await findByText('Two scenarios have the name "a".');
    await type(getByTestId('rule-form-scenario-name-1'), 'c');
    await type(getByTestId('rule-form-scenario-headers-1'), 'no colon');
    await fireEvent.submit(container.querySelector('form'));
    await findByText('Scenario "c": write each header as "Name: value".');
    expect(onSave).not.toHaveBeenCalled();
    await fireEvent.click(getByTestId('rule-form-scenario-remove-1'));
    expect((await save(container, onSave)).scenarios).toEqual([{ name: 'a', response: usual }]);
  });
});
