import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, fireEvent, waitFor } from '@testing-library/svelte';
import ServiceState from '../lib/components/ServiceState.svelte';
import { getState, setState } from '../lib/api.js';

vi.mock('../lib/api.js');

const known = ['start', 'a', 'b'];
const s = { name: 's', group_name: null };

/** A promise and what settles it. */
function later() {
  let settle;
  const answer = new Promise((resolve) => (settle = resolve));
  return [answer, settle];
}

describe('the state a service is in', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    getState.mockResolvedValue({ state: 'start', known });
  });

  async function shown() {
    const page = render(ServiceState, { props: { service: s } });
    return { ...page, select: await page.findByTestId('service-state-select') };
  }

  it('stays the one it is when a change is refused', async () => {
    const { select, findByRole } = await shown();
    setState.mockRejectedValue(new Error('refused'));
    select.value = 'a';
    await fireEvent.change(select);
    await findByRole('alert');
    await waitFor(() => expect(select.value).toBe('start'));
  });

  /** A server whose changes wait for `arrive`, which says whether they are refused. */
  function slowServer() {
    let state = 'start';
    let arrive;
    getState.mockImplementation(async () => ({ state, known }));
    setState.mockImplementation(async (_name, _group, to) => {
      const [refused, settle] = later();
      arrive = settle;
      if (await refused) throw new Error('refused');
      state = to;
      return { state, known };
    });
    return (refused) => waitFor(() => arrive(refused));
  }

  it.each([
    ['done', false, 'b'],
    ['refused', true, 'start'],
  ])('is the real one when it is read before a change is %s', async (_, refused, state) => {
    const arrive = slowServer();
    const { select, getByTestId, queryByRole } = await shown();
    select.value = 'b';
    await fireEvent.change(select);
    await fireEvent.click(getByTestId('service-state-refresh-button'));
    await new Promise((resolve) => setTimeout(resolve, 20));
    await arrive(refused);
    await waitFor(() => expect(getState).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(select.value).toBe(state));
    expect(getByTestId('service-state-reset-button').disabled).toBe(refused);
    expect(queryByRole('alert') !== null).toBe(refused);
  });

  it('is never that of the service shown before', async () => {
    const { rerender, findByRole, queryByTestId } = await shown();
    getState.mockRejectedValue(new Error('down'));
    await rerender({ service: { name: 't', group_name: null } });
    await findByRole('alert');
    expect(queryByTestId('service-state-select')).toBeNull();
  });
});
