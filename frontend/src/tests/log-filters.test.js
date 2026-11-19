import { render, waitFor, fireEvent } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import RequestLog from '../lib/components/RequestLog.svelte';
import MessagingLog from '../lib/components/MessagingLog.svelte';
import { getLogs, getMessagingLogs } from '../lib/api.js';
import { resetLogFilters } from '../lib/log-filters.svelte.js';

vi.mock('../lib/api.js');

const call = (service_name, path) => ({
  timestamp: Date.now(),
  service_name,
  method: 'GET',
  path,
  mode: 'mock',
  rule_matched: 'a-rule',
  target_url: null,
  status: 200,
});

const message = (topic) => ({
  timestamp: Date.now(),
  direction: 'in',
  topic,
  service_name: 'svc',
  rule_matched: 'a-rule',
  matched: true,
  body_preview: '{}',
  body_truncated: false,
  body_size_bytes: 2,
});

const storage = () => JSON.stringify([{ ...localStorage }, { ...sessionStorage }]);

// The filters of both logs outlive their screen while the page stays open (leaving a log unmounts it), and are never
// written to the browser's storage.
describe('Log filters', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetLogFilters();
  });

  it('keeps the filters of the request log when it is shown again, in memory only', async () => {
    getLogs.mockResolvedValue([call('billing', '/billing/invoices/7'), call('orders', '/orders/customer-1234')]);
    const before = storage();
    const first = render(RequestLog);
    await waitFor(() => expect(first.getByText('/orders/customer-1234')).toBeInTheDocument());
    const search = first.getByTestId('request-log-filter-search');
    search.value = 'customer-1234';
    await fireEvent.input(search);
    first.getByTestId('request-log-filter-service').value = 'orders';
    await fireEvent.change(first.getByTestId('request-log-filter-service'));
    await waitFor(() => expect(first.queryByText('/billing/invoices/7')).toBeNull());
    first.unmount();

    const again = render(RequestLog);
    await waitFor(() => expect(again.getByText('/orders/customer-1234')).toBeInTheDocument());
    expect(again.queryByText('/billing/invoices/7')).toBeNull();
    expect(again.getByTestId('request-log-filter-search').value).toBe('customer-1234');
    expect(again.getByTestId('request-log-filter-service').value).toBe('orders');
    expect(again.getByTestId('request-log-clear-filters-button').textContent).toContain('2');
    expect(storage()).toBe(before);

    await fireEvent.click(again.getByTestId('request-log-clear-filters-button'));
    await waitFor(() => expect(again.getByText('/billing/invoices/7')).toBeInTheDocument());
  });

  it('still offers the filtered service once its calls have left the log', async () => {
    getLogs.mockResolvedValue([call('billing', '/billing/invoices/7'), call('orders', '/orders/1')]);
    const first = render(RequestLog);
    await waitFor(() => expect(first.getByText('/orders/1')).toBeInTheDocument());
    first.getByTestId('request-log-filter-service').value = 'orders';
    await fireEvent.change(first.getByTestId('request-log-filter-service'));
    first.unmount();

    getLogs.mockResolvedValue([call('billing', '/billing/invoices/8')]);
    const again = render(RequestLog);
    await waitFor(() => expect(again.getByText('No request matches the filters.')).toBeInTheDocument());
    expect(again.getByTestId('request-log-filter-service').value).toBe('orders');
  });

  it('keeps the filters of the Kafka log when it is shown again, in memory only', async () => {
    getMessagingLogs.mockResolvedValue([message('orders.in'), message('billing.in')]);
    const before = storage();
    const first = render(MessagingLog);
    await waitFor(() => expect(first.getByText('billing.in')).toBeInTheDocument());
    const search = first.getByTestId('messaging-log-filter-search');
    search.value = 'orders';
    await fireEvent.input(search);
    await waitFor(() => expect(first.queryByText('billing.in')).toBeNull());
    first.unmount();

    const again = render(MessagingLog);
    await waitFor(() => expect(again.getByText('orders.in')).toBeInTheDocument());
    expect(again.queryByText('billing.in')).toBeNull();
    expect(again.getByTestId('messaging-log-filter-search').value).toBe('orders');
    expect(storage()).toBe(before);
  });
});
