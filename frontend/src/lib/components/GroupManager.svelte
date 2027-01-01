<script>
  import {
    getGroups,
    createGroup,
    updateGroup,
    deleteGroup,
    updateGroupMembers,
    updateGroupSituations,
    updateGroupTables,
    updateService,
  } from '../api.js';
  import { exportAs, partOf } from '../export-file.js';
  import { internalRoutePrefix } from '../service-name.js';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import RemovableList from './RemovableList.svelte';
  import FormField from './FormField.svelte';
  import TableFields from './TableFields.svelte';
  import { fromFields, inReach, toFields } from '../tables.js';
  import { t, tCount, say, textOf, reasonOf } from '../i18n.svelte.js';

  let {
    services = [],
    authEnabled = false,
    onNotify = () => {},
    onBack = () => {},
    onServiceUpdate = () => {},
    onGroupsChange = () => {},
  } = $props();

  let groups = $state([]);
  let loading = $state(true);
  let showForm = $state(false);
  let newGroupName = $state('');
  let editingGroup = $state(null);
  let newMember = $state('');
  let newAdmin = $state('');
  let formError = $state('');
  let groupPendingDelete = $state(null);
  // The tables of the group being edited, and why they were refused.
  let tableFields = $state([]);
  let tablesError = $state('');
  // What was written in the groups closed since and not saved, found again when they open.
  const closed = new Map();
  // The tables and the situations as they were when the group was opened, or saved last.
  let saved = {};
  const textsOf = ({ tableFields, situationFields }) => ({
    tables: tableFields && JSON.stringify(fromFields(tableFields)),
    situations: situationFields && JSON.stringify(situationFields),
  });
  const written = () => textsOf({ tableFields, situationFields });
  let situationFields = $state(null);
  let situationsOpen = $state(false);

  let servicesOfGroup = $derived((groupName) => services.filter((s) => s.group_name === groupName));
  let ungroupedServices = $derived(services.filter((s) => !s.group_name));

  function setGroups(newGroups) {
    groups = newGroups;
    onGroupsChange(newGroups);
  }

  async function loadGroups() {
    try {
      const loaded = await getGroups();
      setGroups(loaded);
    } catch (e) {
      onNotify(say('Error while loading the groups: {0}', reasonOf(e)), 'error');
    } finally {
      loading = false;
    }
  }

  async function handleCreateGroup(e) {
    e.preventDefault();
    formError = '';
    const name = newGroupName.trim();
    if (!name) {
      formError = say('The group name is required.');
      return;
    }

    try {
      const created = await createGroup({ name, code: '', admins: [], members: [] });
      setGroups([...groups, created]);
      newGroupName = '';
      showForm = false;
      onNotify(say('Group "{0}" created', name), 'success');
    } catch (e) {
      formError = reasonOf(e);
    }
  }

  async function handleDeleteGroup(name) {
    groupPendingDelete = null;
    try {
      await deleteGroup(name);
      setGroups(groups.filter((g) => g.name !== name));
      closed.delete(name);
      if (editingGroup === name) editingGroup = null;
      for (const svc of services.filter((s) => s.group_name === name)) {
        onServiceUpdate({ ...svc, group_name: null }, svc.group_name);
      }
      onNotify(say('Group "{0}" deleted, its services are now ungrouped', name), 'success');
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    }
  }

  // A group saved before its code was checked may hold one that starts like a route of Mimicway (`/api…`): no call
  // reaches its services. An empty code makes the server draw a new one, which never starts so.
  async function drawNewCode(group) {
    try {
      const updated = await updateGroup(group.name, { name: group.name, code: '' });
      setGroups(groups.map((g) => (g.name === group.name ? updated : g)));
      onNotify(say('The group "{0}" is now reached at /{1}', updated.name, updated.code), 'success');
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    }
  }

  function startEdit(name) {
    if (editingGroup) {
      const now = written();
      const changed = (part) => now[part] !== saved[part];
      closed.set(editingGroup, {
        tableFields: changed('tables') ? tableFields : null,
        situationFields: changed('situations') ? situationFields : null,
      });
    }
    editingGroup = editingGroup === name ? null : name;
    newMember = '';
    newAdmin = '';
    const group = groups.find((g) => g.name === name);
    tableFields = closed.get(name)?.tableFields ?? toFields(group?.tables);
    situationFields = closed.get(name)?.situationFields ?? null;
    situationsOpen = !!(situationFields ?? group?.situations)?.length;
    saved = {
      tables: JSON.stringify(fromFields(toFields(group?.tables))),
      // Read with their form, or what was not saved.
      situations: null,
    };
    tablesError = '';
  }

  // `text`: what was sent. More may be written since, in this group or in another one, which is not saved.
  function nowSaved(name, part, text) {
    if (editingGroup === name) saved[part] = text;
    const draft = closed.get(name);
    if (draft && textsOf(draft)[part] === text) draft[part === 'tables' ? 'tableFields' : 'situationFields'] = null;
  }

  async function saveSituations(name, situations) {
    const sent = written().situations;
    const updated = await updateGroupSituations(name, situations);
    nowSaved(name, 'situations', sent);
    setGroups(groups.map((g) => (g.name === name ? updated : g)));
    onNotify(say('The situations of the group "{0}" are saved', name), 'success');
  }

  async function saveTables(e, group) {
    e.preventDefault();
    const { tables, wrong } = fromFields(tableFields);
    if (!tables) {
      tablesError = say('The table {0} needs a first line that names its columns, and quotes that are closed.', wrong);
      return;
    }
    tablesError = '';
    try {
      const updated = await updateGroupTables(group.name, tables);
      nowSaved(group.name, 'tables', JSON.stringify({ tables }));
      setGroups(groups.map((g) => (g.name === group.name ? updated : g)));
      onNotify(say('The tables of the group "{0}" are saved', group.name), 'success');
    } catch (error) {
      tablesError = reasonOf(error);
    }
  }

  // Both take the service itself, never its name: names are unique within a group only, and a lookup by name acted
  // on the first namesake found, which could belong to another group.
  async function assignServiceToGroup(svc, groupName) {
    try {
      const updated = await updateService(svc.name, svc.group_name, { ...svc, group_name: groupName || null });
      onServiceUpdate(updated, svc.group_name);
      onNotify(say('Service "{0}" added to the group "{1}"', svc.name, groupName), 'success');
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    }
  }

  async function removeServiceFromGroup(svc) {
    try {
      const payload = { ...svc };
      delete payload.group_name;
      const updated = await updateService(svc.name, svc.group_name, payload);
      onServiceUpdate(updated, svc.group_name);
      onNotify(say('Service "{0}" removed from the group', svc.name), 'success');
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    }
  }

  async function addMember(groupName) {
    const username = newMember.trim();
    if (!username) return;
    const group = groups.find((g) => g.name === groupName);
    if (!group) return;
    if (group.members.includes(username) || group.admins.includes(username)) {
      onNotify(say('"{0}" is already in the group', username), 'error');
      return;
    }
    try {
      const updated = await updateGroupMembers(groupName, {
        admins: group.admins,
        members: [...group.members, username],
      });
      setGroups(groups.map((g) => (g.name === groupName ? updated : g)));
      newMember = '';
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    }
  }

  async function addAdmin(groupName) {
    const username = newAdmin.trim();
    if (!username) return;
    const group = groups.find((g) => g.name === groupName);
    if (!group) return;
    if (group.admins.includes(username)) {
      onNotify(say('"{0}" is already an admin', username), 'error');
      return;
    }
    try {
      const members = group.members.filter((m) => m !== username);
      const updated = await updateGroupMembers(groupName, {
        admins: [...group.admins, username],
        members,
      });
      setGroups(groups.map((g) => (g.name === groupName ? updated : g)));
      newAdmin = '';
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    }
  }

  async function removePerson(groupName, username, role) {
    const group = groups.find((g) => g.name === groupName);
    if (!group) return;
    try {
      const admins = role === 'admin' ? group.admins.filter((a) => a !== username) : group.admins;
      const members = role === 'member' ? group.members.filter((m) => m !== username) : group.members;
      const updated = await updateGroupMembers(groupName, { admins, members });
      setGroups(groups.map((g) => (g.name === groupName ? updated : g)));
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    }
  }

  $effect(() => {
    loadGroups();
  });
