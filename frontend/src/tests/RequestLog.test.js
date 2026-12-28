import { render, waitFor, fireEvent } from '@testing-library/svelte';
import { describe, it, expect, vi } from 'vitest';
import RequestLog from '../lib/components/RequestLog.svelte';
import { clearLogs, getLogs } from '../lib/api.js';

vi.mock('../lib/api.js', () => ({
  getLogs: vi.fn(),
  clearLogs: vi.fn(),
}));

describe('RequestLog date and time', () => {
  it('shows the date and the time of the request, not the time alone', async () => {
    const ts = new Date('2026-01-15T10:30:00').getTime();
    getLogs.mockResolvedValue([
      {
        timestamp: ts,
        service_name: 'svc-a',
        method: 'GET',
        path: '/svc-a/foo',
        mode: 'mock',
        rule_matched: 'r1',
        target_url: null,
        status: 200,
      },
    ]);

    const { getByText, container } = render(RequestLog);

    await waitFor(() => expect(getByText('svc-a')).toBeInTheDocument());

    // English has no regional date format of its own: dates follow the browser's locale (intlLocale()), the French
    // order is checked by french.test.js.
    const expected = new Date(ts).toLocaleString(undefined, {
      day: '2-digit',
      month: '2-digit',
      year: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
    });
    const cell = container.querySelector('.entry-time');
    expect(cell.textContent).toBe(expected);
  });

  it('names the date and time in the details of a request', async () => {
    getLogs.mockResolvedValue([
      {
        timestamp: Date.now(),
        service_name: 'svc-a',
        method: 'GET',
        path: '/svc-a/foo',
        mode: 'mock',
        rule_matched: 'r1',
        target_url: null,
        status: 200,
      },
    ]);
    const { getByText, getByTestId } = render(RequestLog);
    await waitFor(() => expect(getByTestId('request-log-detail-button-0')).toBeInTheDocument());
    getByTestId('request-log-detail-button-0').click();
    await waitFor(() => expect(getByText('Date/time')).toBeInTheDocument());
  });
});

describe('RequestLog: a response sent as server-sent events', () => {
  const entry = (stream) => ({
    timestamp: Date.now(),
    service_name: 'feed',
    method: 'GET',
    path: '/feed/log/42',
    mode: 'mock',
    rule_matched: 'log',
    target_url: null,
    status: 200,
    stream,
  });

  it('shows how far the stream got and the events it sent, in order', async () => {
    getLogs.mockResolvedValue([
      entry({
        planned: 3,
        sent_count: 2,
        sent: [{ data: 'pulling image' }, { event: 'progress', data: 'copied 3\nfailed: 0' }],
        sent_truncated: false,
        outcome: 'cut',
      }),
    ]);
    const { getByTestId } = render(RequestLog);
    await waitFor(() => expect(getByTestId('request-log-detail-button-0')).toBeInTheDocument());
    getByTestId('request-log-detail-button-0').click();

    await waitFor(() => expect(getByTestId('request-log-detail-stream')).toBeInTheDocument());
    expect(getByTestId('request-log-detail-stream')).toHaveTextContent('2 of 3 events sent, cut by its rule');
    const items = [...getByTestId('request-log-detail-stream-events').querySelectorAll('li')];
    expect(items.map((li) => li.textContent.trim().replace(/\s+/g, ' '))).toEqual([
      'pulling image',
      'progress copied 3 failed: 0',
    ]);
  });

  it('shows no stream line for an ordinary response', async () => {
    getLogs.mockResolvedValue([entry(undefined)]);
    const { getByTestId, queryByTestId } = render(RequestLog);
    await waitFor(() => expect(getByTestId('request-log-detail-button-0')).toBeInTheDocument());
    getByTestId('request-log-detail-button-0').click();
    await waitFor(() => expect(getByTestId('request-log-detail-modal')).toBeInTheDocument());
    expect(queryByTestId('request-log-detail-stream')).not.toBeInTheDocument();
  });
});

describe('RequestLog requests without a rule', () => {
  const entry = (mode, path, method = 'GET') => ({
    timestamp: 1,
    service_name: 'svc-a',
    group_name: null,
    method,
    path,
    mode,
    rule_matched: mode === 'mock' ? 'r1' : null,
    target_url: null,
    status: mode === 'mock' ? 200 : 404,
  });

  it('offers a rule for each of them, and for no other', async () => {
    const missed = entry('no-rule', '/svc-a/missed');
    // No rule may have the method PROPFIND.
    getLogs.mockResolvedValue([entry('mock', '/svc-a/known'), missed, entry('no-rule', '/svc-a', 'PROPFIND')]);
    const onCreateRule = vi.fn();
    const { findByTestId, queryByTestId } = render(RequestLog, { props: { onCreateRule } });
    const button = await findByTestId('request-log-create-rule-button-1');
    expect(button).toHaveAccessibleName('Create a rule for GET /svc-a/missed');
    expect(queryByTestId('request-log-create-rule-button-0')).toBeNull();
    expect(queryByTestId('request-log-create-rule-button-2')).toBeNull();
    await fireEvent.click(button);
    expect(onCreateRule).toHaveBeenCalledWith(missed);
  });

  it('clears the log once confirmed, and says when it could not', async () => {
    getLogs.mockResolvedValueOnce([entry('mock', '/svc-a/known')]).mockResolvedValue([]);
    clearLogs.mockResolvedValueOnce(null).mockRejectedValueOnce(new Error('down'));
    const onNotify = vi.fn();
    const { findByText, getByTestId, getByText } = render(RequestLog, { props: { onNotify } });
    await findByText('/svc-a/known');
    await fireEvent.click(getByTestId('request-log-clear-button'));
    expect(clearLogs).not.toHaveBeenCalled();
    await fireEvent.click(getByText('Yes, clear'));
    await findByText('No request intercepted yet.');
    expect(onNotify).not.toHaveBeenCalled();
    await fireEvent.click(getByTestId('request-log-clear-button'));
    await fireEvent.click(getByText('Yes, clear'));
    await waitFor(() => expect(onNotify).toHaveBeenCalledWith(expect.anything(), 'error'));
  });
});

describe('RequestLog: a connection closed by a rule', () => {
  it('is never shown as a success, and has a filter of its own', async () => {
    const entry = {
      timestamp: 1,
      service_name: 'svc',
      method: 'GET',
      mode: 'mock',
      rule_matched: 'r',
      target_url: null,
    };
    getLogs.mockResolvedValue([
      { ...entry, path: '/svc/closed', status: 0, fault: 'NoResponse' },
      { ...entry, path: '/svc/half', status: 200, fault: 'MidBody' },
      { ...entry, path: '/svc/whole', status: 200 },
    ]);
    const { container, getByTestId, getAllByRole, findByText } = render(RequestLog);
    await findByText('/svc/closed');
    const ok = () => [...container.querySelectorAll('.status')].map((one) => one.classList.contains('status-ok'));
    expect(ok()).toEqual([false, false, true]);
    await fireEvent.change(getByTestId('request-log-filter-status'), { target: { value: 'cut' } });
    await waitFor(() => expect(ok()).toEqual([false, false]));
    await fireEvent.click(getAllByRole('button', { name: /details/i })[0]);
    const detail = await waitFor(() => {
      const found = container.querySelector('dd .status');
      expect(found).not.toBeNull();
      return found;
    });
    expect(detail).toHaveTextContent('—');
    expect(detail).toHaveClass('status-err');
  });
});
