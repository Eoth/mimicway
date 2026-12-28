import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import GroupManager from '../lib/components/GroupManager.svelte';
import { getGroups, createGroup, updateGroup, updateGroupTables, updateService } from '../lib/api.js';
import { notifySpy } from './helpers/notify-spy.js';

vi.mock('../lib/api.js', () => ({
  getGroups: vi.fn(),
  createGroup: vi.fn(),
  updateGroup: vi.fn(),
  deleteGroup: vi.fn(),
  updateGroupMembers: vi.fn(),
  updateGroupTables: vi.fn(),
  updateService: vi.fn(),
}));

describe('GroupManager - creation form', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    getGroups.mockResolvedValue([]);
  });

  it('shows a name field only, with no field for the code', async () => {
    const { getByText, container } = render(GroupManager);
    await waitFor(() =>
      expect(getByText('No group. Create one to organize your services by domain.')).toBeInTheDocument(),
    );

    await fireEvent.click(getByText('+ New group'));

    const form = container.querySelector('.group-create-form');
    expect(form).toBeInTheDocument();
    const inputs = form.querySelectorAll('input');
    expect(inputs.length).toBe(1);
    expect(inputs[0].id).toBe('new-group-name');
  });

  it('creates a group from its name alone, sending an empty code for the server to generate', async () => {
    createGroup.mockResolvedValue({ name: 'Internal APIs', code: 'ab3f9', admins: [], members: [] });
    const onNotify = notifySpy();
    const { getByText, container } = render(GroupManager, { props: { onNotify } });
    await waitFor(() =>
      expect(getByText('No group. Create one to organize your services by domain.')).toBeInTheDocument(),
    );

    await fireEvent.click(getByText('+ New group'));
    const nameInput = container.querySelector('#new-group-name');
    nameInput.value = 'Internal APIs';
    await fireEvent.input(nameInput);
    await fireEvent.submit(container.querySelector('form'));

    await waitFor(() =>
      expect(createGroup).toHaveBeenCalledWith({
        name: 'Internal APIs',
        code: '',
        admins: [],
        members: [],
      }),
    );
    expect(onNotify.texts).toHaveBeenCalledWith('Group "Internal APIs" created', 'success');
  });

  it('sends a name with accents and spaces as typed', async () => {
    createGroup.mockResolvedValue({ name: 'Équipe Café', code: 'k2m81', admins: [], members: [] });
    const { getByText, container } = render(GroupManager);
    await waitFor(() =>
      expect(getByText('No group. Create one to organize your services by domain.')).toBeInTheDocument(),
    );

    await fireEvent.click(getByText('+ New group'));
    const nameInput = container.querySelector('#new-group-name');
    nameInput.value = 'Équipe Café';
    await fireEvent.input(nameInput);
    await fireEvent.submit(container.querySelector('form'));

    await waitFor(() =>
      expect(createGroup).toHaveBeenCalledWith({
        name: 'Équipe Café',
        code: '',
        admins: [],
        members: [],
      }),
    );
  });

  it('shows the server error, such as a name already taken, on the name field', async () => {
    createGroup.mockRejectedValue(new Error('A group named "Ops" already exists.'));
    const { getByText, container } = render(GroupManager);
    await waitFor(() =>
      expect(getByText('No group. Create one to organize your services by domain.')).toBeInTheDocument(),
    );

    await fireEvent.click(getByText('+ New group'));
    const nameInput = container.querySelector('#new-group-name');
    nameInput.value = 'Ops';
    await fireEvent.input(nameInput);
    await fireEvent.submit(container.querySelector('form'));

    await waitFor(() => expect(getByText('A group named "Ops" already exists.')).toBeInTheDocument());
    expect(nameInput.getAttribute('aria-invalid')).toBe('true');
  });

  it('refuses an empty name without calling the API', async () => {
    const { getByText, container } = render(GroupManager);
    await waitFor(() =>
      expect(getByText('No group. Create one to organize your services by domain.')).toBeInTheDocument(),
    );

    await fireEvent.click(getByText('+ New group'));
    await fireEvent.submit(container.querySelector('form'));

    await waitFor(() => expect(getByText('The group name is required.')).toBeInTheDocument());
    expect(createGroup).not.toHaveBeenCalled();
  });
});

