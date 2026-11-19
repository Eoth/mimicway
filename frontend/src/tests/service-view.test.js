import { render, fireEvent } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import ServiceList from '../lib/components/ServiceList.svelte';
import { pingService } from '../lib/api.js';
import { resetGroupExpansionState, setGroupExpanded } from '../lib/group-expansion-state.svelte.js';
import { SERVICE_VIEW_KEY, resetServiceViewState } from '../lib/service-view.svelte.js';

vi.mock('../lib/api.js');

const service = (name, group_name = null) => ({
  name,
  listen_path: `/${name}/*`,
  real_target_url: `http://${name}:80`,
  is_mocked: true,
  group_name,
  rules: [],
});

// Two groups hold a service of the same name: each is folded and unfolded on its own.
const services = [service('users'), service('orders'), service('users', 'team-a')];

const compactButton = (screen) => screen.getByTestId('service-list-compact-button');

describe('Compact view of the list of services', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    resetServiceViewState();
    resetGroupExpansionState();
    setGroupExpanded('__ungrouped__', true);
    setGroupExpanded('team-a', true);
  });

  it('shows full cards until compact is chosen, then one line per service', async () => {
    const screen = render(ServiceList, { props: { services } });
    expect(compactButton(screen).getAttribute('aria-pressed')).toBe('false');
    expect(screen.getByText('http://orders:80')).toBeInTheDocument();
    expect(screen.queryByTestId('service-card-fold-button-orders')).toBeNull();

    await fireEvent.click(compactButton(screen));
    expect(compactButton(screen).getAttribute('aria-pressed')).toBe('true');
    expect(screen.queryByText('http://orders:80')).toBeNull();
    const fold = screen.getByTestId('service-card-fold-button-orders');
    expect(fold.getAttribute('aria-expanded')).toBe('false');
    expect(screen.getByTestId('service-card-configure-button-orders')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Mock orders' })).toBeInTheDocument();
  });

  it('keeps the choice in the browser like the theme, and the unfolded services in memory only', async () => {
    const first = render(ServiceList, { props: { services } });
    await fireEvent.click(compactButton(first));
    await fireEvent.click(first.getByTestId('service-card-fold-button-orders'));
    expect(localStorage.getItem(SERVICE_VIEW_KEY)).toBe('compact');
    expect(Object.keys(localStorage)).toEqual([SERVICE_VIEW_KEY]);
    first.unmount();

    // Shown again in the same page: still compact, the service still unfolded.
    const again = render(ServiceList, { props: { services } });
    expect(again.getByTestId('service-card-fold-button-orders').getAttribute('aria-expanded')).toBe('true');
    again.unmount();

    // A new page (the module's state read again from the browser): compact, every service folded.
    resetServiceViewState();
    const reloaded = render(ServiceList, { props: { services } });
    expect(compactButton(reloaded).getAttribute('aria-pressed')).toBe('true');
    expect(reloaded.getByTestId('service-card-fold-button-orders').getAttribute('aria-expanded')).toBe('false');
  });

  it('unfolds a service apart from the one of the same name in another group', async () => {
    const screen = render(ServiceList, { props: { services } });
    await fireEvent.click(compactButton(screen));
    const [ungrouped, inTeam] = screen.getAllByTestId('service-card-fold-button-users');
    expect(ungrouped.getAttribute('aria-controls')).not.toBe(inTeam.getAttribute('aria-controls'));
    await fireEvent.click(inTeam);
    expect(inTeam.getAttribute('aria-expanded')).toBe('true');
    expect(ungrouped.getAttribute('aria-expanded')).toBe('false');
    expect(document.getElementById(inTeam.getAttribute('aria-controls'))).not.toBeNull();
  });

  it('holds no availability check for a folded service', async () => {
    pingService.mockResolvedValue({ reachable: true, checked_at: Date.now() });
    const screen = render(ServiceList, { props: { services } });
    await fireEvent.click(compactButton(screen));
    expect(screen.queryByTestId('url-health-badge-test-button-orders')).toBeNull();

    await fireEvent.click(screen.getByTestId('service-card-fold-button-orders'));
    await fireEvent.click(screen.getByTestId('url-health-badge-test-button-orders'));
    expect(pingService).toHaveBeenCalledTimes(1);
    expect(pingService).toHaveBeenCalledWith('orders', null);
  });

  it('finds a folded service by what its line does not show', async () => {
    const screen = render(ServiceList, { props: { services } });
    await fireEvent.click(compactButton(screen));
    const search = screen.getByTestId('service-list-search-input');
    search.value = 'http://orders';
    await fireEvent.input(search);
    expect(screen.getByTestId('service-card-fold-button-orders')).toBeInTheDocument();
    expect(screen.queryAllByTestId('service-card-fold-button-users')).toHaveLength(0);
  });
});
