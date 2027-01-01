// The callbacks of a rule in its form and in the request log. What they send is judged by src/server/callbacks/tests.rs.
import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi } from 'vitest';
import * as fc from 'fast-check';
import RequestLog from '../lib/components/RequestLog.svelte';
import RuleForm from '../lib/components/RuleForm.svelte';
import { ADDRESS_PATTERN, fromCard, refusalOf, toCard } from '../lib/callbacks.js';
import { getLogs } from '../lib/api.js';
import { seeded } from './helpers/fast-check-seed.js';

vi.mock('../lib/api.js', () => ({
  validateScript: vi.fn(),
  clearLogs: vi.fn(),
  getLogs: vi.fn().mockResolvedValue([]),
  checkRuleConflicts: vi.fn().mockResolvedValue({ conflicts: [] }),
}));

const response = { status: 202, headers: [], body: [], chaos: null, events: null, file: null };
const rule = {
  name: 'pay',
  method: 'POST',
  action: 'mock',
  conditions: { all_of: [], any_of: [] },
  response_mode: 'advanced',
  response,
};
const type = (el, value) => {
  el.value = value;
  return fireEvent.input(el);
};
async function save(container, onSave) {
  await fireEvent.submit(container.querySelector('form'));
  await waitFor(() => expect(onSave).toHaveBeenCalled());
  return onSave.mock.calls.at(-1)[0];
}

describe('The callbacks of a rule', () => {
  it('come back unchanged from cards that nobody touched', async () => {
    const name = fc.stringMatching(/^[A-Za-z-]{1,9}$/);
    const value = fc.stringMatching(/^([!-~]([ -~]{0,8}[!-~])?)?$/);
    const callback = fc.record({
      url: fc.constantFrom('{{body.url}}', 'http://api.test/{{body.id}}', 'HTTPS://api.test'),
      method: fc.constantFrom('POST', 'PUT'),
      delay_ms: fc.nat(600_000),
      headers: fc.array(fc.record({ name, value }), { maxLength: 3 }),
      body: fc.string(),
    });
    await fc.assert(
      fc.property(callback, (one) => {
        expect(fromCard(toCard(one))).toEqual(one);
        expect(refusalOf([toCard(one)])).toBeNull();
      }),
      seeded(0xca11b, { numRuns: 200 }),
    );
  });

  it('are written in cards, and saved with the response', async () => {
    const onSave = vi.fn();
    const { container, getByTestId, findByTestId } = render(RuleForm, { props: { rule, onSave } });
    getByTestId('rule-form-callbacks').open = true;
    await fireEvent(getByTestId('rule-form-callbacks'), new Event('toggle'));
    await fireEvent.click(await findByTestId('rule-form-callback-add-button'));
    await waitFor(() => expect(getByTestId('rule-form-callback-url-0')).toHaveFocus());
    await type(getByTestId('rule-form-callback-url-0'), ' {{body.callback_url}} ');
    await type(getByTestId('rule-form-callback-delay-0'), '2000');
    await type(getByTestId('rule-form-callback-headers-0'), 'no colon');
    await type(getByTestId('rule-form-callback-body-0'), '{"id": "{{body.id}}"}');
    await fireEvent.submit(container.querySelector('form'));
    expect(container).toHaveTextContent('Callback 1: write each header as "Name: value".');
    expect(onSave).not.toHaveBeenCalled();
    await type(getByTestId('rule-form-callback-headers-0'), 'X-Event: paid');
    const saved = await save(container, onSave);
    const expected = {
      url: '{{body.callback_url}}',
      method: 'POST',
      delay_ms: 2000,
      headers: [{ name: 'X-Event', value: 'paid' }],
      body: '{"id": "{{body.id}}"}',
    };
    expect(saved.response).toEqual({ ...response, callbacks: [expected] });
  });

  it('show in the scenarios that have them, until they are removed', async () => {
    const onSave = vi.fn();
    const calling = {
      ...response,
      callbacks: [{ url: '{{body.url}}', method: 'POST', delay_ms: 0, headers: [], body: '' }],
    };
    const props = { rule: { ...rule, response: calling, scenarios: [{ name: 'refused', response: calling }] }, onSave };
    const { container, findByTestId, getByTestId, queryByTestId } = render(RuleForm, { props });
    expect(await findByTestId('rule-form-scenario-usual')).toHaveTextContent('POST {{body.url}}');
    expect(await findByTestId('rule-form-callback-url-0')).toHaveValue('{{body.url}}');
    await fireEvent.click(getByTestId('rule-form-scenario-callbacks-0'));
    expect(queryByTestId('rule-form-scenario-callbacks-0')).toBeNull();
    const saved = await save(container, onSave);
    expect(saved.response.callbacks).toHaveLength(1);
    expect(saved.scenarios[0].response.callbacks).toBeUndefined();
  });

  it('go into a new scenario once their address is written', async () => {
    const calls = ['{{body.url}}', ' '].map((url) => ({ url, method: 'POST', delay_ms: 0, headers: [], body: '' }));
    const props = { rule: { ...rule, response: { ...response, callbacks: calls } }, onSave: vi.fn() };
    const { findByTestId, getByTestId } = render(RuleForm, { props });
    getByTestId('rule-form-scenarios').open = true;
    await fireEvent(getByTestId('rule-form-scenarios'), new Event('toggle'));
    await fireEvent.click(await findByTestId('rule-form-scenario-add-button'));
    const copied = await findByTestId('rule-form-scenario-callbacks-0');
    expect(copied.parentElement).toHaveTextContent('Then calls: POST {{body.url}}');
    expect(copied.parentElement.textContent.match(/POST/g)).toHaveLength(1);
  });

  it('have an address of HTTP or HTTPS, or a template', () => {
    const pattern = new RegExp(`^(?:${ADDRESS_PATTERN})$`, 'v');
    for (const url of ['http://a', 'HTTPS://a/b?c', '{{body.url}}', ' {{ body.host }}/a']) expect(url).toMatch(pattern);
    for (const url of ['', 'a/b', 'http://', 'ftp://a', '/a', '{body.url}']) expect(url).not.toMatch(pattern);
  });
});