</script>

<div class="group-manager">
  <div class="list-header">
    <h2>{t('Service groups')}</h2>
    <div class="header-actions">
      <button
        type="button"
        class="btn btn-sm {showForm ? 'btn-secondary' : 'btn-primary'}"
        onclick={() => {
          showForm = !showForm;
          formError = '';
        }}
        data-testid="group-manager-new-group-button"
      >
        {showForm ? t('Cancel') : t('+ New group')}
      </button>
      <button type="button" class="btn btn-outline btn-sm" onclick={onBack} data-testid="group-manager-back-button">
        {t('Back')}
      </button>
    </div>
  </div>

  {#if showForm}
    <form class="group-create-form" onsubmit={handleCreateGroup} data-testid="group-manager-create-form">
      <FormField
        id="new-group-name"
        label={t('Group name')}
        required
        error={textOf(formError)}
        hint={t('A 5-character URL code is generated from the name.')}
      >
        {#snippet children({ id, describedBy, invalid })}
          <input
            type="text"
            {id}
            aria-describedby={describedBy}
            aria-invalid={invalid}
            bind:value={newGroupName}
            placeholder={t('e.g. Internal APIs')}
            required
            data-testid="group-manager-name-input"
          />
        {/snippet}
      </FormField>
      <div class="create-actions">
        <button type="submit" class="btn btn-primary btn-sm" data-testid="group-manager-create-submit-button">
          {t('Create')}
        </button>
      </div>
    </form>
  {/if}

  {#if loading}
    <p class="loading-text">{t('Loading the groups...')}</p>
  {:else if groups.length === 0}
    <p class="empty-text">{t('No group. Create one to organize your services by domain.')}</p>
  {:else}
    <div class="group-list">
      {#each groups as group}
        {const groupServices = $derived(servicesOfGroup(group.name))}
        {const internalPrefix = $derived(internalRoutePrefix(group.code))}
        <div class="group-card" data-testid="group-manager-card-{group.name}">
          <div class="group-header-row">
            <h3>{group.name}</h3>
            <span class="group-code-badge">/{group.code}</span>
            <span class="group-count">{tCount(groupServices.length, '{0} service', '{0} services')}</span>
            <div class="group-actions">
              <button
                type="button"
                class="btn btn-outline btn-sm"
                onclick={() => startEdit(group.name)}
                data-testid="group-manager-manage-button-{group.name}"
              >
                {editingGroup === group.name ? t('Close') : t('Manage')}
              </button>
              <button
                type="button"
                class="btn btn-outline btn-sm"
                onclick={() => exportAs(partOf(groupServices, group), group.name, onNotify)}
                title={t('Download the services of this group and their rules, to import them into another instance')}
                data-testid="group-manager-export-button-{group.name}"
              >
                {t('Export')}
              </button>
              <button
                type="button"
                class="btn btn-danger-outline btn-sm"
                onclick={() => (groupPendingDelete = group.name)}
                data-testid="group-manager-delete-button-{group.name}"
              >
                {t('Delete')}
              </button>
            </div>
          </div>

          {#if internalPrefix}
            <div class="callout callout-warning" role="alert" data-testid="group-manager-unreachable-{group.name}">
              <p>
                {t(
                  '⚠ No call reaches the services of this group: their addresses start with /{0}, and Mimicway keeps the addresses that start with {1} for itself. They answer again once the group has another code.',
                  group.code,
                  internalPrefix.replace(/\/$/, ''),
                )}
              </p>
              <div class="callout-actions">
                <button
                  type="button"
                  class="btn btn-sm btn-primary"
                  onclick={() => drawNewCode(group)}
                  data-testid="group-manager-new-code-button-{group.name}"
                >
                  {t('Give it a new code')}
                </button>
              </div>
            </div>
          {/if}

          {#if groupServices.length > 0}
            <ul class="service-chips">
              {#each groupServices as svc}
                <li>
                  <span class="service-chip">
                    {svc.name}
                    <button
                      type="button"
                      class="chip-remove"
                      onclick={() => removeServiceFromGroup(svc)}
                      title={t('Remove from the group')}
                      aria-label={t('Remove {0} from the group', svc.name)}
                      data-testid="group-manager-remove-service-button-{group.name}-{svc.name}"
                    >
                      x
                    </button>
                  </span>
                </li>
              {/each}
            </ul>
          {:else}
            <p class="empty-hint">{t('No service in this group. Use the menu below to add some.')}</p>
          {/if}

          {#if editingGroup === group.name}
            <div class="group-edit">
              <form
                onsubmit={(e) => saveTables(e, group)}
                aria-label={t('Tables of the group {0}', group.name)}
                data-testid="group-manager-tables-form"
              >
                {#if tablesError}
                  <div class="form-error" role="alert">{textOf(tablesError)}</div>
                {/if}
                <TableFields
                  bind:fields={tableFields}
                  readers={groupServices.map((s) => ({
                    rules: s.rules,
                    starts: (s.collections ?? []).map((c) => c.table).filter(Boolean),
                    reach: (tables) => inReach(s.tables, tables),
                  }))}
                />
                <p class="section-help">
                  {t(
                    'The rules of all the services of the group read them. A service may have its own under the same name.',
                  )}
                </p>
                <button type="submit" class="btn btn-primary btn-sm" data-testid="group-manager-tables-save">
                  {t('Save the tables')}
                </button>
              </form>
              <details class="section" bind:open={situationsOpen} data-testid="group-manager-situations">
                <summary>{t('Situations (optional)')}</summary>
                <p class="section-help">
                  {t(
                    'A situation, such as "the bank is down", gathers scenarios of the rules of several services. It is turned on from the home screen.',
                  )}
                </p>
                {#if situationsOpen || situationFields}
                  {#await import('./SituationFields.svelte') then { default: SituationFields }}
                    <SituationFields
                      {group}
                      services={groupServices}
                      bind:fields={situationFields}
                      onRead={() => (saved.situations = written().situations)}
                      onSave={(situations) => saveSituations(group.name, situations)}
                    />
                  {/await}
                {/if}
              </details>
              <div class="edit-section">
                <h4>{t('Add a service')}</h4>
                {#if ungroupedServices.length === 0}
                  <p class="empty-hint">{t('Every service is already in a group.')}</p>
                {:else}
                  <div class="service-assign-list">
                    {#each ungroupedServices as svc}
                      <button
                        type="button"
                        class="btn btn-outline btn-sm"
                        onclick={() => assignServiceToGroup(svc, group.name)}
                        data-testid="group-manager-assign-service-button-{group.name}-{svc.name}"
                      >
                        + {svc.name}
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>

              {#if authEnabled}
                <div class="edit-section">
                  <h4>{t('Administrators')}</h4>
                  <RemovableList
                    items={group.admins}
                    onRemove={(admin) => removePerson(group.name, admin, 'admin')}
                    emptyText={t('No administrator')}
                  />
                  <div class="inline-form">
                    <input
                      type="text"
                      bind:value={newAdmin}
                      placeholder={t('Add an admin')}
                      data-testid="group-manager-new-admin-input-{group.name}"
                    />
                    <button
                      type="button"
                      class="btn btn-outline btn-sm"
                      onclick={() => addAdmin(group.name)}
                      data-testid="group-manager-add-admin-button-{group.name}"
                    >
                      +
                    </button>
                  </div>
                </div>

                <div class="edit-section">
                  <h4>{t('Members')}</h4>
                  <RemovableList
                    items={group.members}
                    onRemove={(member) => removePerson(group.name, member, 'member')}
                    emptyText={t('No member')}
                  />
                  <div class="inline-form">
                    <input
                      type="text"
                      bind:value={newMember}
                      placeholder={t('Add a member')}
                      data-testid="group-manager-new-member-input-{group.name}"
                    />
                    <button
                      type="button"
                      class="btn btn-outline btn-sm"
                      onclick={() => addMember(group.name)}
                      data-testid="group-manager-add-member-button-{group.name}"
                    >
                      +
                    </button>
                  </div>
                </div>
              {/if}
            </div>
          {/if}
        </div>
      {/each}
    </div>
  {/if}

  <ConfirmDialog
    open={groupPendingDelete !== null}
    title={t('Delete the group')}
    message={groupPendingDelete
      ? t('Delete the group "{0}"? Its services will no longer belong to any group.', groupPendingDelete)
      : ''}
    confirmLabel={t('Yes, delete')}
    onConfirm={() => handleDeleteGroup(groupPendingDelete)}
    onCancel={() => (groupPendingDelete = null)}
  />
</div>

<style>
  summary {
    cursor: pointer;
    font-weight: var(--weight-strong);
  }
  .group-manager {
    max-width: 60rem;
  }
  .list-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: var(--space-4);
  }
  .list-header h2 {
    margin: 0;
  }
  .header-actions {
    display: flex;
    gap: var(--space-2);
  }

  .group-create-form {
    margin-bottom: var(--space-4);
    max-width: 24rem;
  }
  .create-actions {
    display: flex;
    gap: var(--space-3);
  }
  .inline-form {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
  .inline-form input {
    flex: 1;
    padding: var(--space-1-5) var(--space-3);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-m);
    background: var(--color-bg);
    color: var(--color-text);
  }

  .group-list {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .group-card {
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    padding: var(--space-4) var(--space-5);
  }

  .group-header-row {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    flex-wrap: wrap;
  }
  .group-header-row h3 {
    margin: 0;
    font-size: var(--text-l);
  }
  .group-code-badge {
    font-family: var(--font-code);
    font-size: var(--text-s);
    font-weight: var(--weight-heavy);
    color: var(--color-primary);
    background: var(--color-selected);
    padding: var(--space-0-5) var(--space-1-5);
    border-radius: var(--radius-s);
  }
  .group-count {
    color: var(--color-text-muted);
    font-size: var(--text-s);
  }
  .group-actions {
    margin-left: auto;
    display: flex;
    gap: var(--space-1-5);
  }

  .service-chips {
    list-style: none;
    padding: 0;
    margin: var(--space-3) 0 0;
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1-5);
  }
  .service-chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1-5);
    padding: var(--space-1) var(--space-3);
    border-radius: var(--radius-pill);
    background: var(--color-selected);
    color: var(--color-primary);
    font-size: var(--text-s);
    font-weight: var(--weight-strong);
  }
  .chip-remove {
    background: none;
    border: none;
    color: inherit;
    cursor: pointer;
    font-weight: var(--weight-heavy);
    font-size: var(--text-xs);
    padding: 0;
    opacity: 0.7;
  }
  .chip-remove:hover {
    opacity: 1;
  }

  .empty-hint {
    color: var(--color-text-muted);
    font-size: var(--text-s);
    margin: var(--space-2) 0;
    font-style: italic;
  }

  .group-edit {
    margin-top: var(--space-4);
    padding-top: var(--space-4);
    border-top: var(--line-thin) solid var(--color-border);
    display: flex;
    gap: var(--space-8);
    flex-wrap: wrap;
  }
  .edit-section {
    flex: 1;
    min-width: 14rem;
  }
  .edit-section h4 {
    margin: 0 0 var(--space-2);
    font-size: var(--text-m);
    color: var(--color-text-muted);
  }

  .service-assign-list {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1-5);
  }

  .loading-text,
  .empty-text {
    color: var(--color-text-muted);
    font-size: var(--text-m);
    text-align: center;
    padding: var(--space-4);
  }
</style>
