import { render, waitFor, fireEvent } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import RequestLog from '../lib/components/RequestLog.svelte';
import MessagingLog from '../lib/components/MessagingLog.svelte';
import { getLogs, getMessagingLogs } from '../lib/api.js';
import { resetLogFilters } from '../lib/log-filters.svelte.js';

vi.mock('../lib/api.js');

const call = (service_name, path, group_name = null) => ({
  timestamp: Date.now(),
  service_name,
  group_name,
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

// Chooses the service shown under `label` in the log's service filter.
function selectService(screen, label) {
  const select = screen.getByTestId('request-log-filter-service');
  select.value = [...select.options].find((o) => o.textContent.trim() === label).value;
}

const selectedService = (screen) => {
  const select = screen.getByTestId('request-log-filter-service');
  return select.options[select.selectedIndex].textContent.trim();
};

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
    selectService(first, 'orders');
    await fireEvent.change(first.getByTestId('request-log-filter-service'));
    await waitFor(() => expect(first.queryByText('/billing/invoices/7')).toBeNull());
    first.unmount();

    const again = render(RequestLog);
    await waitFor(() => expect(again.getByText('/orders/customer-1234')).toBeInTheDocument());
    expect(again.queryByText('/billing/invoices/7')).toBeNull();
    expect(again.getByTestId('request-log-filter-search').value).toBe('customer-1234');
    expect(selectedService(again)).toBe('orders');
    expect(again.getByTestId('request-log-clear-filters-button').textContent).toContain('2');
    expect(storage()).toBe(before);

    await fireEvent.click(again.getByTestId('request-log-clear-filters-button'));
    await waitFor(() => expect(again.getByText('/billing/invoices/7')).toBeInTheDocument());
  });

  it('still offers the filtered service once its calls have left the log', async () => {
    getLogs.mockResolvedValue([call('billing', '/billing/invoices/7'), call('orders', '/orders/1')]);
    const first = render(RequestLog);
    await waitFor(() => expect(first.getByText('/orders/1')).toBeInTheDocument());
    selectService(first, 'orders');
    await fireEvent.change(first.getByTestId('request-log-filter-service'));
    first.unmount();

    getLogs.mockResolvedValue([call('billing', '/billing/invoices/8')]);
    const again = render(RequestLog);
    await waitFor(() => expect(again.getByText('No request matches the filters.')).toBeInTheDocument());
    expect(selectedService(again)).toBe('orders');
  });

  it('tells apart two services of the same name in two groups', async () => {
    getLogs.mockResolvedValue([
      call('users', '/users/in-team-a', 'team-a'),
      call('users', '/users/in-team-b', 'team-b'),
      call('users', '/users/ungrouped'),
    ]);
    const screen = render(RequestLog);
    await waitFor(() => expect(screen.getByText('/users/in-team-a')).toBeInTheDocument());
    const labels = [...screen.getByTestId('request-log-filter-service').options].map((o) => o.textContent.trim());
    expect(labels).toEqual(['All services', 'users', 'users (team-a)', 'users (team-b)']);
    selectService(screen, 'users (team-b)');
    await fireEvent.change(screen.getByTestId('request-log-filter-service'));
    await waitFor(() => expect(screen.queryByText('/users/in-team-a')).toBeNull());
    expect(screen.getByText('/users/in-team-b')).toBeInTheDocument();
    expect(screen.queryByText('/users/ungrouped')).toBeNull();
    expect(screen.getByTestId('request-log-row-0').textContent).toContain('users (team-b)');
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

  it('names each value of a line for screen readers, as the column headers did', async () => {
    getLogs.mockResolvedValue([call('orders', '/orders/1')]);
    const requests = render(RequestLog);
    await waitFor(() => expect(requests.getByText('/orders/1')).toBeInTheDocument());
    const names = (row) => [...row.querySelectorAll('.sr-only')].map((e) => e.textContent.trim());
    expect(names(requests.getByTestId('request-log-row-0'))).toEqual([
      'Date/time',
      'Service',
      'Method',
      'Path',
      'Mode',
      'Rule / target',
      'Status',
    ]);
    requests.unmount();

    getMessagingLogs.mockResolvedValue([message('orders.in')]);
    const messages = render(MessagingLog);
    await waitFor(() => expect(messages.getByText('orders.in')).toBeInTheDocument());
    expect(names(messages.getByTestId('messaging-log-row-0'))).toEqual([
      'Date/time',
      'Topic',
      'Service / rule',
      'Size',
    ]);
  });
});
