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

  it('is the last one asked for, whatever comes back after', async () => {
    const { select, getByTestId } = await shown();
    const [slow, settle] = later();
    getState.mockReturnValue(slow);
    await fireEvent.click(getByTestId('service-state-refresh-button'));
    setState.mockResolvedValue({ state: 'b', known });
    select.value = 'b';
    await fireEvent.change(select);
    await waitFor(() => expect(getByTestId('service-state-reset-button').disabled).toBe(false));
    settle({ state: 'start', known });
    await slow;
    await waitFor(() => expect(select.value).toBe('b'));
    expect(getByTestId('service-state-reset-button').disabled).toBe(false);
  });

  it('is never that of the service shown before', async () => {
    const { rerender, findByRole, queryByTestId } = await shown();
    getState.mockRejectedValue(new Error('down'));
    await rerender({ service: { name: 't', group_name: null } });
    await findByRole('alert');
    expect(queryByTestId('service-state-select')).toBeNull();
  });
});