describe('GroupManager - services with the same name in different groups', () => {
  const service = (name, group_name) => ({ name, group_name, rules: [] });
  const services = [service('users', 'team-a'), service('users', 'team-b'), service('users', null)];

  beforeEach(() => {
    vi.clearAllMocks();
    getGroups.mockResolvedValue([
      { name: 'team-a', code: 'tmaaa', admins: [], members: [] },
      { name: 'team-b', code: 'tmbbb', admins: [], members: [] },
    ]);
    updateService.mockImplementation((_name, _group, payload) => Promise.resolve(payload));
  });

  it('removes from a group the service of that group, not a namesake of another group', async () => {
    const { findByTestId } = render(GroupManager, { props: { services } });
    await fireEvent.click(await findByTestId('group-manager-remove-service-button-team-b-users'));

    await waitFor(() => expect(updateService).toHaveBeenCalledTimes(1));
    const [name, group, payload] = updateService.mock.calls[0];
    expect([name, group]).toEqual(['users', 'team-b']);
    expect(payload.group_name ?? null).toBeNull();
  });

  it('adds to a group the ungrouped service clicked, not a namesake that has a group', async () => {
    const { findByTestId } = render(GroupManager, { props: { services } });
    await fireEvent.click(await findByTestId('group-manager-manage-button-team-b'));
    await fireEvent.click(await findByTestId('group-manager-assign-service-button-team-b-users'));

    await waitFor(() => expect(updateService).toHaveBeenCalledTimes(1));
    const [name, group, payload] = updateService.mock.calls[0];
    expect([name, group]).toEqual(['users', null]);
    expect(payload.group_name).toBe('team-b');
  });
});

describe('GroupManager - a group whose code is a route of Mimicway', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    getGroups.mockResolvedValue([
      { name: 'legacy', code: 'apizz', admins: ['alice'], members: [] },
      { name: 'team-a', code: 'tmaaa', admins: [], members: [] },
    ]);
  });

  it('says that no call reaches its services, and the others say nothing', async () => {
    const { findByTestId, queryByTestId } = render(GroupManager);
    const warning = await findByTestId('group-manager-unreachable-legacy');
    expect(warning).toHaveAttribute('role', 'alert');
    expect(warning.textContent).toContain('/apizz');
    expect(warning.textContent).toContain('/api ');
    expect(queryByTestId('group-manager-unreachable-team-a')).toBeNull();
  });

  it('asks the server for a new code, then stops warning', async () => {
    updateGroup.mockResolvedValue({ name: 'legacy', code: 'k2m81', admins: ['alice'], members: [] });
    const onNotify = notifySpy();
    const onGroupsChange = vi.fn();
    const { findByTestId, queryByTestId, getByText } = render(GroupManager, { props: { onNotify, onGroupsChange } });
    await fireEvent.click(await findByTestId('group-manager-new-code-button-legacy'));

    await waitFor(() => expect(queryByTestId('group-manager-unreachable-legacy')).toBeNull());
    expect(updateGroup).toHaveBeenCalledWith('legacy', { name: 'legacy', code: '', admins: ['alice'], members: [] });
    expect(getByText('/k2m81')).toBeInTheDocument();
    expect(onNotify.texts).toHaveBeenCalledWith('The group "legacy" is now reached at /k2m81', 'success');
    expect(onGroupsChange).toHaveBeenLastCalledWith([
      { name: 'legacy', code: 'k2m81', admins: ['alice'], members: [] },
      { name: 'team-a', code: 'tmaaa', admins: [], members: [] },
    ]);
  });
});

describe('GroupManager - tables', () => {
  it('saves the tables of a group alone, and names the rules that would miss one', async () => {
    const tables = [{ name: 'customers', columns: ['id'], rows: [['1']] }];
    const group = { name: 'Shops', code: 'shops', admins: ['ada'], members: ['bob'], tables };
    getGroups.mockResolvedValue([group]);
    updateGroupTables.mockImplementation(async (_, tables) => ({ ...group, tables }));
    const on = (table) => ({
      name: `on ${table}`,
      conditions: { all_of: [{ operator: { type: 'InTable', value: { table, column: 'id' } } }] },
    });
    const services = [
      {
        name: 'a',
        group_name: 'Shops',
        rules: [on('customers'), on('own')],
        collections: [{ path: '/c/{id}', table: 'customers' }],
        tables: [{ ...tables[0], name: 'own' }],
      },
    ];
    const view = render(GroupManager, { props: { services } });
    await fireEvent.click(await view.findByTestId('group-manager-manage-button-Shops'));
    const name = await view.findByTestId('service-form-table-name-0');
    const missing = view.getByTestId('service-form-tables-missing');
    expect(missing.textContent.trim()).toBe('');
    await fireEvent.input(name, { target: { value: 'clients' } });
    expect(missing.textContent).toContain('"on customers"');
    expect(missing.textContent).not.toContain('"on own"');
    expect(missing.textContent).toContain('A collection starts from the table "customers"');
    // Closed before it is saved, then opened again.
    for (let i = 0; i < 2; i += 1) await fireEvent.click(view.getByTestId('group-manager-manage-button-Shops'));
    expect(await view.findByTestId('service-form-table-name-0')).toHaveValue('clients');
    await fireEvent.submit(view.getByTestId('group-manager-tables-form'));
    await waitFor(() => expect(updateGroupTables).toHaveBeenCalledWith('Shops', [{ ...tables[0], name: 'clients' }]));
  });
});
