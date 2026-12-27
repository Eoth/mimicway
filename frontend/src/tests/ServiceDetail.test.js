import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi } from 'vitest';
import ServiceDetail from '../lib/components/ServiceDetail.svelte';
import { getHits, updateService, deleteService, reorderRules, undoAutomaticObservation } from '../lib/api.js';
import { notifySpy } from './helpers/notify-spy.js';

vi.mock('../lib/api.js', () => ({
  getHits: vi.fn(() => Promise.reject(new Error('none'))),
  updateService: vi.fn(),
  deleteService: vi.fn(),
  reorderRules: vi.fn(),
  undoAutomaticObservation: vi.fn(),
  getObservationStatus: vi.fn(() => Promise.resolve([])),
  getRecording: vi.fn(() => Promise.resolve({ recording: false })),
}));

function svc(overrides = {}) {
  return {
    name: 'svc-a',
    group_name: null,
    listen_path: '/v1/*',
    real_target_url: 'http://backend:8080',
    is_mocked: true,
    rewrite_directory_urls: false,
    rules: [],
    ...overrides,
  };
}

describe('ServiceDetail - deletion', () => {
  it('reports success, not a null error, when the service turns null while its deletion is in flight', async () => {
    let resolveDelete;
    deleteService.mockReturnValue(
      new Promise((resolve) => {
        resolveDelete = resolve;
      }),
    );
    const onNotify = notifySpy();
    const onDelete = vi.fn();

    const { getByText, rerender } = render(ServiceDetail, {
      props: { service: svc(), onNotify, onDelete },
    });

    await fireEvent.click(getByText('Delete'));
    await fireEvent.click(getByText('Yes, delete'));

    // The parent may drop the service (the prop turns null) before the deletion resolves: the handler must have
    // read the name and the group before its `await`.
    await rerender({ service: null, onNotify, onDelete });

    resolveDelete();
    await waitFor(() => expect(onNotify.texts).toHaveBeenCalled());

    expect(onNotify.texts).toHaveBeenCalledWith(expect.stringContaining('svc-a'), 'success');
    expect(onNotify.texts).not.toHaveBeenCalledWith(expect.stringContaining('Cannot read'), 'error');
    expect(onDelete).toHaveBeenCalledWith('svc-a', null);
  });

  it('deletes through the group route when the service belongs to a group', async () => {
    deleteService.mockResolvedValue(null);
    const onNotify = notifySpy();
    const onDelete = vi.fn();

    const { getByText } = render(ServiceDetail, {
      props: { service: svc({ group_name: 'team-a' }), onNotify, onDelete },
    });

    await fireEvent.click(getByText('Delete'));
    await fireEvent.click(getByText('Yes, delete'));

    await waitFor(() => expect(deleteService).toHaveBeenCalledWith('svc-a', 'team-a'));
    expect(onDelete).toHaveBeenCalledWith('svc-a', 'team-a');
  });
});

describe('ServiceDetail - edit form', () => {
  it('passes `availableGroups` to the edit form, so its test URL holds the group code', async () => {
    const { getByText } = render(ServiceDetail, {
      props: {
        service: svc({ group_name: 'team-a' }),
        availableGroups: [{ name: 'team-a', code: 'ab3f9' }],
      },
    });

    await fireEvent.click(getByText('Edit the service'));

    await waitFor(() => expect(getByText(/\/ab3f9\/svc-a\/v1\/\*/)).toBeInTheDocument());
  });
});

describe('ServiceDetail - test URL', () => {
  it('shows the URL to call, with the code of the group the service belongs to', () => {
    const { getByText } = render(ServiceDetail, {
      props: { service: svc({ group_name: 'team-a' }), availableGroups: [{ name: 'team-a', code: 'ab3f9' }] },
    });
    expect(getByText(`${window.location.origin}/ab3f9/svc-a/v1/*`)).toBeInTheDocument();
  });

  it('shows the URL of an ungrouped service without any prefix', () => {
    const { getByText } = render(ServiceDetail, { props: { service: svc() } });
    expect(getByText(`${window.location.origin}/svc-a/v1/*`)).toBeInTheDocument();
  });
});

