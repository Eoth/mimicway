import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import LinkedServicesCreator from '../lib/components/LinkedServicesCreator.svelte';
import { createService, observeService } from '../lib/api.js';

vi.mock('../lib/api.js');

const ORIGIN = 'http://soap.internal:8080';
const draft = (name, path = '') => ({ name, real_target_url: `${ORIGIN}${path}`, group_name: 'team' });
const BACKENDS = [
  {
    origin: ORIGIN,
    addresses: [],
    routes: [],
    served_by: [],
    draft: draft('soap'),
    address_drafts: [draft('Orders', '/ws/Orders'), draft('Stock', '/ws/Stock'), draft('Billing', '/ws/Billing')],
    more_addresses: false,
  },
  { origin: 'http://served.test', addresses: [], routes: [], served_by: [], draft: null, address_drafts: [] },
];

const proxy = (name, target) => ({
  name,
  listen_path: '',
  real_target_url: target,
  is_mocked: false,
  group_name: 'team',
  wsdl_mode: 'auto',
  rules: [],
});

beforeEach(() => {
  vi.clearAllMocks();
  createService.mockImplementation(async (s) => ({ ...s }));
  observeService.mockResolvedValue(undefined);
});

function open(props = {}) {
  const onCreated = vi.fn();
  const view = render(LinkedServicesCreator, {
    props: { serviceName: 'dir', backends: BACKENDS, onCreated, ...props },
  });
  return { ...view, onCreated };
}

