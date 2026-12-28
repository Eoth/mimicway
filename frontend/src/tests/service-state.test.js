import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, fireEvent, waitFor } from '@testing-library/svelte';
import ServiceState from '../lib/components/ServiceState.svelte';
import { getState, setState } from '../lib/api.js';
import { Asked } from '../lib/asked.svelte.js';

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

  it('can be changed after a reading that gets no answer, which is not shown when it comes', async () => {
    const { select, getByTestId } = await shown();
    const [slow, settle] = later();
    getState.mockReturnValue(slow);
    vi.useFakeTimers();
    try {
      await fireEvent.click(getByTestId('service-state-refresh-button'));
      setState.mockResolvedValue({ state: 'b', known });
      select.value = 'b';
      await fireEvent.change(select);
      expect(setState).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(5000);
      expect(setState).toHaveBeenCalled();
      settle({ state: 'start', known });
      await vi.advanceTimersByTimeAsync(0);
      expect(select.value).toBe('b');
      expect(getByTestId('service-state-reset-button').disabled).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('is the one a slow change gave, when both were asked behind a reading that gets no answer', async () => {
    vi.useFakeTimers();
    try {
      const asked = new Asked();
      let state = 'start';
      const read = async () => state;
      const change = () => new Promise((resolve) => setTimeout(() => resolve((state = 'b')), 1500));
      asked.show(s, () => new Promise(() => {}));
      await vi.advanceTimersByTimeAsync(1000);
      asked.ask(change);
      await vi.advanceTimersByTimeAsync(100);
      asked.ask(read);
      await vi.advanceTimersByTimeAsync(10_000);
      expect(asked.answer).toBe('b');
    } finally {
      vi.useRealTimers();
    }
  });

  it('is never an old one of the service shown again', async () => {
    const { rerender, select, findByTestId, getByTestId } = await shown();
    expect(select.value).toBe('start');
    const [slow, settle] = later();
    getState.mockReturnValueOnce(slow);
    await fireEvent.click(getByTestId('service-state-refresh-button'));
    getState.mockResolvedValue({ state: 'b', known });
    await rerender({ service: { name: 't', group_name: null } });
    await rerender({ service: s });
    const again = await findByTestId('service-state-select');
    settle({ state: 'a', known });
    await slow;
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(again.value).toBe('b');
  });

  it('is never that of the service shown before', async () => {
    const { rerender, findByRole, queryByTestId } = await shown();
    getState.mockRejectedValue(new Error('down'));
    await rerender({ service: { name: 't', group_name: null } });
    await findByRole('alert');
    expect(queryByTestId('service-state-select')).toBeNull();
  });
});