describe('ServiceDetail - what automatic mode created', () => {
  const mark = (name) => ({ observation: { name, group_name: null }, fingerprint: 'f' });

  it('offers the undo of its observation on a mocked service, from the marks of the configuration', async () => {
    undoAutomaticObservation.mockResolvedValue({
      services_removed: ['Orders'],
      rules_removed: 3,
      services_kept: [],
      rules_kept: 0,
    });
    const directory = svc({ name: 'directory', is_mocked: true });
    const orders = svc({ name: 'Orders', is_mocked: true, automatic: mark('directory') });
    const { getByText, findByText, queryByText } = render(ServiceDetail, {
      props: { service: directory, services: [directory, orders] },
    });
    expect(queryByText('Switch the whole chain to mock')).toBeNull();
    await fireEvent.click(await findByText('Undo automatic mode'));
    await fireEvent.click(getByText('Remove'));
    await waitFor(() => expect(undoAutomaticObservation).toHaveBeenCalledWith('directory', null));
    await findByText('Removed: 1 services (Orders), 3 rules.');
  });

  it('offers, on a service an observation created, the undo of that observation', async () => {
    undoAutomaticObservation.mockClear();
    undoAutomaticObservation.mockResolvedValue({
      services_removed: [],
      rules_removed: 0,
      services_kept: [],
      rules_kept: 0,
    });
    const orders = svc({ name: 'Orders', is_mocked: true, automatic: mark('lookup') });
    const { getByText, findByText } = render(ServiceDetail, { props: { service: orders, services: [orders] } });
    await findByText('Created by the automatic observation of lookup.');
    await fireEvent.click(getByText('Undo that observation'));
    await fireEvent.click(getByText('Remove'));
    await waitFor(() => expect(undoAutomaticObservation).toHaveBeenCalledWith('lookup', null));
  });

  it('shows nothing of automatic mode on a mocked service it never touched', () => {
    const plain = svc();
    const { queryByText } = render(ServiceDetail, { props: { service: plain, services: [plain] } });
    expect(queryByText('Undo automatic mode')).toBeNull();
  });
});

describe('ServiceDetail - requests counted', () => {
  const rule = (name) => ({
    name,
    method: 'GET',
    sub_path: '/a',
    action: 'mock',
    script: null,
    conditions: { all_of: [], any_of: [] },
    response: { status: 200, headers: [], body: [], chaos: null },
  });

  it('shows what each rule took, those that took nothing, and leads to the requests without a rule', async () => {
    getHits.mockResolvedValueOnce({ rules: { used: 2, dead: 0 }, unmatched: 1 });
    const onShowUnmatched = vi.fn();
    const service = svc({ group_name: 'g', rules: [rule('used'), rule('dead')] });
    const { findByTestId, getByTestId, getByText } = render(ServiceDetail, { props: { service, onShowUnmatched } });
    expect(await findByTestId('rule-list-hits-used')).toHaveTextContent('2 requests');
    expect(getByTestId('rule-list-hits-dead')).toHaveTextContent('No request yet');
    expect(getHits).toHaveBeenLastCalledWith('svc-a', 'g');
    getByText('1 request found no rule.');
    await fireEvent.click(getByTestId('rule-list-unmatched-button'));
    expect(onShowUnmatched).toHaveBeenCalled();
  });

  it('keeps the list of rules when the counts cannot be read', async () => {
    const { getByTestId, queryByTestId } = render(ServiceDetail, {
      props: { service: svc({ rules: [rule('used')] }) },
    });
    await waitFor(() => expect(getHits).toHaveBeenCalled());
    getByTestId('rule-list-item-used');
    expect(queryByTestId('rule-list-hits-used')).toBeNull();
  });

  it('opens the rule form filled from a draft, and saves it after the other rules', async () => {
    updateService.mockImplementation(async (name, group, service) => service);
    const service = svc({ rules: [rule('used')] });
    const ruleDraft = { name: 'GET /missed', method: 'GET', sub_path: '/missed' };
    const onRuleDraftTaken = vi.fn();
    const { container } = render(ServiceDetail, { props: { service, ruleDraft, onRuleDraftTaken } });
    expect(onRuleDraftTaken).toHaveBeenCalledOnce();
    await fireEvent.submit(container.querySelector('form'));
    await waitFor(() => expect(updateService).toHaveBeenCalled());
    const [, , saved] = updateService.mock.lastCall;
    expect(saved.rules.map((r) => [r.name, r.sub_path, r.response.status])).toEqual([
      ['used', '/a', 200],
      ['GET /missed', '/missed', 200],
    ]);
  });
});