describe('RequestLog: a callback', () => {
  const entry = (status, callback) => ({
    timestamp: 1_700_000_000_000,
    service_name: 'pay',
    group_name: null,
    method: 'POST',
    path: '/paid',
    mode: 'callback',
    rule_matched: 'pay',
    target_url: 'http://api.test/paid',
    status,
    captured: null,
    callback: { body: '', body_truncated: false, ...callback },
  });
  it('shows where it went and what it carried, or why nothing answered', async () => {
    const failed = { failure: 'unreachable', detail: 'Connection refused (os error 111)' };
    getLogs.mockResolvedValue([entry(200, { body: '{"id": 1}', body_truncated: true }), entry(0, failed)]);
    const { findByTestId, getByTestId, queryByTestId, getAllByText } = render(RequestLog);
    expect(await findByTestId('request-log-row-0')).toHaveTextContent('http://api.test/paid');
    expect(getByTestId('request-log-row-0').querySelector('.status-ok')).not.toBeNull();
    expect(getByTestId('request-log-row-1').querySelector('.status-err')).not.toBeNull();
    await fireEvent.click(getByTestId('request-log-detail-button-0'));
    expect(await findByTestId('request-log-callback-body')).toHaveTextContent('{"id": 1}');
    expect(getAllByText('The log keeps its start only.')).toHaveLength(1);
    // Nothing explains an answer that Mimicway did not give.
    expect(queryByTestId('request-log-why-button')).toBeNull();
    await fireEvent.click(getByTestId('request-log-detail-modal-close-button'));
    await fireEvent.click(getByTestId('request-log-detail-button-1'));
    const why = 'Nothing answers at this address. Connection refused (os error 111)';
    expect(await findByTestId('request-log-callback-failure')).toHaveTextContent(why);
  });
});