describe('LinkedServicesCreator', () => {
  it('offers nothing when every backend is served already', () => {
    const { queryByTestId } = open({ backends: [BACKENDS[1]] });
    expect(queryByTestId('observation-create-all-toggle-dir')).not.toBeInTheDocument();
  });

  it('creates one observed proxy service per address, each sent like the service form', async () => {
    const { getByTestId, onCreated } = open();
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    expect(getByTestId('observation-create-all-submit-dir')).toHaveTextContent('Create 3 services');
    await fireEvent.click(getByTestId('observation-create-all-submit-dir'));

    await waitFor(() => expect(onCreated).toHaveBeenCalledTimes(1));
    expect(createService.mock.calls.map(([s]) => s)).toEqual([
      proxy('Orders', `${ORIGIN}/ws/Orders`),
      proxy('Stock', `${ORIGIN}/ws/Stock`),
      proxy('Billing', `${ORIGIN}/ws/Billing`),
    ]);
    expect(observeService.mock.calls).toEqual([
      ['Orders', 'team'],
      ['Stock', 'team'],
      ['Billing', 'team'],
    ]);
    expect(onCreated.mock.calls[0][0].map((s) => s.name)).toEqual(['Orders', 'Stock', 'Billing']);
    expect(getByTestId('observation-create-all-summary-dir')).toHaveTextContent('3 services created.');
  });

  it('a line the server refuses says why and stops none of the others', async () => {
    createService.mockImplementation(async (s) => {
      if (s.name === 'Stock') throw new Error('The target is outside PROXY_ALLOWED_TARGETS.');
      return { ...s };
    });
    const { getByTestId, onCreated } = open();
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    await fireEvent.click(getByTestId('observation-create-all-submit-dir'));

    await waitFor(() => expect(onCreated).toHaveBeenCalledTimes(1));
    expect(onCreated.mock.calls[0][0].map((s) => s.name)).toEqual(['Orders', 'Billing']);
    expect(getByTestId('observation-create-all-result-dir-0-a-1')).toHaveTextContent(
      'The target is outside PROXY_ALLOWED_TARGETS.',
    );
    expect(getByTestId('observation-create-all-result-dir-0-a-0')).toHaveTextContent('Created and observed.');
    expect(getByTestId('observation-create-all-summary-dir')).toHaveTextContent('2 services created. 1 line refused.');

    // Only the refused line is left to send again, once corrected.
    expect(getByTestId('observation-create-all-name-dir-0-a-0')).toBeDisabled();
    expect(getByTestId('observation-create-all-submit-dir')).toHaveTextContent('Create 1 service');
  });

  it('refuses in the browser what the form refuses, and two lines of one name, without asking the server', async () => {
    const { getByTestId } = open();
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    const name = (key) => getByTestId(`observation-create-all-name-dir-${key}`);
    name('0-a-0').value = 'api';
    await fireEvent.input(name('0-a-0'));
    name('0-a-2').value = 'Stock';
    await fireEvent.input(name('0-a-2'));
    await fireEvent.click(getByTestId('observation-create-all-submit-dir'));

    await waitFor(() => expect(createService).toHaveBeenCalledTimes(1));
    expect(createService.mock.calls[0][0].name).toBe('Stock');
    expect(getByTestId('observation-create-all-result-dir-0-a-0')).toHaveTextContent('reserved');
    expect(getByTestId('observation-create-all-result-dir-0-a-2')).toHaveTextContent(
      'Another line already has this name.',
    );
  });

  it('one service for the origin instead, and no observation when the box is cleared', async () => {
    const { getByTestId, queryByTestId, onCreated } = open();
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    const mode = getByTestId('observation-create-all-mode-dir-0');
    mode.value = 'origin';
    await fireEvent.change(mode);
    expect(queryByTestId('observation-create-all-line-dir-0-a-0')).not.toBeInTheDocument();
    await fireEvent.click(getByTestId('observation-create-all-observe-dir'));
    await fireEvent.click(getByTestId('observation-create-all-submit-dir'));

    await waitFor(() => expect(onCreated).toHaveBeenCalledTimes(1));
    expect(createService.mock.calls.map(([s]) => s)).toEqual([proxy('soap', ORIGIN)]);
    expect(observeService).not.toHaveBeenCalled();
  });

  it('stays open with its results once nothing is left to offer', async () => {
    const { getByTestId, onCreated, rerender } = open();
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    await fireEvent.click(getByTestId('observation-create-all-submit-dir'));
    await waitFor(() => expect(onCreated).toHaveBeenCalledTimes(1));
    // The suggestions read again: every backend is served now.
    await rerender({ backends: [BACKENDS[1]] });
    expect(getByTestId('observation-create-all-summary-dir')).toHaveTextContent('3 services created.');
    expect(getByTestId('observation-create-all-result-dir-0-a-2')).toHaveTextContent('Created and observed.');
  });

  it('takes the lines again when the backends were read again and nothing was sent', async () => {
    const { getByTestId, queryByTestId, rerender } = open();
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    // Meanwhile a service in front of Stock was created elsewhere: the backends no longer offer it.
    const [soap, served] = BACKENDS;
    await rerender({
      backends: [{ ...soap, address_drafts: [soap.address_drafts[0], soap.address_drafts[2]] }, served],
    });
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    expect(getByTestId('observation-create-all-name-dir-0-a-1')).toHaveValue('Billing');
    expect(queryByTestId('observation-create-all-name-dir-0-a-2')).not.toBeInTheDocument();
    expect(getByTestId('observation-create-all-submit-dir')).toHaveTextContent('Create 2 services');
  });

  it('a refused line is said on its fields, each named by its line', async () => {
    createService.mockImplementation(async (s) => {
      if (s.name === 'Stock') throw new Error('A service named "Stock" already exists in this group.');
      return { ...s };
    });
    const { getByTestId, onCreated } = open();
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    expect(getByTestId('observation-create-all-name-dir-0-a-1')).toHaveAccessibleDescription(
      `In front of ${ORIGIN}/ws/Stock`,
    );
    await fireEvent.click(getByTestId('observation-create-all-submit-dir'));
    await waitFor(() => expect(onCreated).toHaveBeenCalledTimes(1));
    const name = getByTestId('observation-create-all-name-dir-0-a-1');
    expect(name).toHaveAttribute('aria-invalid', 'true');
    expect(name).toHaveAccessibleDescription(
      `In front of ${ORIGIN}/ws/Stock A service named "Stock" already exists in this group.`,
    );
    expect(getByTestId('observation-create-all-name-dir-0-a-0')).not.toHaveAttribute('aria-invalid');
  });

  it('the choice of services and the observation are frozen while lines are created', async () => {
    let release;
    createService.mockImplementation((s) => new Promise((resolve) => (release = () => resolve({ ...s }))));
    const { getByTestId } = open();
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    await fireEvent.click(getByTestId('observation-create-all-submit-dir'));
    expect(getByTestId('observation-create-all-mode-dir-0')).toBeDisabled();
    expect(getByTestId('observation-create-all-observe-dir')).toBeDisabled();
    release();
  });

  it('an unchecked line is not created', async () => {
    const { getByTestId, onCreated } = open();
    await fireEvent.click(getByTestId('observation-create-all-toggle-dir'));
    await fireEvent.click(getByTestId('observation-create-all-select-dir-0-a-1'));
    await fireEvent.click(getByTestId('observation-create-all-submit-dir'));
    await waitFor(() => expect(onCreated).toHaveBeenCalledTimes(1));
    expect(createService.mock.calls.map(([s]) => s.name)).toEqual(['Orders', 'Billing']);
  });
});
