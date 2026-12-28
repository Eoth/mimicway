import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import DriftPanel from '../lib/components/DriftPanel.svelte';
import { compareWithReal } from '../lib/api.js';

vi.mock('../lib/api.js', () => ({ compareWithReal: vi.fn() }));

const call = (more) => ({
  rule: 'one order',
  method: 'GET',
  path: '/shop/orders/42',
  verdict: 'same',
  mock_status: 200,
  real_status: 200,
  differences: [],
  difference_count: 0,
  ...more,
});

const answer = (compared, not_sent = []) => compareWithReal.mockResolvedValueOnce({ compared, not_sent });

function open(props = {}) {
  const view = render(DriftPanel, { props: { serviceName: 'shop', groupName: 'g', ...props } });
  const click = () => fireEvent.submit(view.getByTestId('drift-compare-shop').closest('form'));
  return { ...view, click };
}

describe('DriftPanel', () => {
  beforeEach(() => vi.clearAllMocks());

  it('sends nothing before the click, then says every kind of difference', async () => {
    const { click, findByTestId, getByTestId } = open();
    expect(compareWithReal).not.toHaveBeenCalled();
    answer([
      call({
        verdict: 'different',
        real_status: 201,
        differences: [
          { what: 'status', mock: 200, real: 201 },
          { what: 'content_type', mock: null, real: 'text/xml' },
          { what: 'format', mock: 'json', real: 'empty' },
          { what: 'missing', path: 'customer.vat' },
          { what: 'extra', path: 'lines[].qty' },
          { what: 'type', path: 'id', mock: ['number'], real: ['text', 'boolean'] },
          { what: 'type', path: '', mock: ['object'], real: ['list'] },
        ],
        difference_count: 9,
      }),
    ]);
    await click();
    const results = await findByTestId('drift-results-shop');
    expect([...results.querySelectorAll('li li')].map((li) => li.textContent)).toEqual([
      'Status: 200 in the mock, 201 in the real service',
      'Content type: none in the mock, text/xml in the real service',
      'Body: JSON in the mock, empty in the real service',
      'Only in the real service: customer.vat',
      'Only in the mock: lines[].qty',
      'id: a number in the mock, a text or true or false in the real service',
      'Body: an object in the mock, a list in the real service',
    ]);
    expect(results.textContent).toContain('And 2 more.');
    expect(getByTestId('drift-status-shop').textContent).toContain('1 request compared.');
  });

  it('sends a method that may change something only once it is ticked, with the authorization given', async () => {
    const { click, findByTestId, getByTestId, queryByTestId } = open();
    expect(queryByTestId('drift-method-POST')).toBeNull();
    answer([], [{ reason: 'method', method: 'POST', count: 2 }]);
    await click();
    expect(compareWithReal).toHaveBeenLastCalledWith('shop', 'g', { methods: [], authorization: '' });
    await fireEvent.click(await findByTestId('drift-method-POST'));
    const field = getByTestId('drift-authorization-shop');
    field.value = 'Bearer t';
    await fireEvent.input(field);
    answer([call({ method: 'POST' })]);
    await click();
    expect(compareWithReal).toHaveBeenLastCalledWith('shop', 'g', { methods: ['POST'], authorization: 'Bearer t' });
    await waitFor(() => expect(getByTestId('drift-status-shop').textContent).toContain('No difference found.'));
    // Still offered, to be unticked.
    expect(getByTestId('drift-method-POST').checked).toBe(true);
  });

  it('says why an answer or a request was not compared', async () => {
    const { click, findByTestId, container } = open();
    answer(
      [
        call({ verdict: 'credentials', real_status: 401 }),
        call({ verdict: 'unreachable', real_status: null }),
        call({ verdict: 'timeout', real_status: null }),
        call({ verdict: 'refused_target', real_status: null }),
        ...['not_a_document', 'too_large', 'encoded', 'format'].map((unread) => call({ unread })),
      ],
      ['body', 'no_rule', 'bound'].map((reason) => ({ reason, method: 'GET', count: 2 })),
    );
    await click();
    const said = [...(await findByTestId('drift-results-shop')).querySelectorAll('li > p')].map((p) => p.textContent);
    expect(new Set(said).size).toBe(9);
    expect(said[0]).toContain('(401)');
    for (const text of ['their whole body', 'no rule answers them', 'within 30 seconds'])
      expect(container.textContent).toContain(text);
  });

  it('forgets what it shows and holds when another service opens, even with an answer on its way', async () => {
    const { click, rerender, getByTestId, queryByTestId } = open();
    const field = getByTestId('drift-authorization-shop');
    field.value = 'Bearer t';
    await fireEvent.input(field);
    let arrives;
    compareWithReal.mockReturnValueOnce(new Promise((resolve) => (arrives = resolve)));
    await click();
    await rerender({ serviceName: 'other', groupName: 'g' });
    arrives({ compared: [call()], not_sent: [] });
    await waitFor(() => expect(getByTestId('drift-compare-other').disabled).toBe(false));
    expect(queryByTestId('drift-results-other')).toBeNull();
    expect(getByTestId('drift-authorization-other').value).toBe('');
  });

  it('shows the refusal of the server', async () => {
    const { click, findByTestId } = open();
    compareWithReal.mockRejectedValueOnce(new Error('no target'));
    await click();
    expect((await findByTestId('drift-error-shop')).textContent).toContain('no target');
  });
});
