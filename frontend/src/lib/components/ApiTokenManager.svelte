<script>
  // The API tokens (src/auth/tokens.rs): created, listed, revoked. For super-admins signed in, on a server with
  // authentication. The secret of a new one is shown here once, and kept nowhere: leaving the screen loses it.
  import { getTokens, createToken, revokeToken } from '../api.js';
  import { formatDateTime } from '../format-date.js';
  import { t, say, textOf, reasonOf, intlLocale } from '../i18n.svelte.js';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import FormField from './FormField.svelte';

  let { groups = [], onNotify = () => {}, onBack = () => {} } = $props();

  let tokens = $state([]);
  let loading = $state(true);
  let name = $state('');
  let scope = $state('read');
  let chosen = $state([]);
  let days = $state(90);
  let error = $state('');
  let creating = $state(false);
  // The tokens created since the screen opened, with their secrets, the latest first.
  let created = $state([]);
  let revokePending = $state(null);

  async function load() {
    try {
      tokens = await getTokens();
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    } finally {
      loading = false;
    }
  }

  async function create(e) {
    e.preventDefault();
    error = '';
    creating = true;
    try {
      const { secret, ...token } = await createToken({
        name: name.trim(),
        scope,
        groups: scope === 'admin' ? [] : chosen,
        expires_in_days: days,
      });
      // The list may have been read again meanwhile, with this token in it.
      tokens = [...tokens.filter((one) => one.name !== token.name), token];
      created = [{ name: token.name, secret }, ...created.filter((one) => one.name !== token.name)];
      name = '';
    } catch (e) {
      error = reasonOf(e);
    } finally {
      creating = false;
    }
  }

  async function copy(secret) {
    try {
      await navigator.clipboard.writeText(secret);
      onNotify(say('Token copied'), 'success');
    } catch {
      onNotify(say('The browser does not let this page copy: select the token and copy it.'), 'error');
    }
  }

  async function revoke() {
    const gone = revokePending;
    revokePending = null;
    // Refused from now on, even when the disk of the server fails.
    created = created.filter((one) => one.name !== gone);
    try {
      await revokeToken(gone);
      onNotify(say('Token "{0}" revoked', gone), 'success');
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    }
    await load();
  }

  const day = (ms) => formatDateTime(ms, { dateStyle: 'medium' }, intlLocale());
  const scopeText = (of) =>
    of === 'read' ? t('Reads only') : of === 'write' ? t('Reads and changes') : t('Everything, in every group');

  $effect(() => {
    load();
  });
</script>

<div class="token-manager">
  <div class="list-header">
    <h2>{t('API tokens')}</h2>
    <button type="button" class="btn btn-outline btn-sm" onclick={onBack} data-testid="token-manager-back-button">
      {t('Back')}
    </button>
  </div>
  <p>{t('A script or a CI job calls Mimicway with a token of its own, without the password of anyone.')}</p>

  <form class="token-form" onsubmit={create}>
    <div class="form-row">
      <FormField id="token-name" label={t('Name')} hint={t('What uses it: ci-orders')} required>
        {#snippet children({ id, describedBy })}
          <input
            {id}
            type="text"
            bind:value={name}
            required
            maxlength="64"
            autocomplete="off"
            aria-describedby={describedBy}
            data-testid="token-manager-name-input"
          />
        {/snippet}
      </FormField>
      <FormField id="token-scope" label={t('What it may do')}>
        {#snippet children({ id })}
          <select {id} bind:value={scope} data-testid="token-manager-scope-select">
            {#each ['read', 'write', 'admin'] as one (one)}
              <option value={one}>{scopeText(one)}</option>
            {/each}
          </select>
        {/snippet}
      </FormField>
      <FormField id="token-days" label={t('Lasts, in days')} hint={t('366 at most')} required>
        {#snippet children({ id, describedBy })}
          <input
            {id}
            type="number"
            min="1"
            max="366"
            bind:value={days}
            required
            aria-describedby={describedBy}
            data-testid="token-manager-days-input"
          />
        {/snippet}
      </FormField>
    </div>
    {#if scope !== 'admin'}
      <fieldset class="token-groups">
        <legend>{t('In these groups')}</legend>
        {#each groups as group (group.name)}
          <label>
            <input
              type="checkbox"
              value={group.name}
              bind:group={chosen}
              data-testid="token-manager-group-{group.name}"
            />
            <span translate="no">{group.name}</span>
          </label>
        {:else}
          <p class="muted">{t('There is no group yet: create one in "Groups" first.')}</p>
        {/each}
      </fieldset>
    {/if}
    {#if error}
      <p class="form-error" role="alert" data-testid="token-manager-error">{textOf(error)}</p>
    {/if}
    <button type="submit" class="btn btn-primary" disabled={creating} data-testid="token-manager-create-button">
      {t('Create the token')}
    </button>
  </form>

  <div role="status">
    {#each created as one (one.name)}
      <div class="token-created" data-testid="token-manager-created">
        <p>
          <strong>{t('Copy the token "{0}" now: it is not shown again.', one.name)}</strong>
        </p>
        <code translate="no" data-testid="token-manager-secret">{one.secret}</code>
        <p>{t('The script sends it with each call:')} <code translate="no">Authorization: Bearer mimicway_…</code></p>
        <button
          type="button"
          class="btn btn-outline btn-sm"
          onclick={() => copy(one.secret)}
          data-testid="token-manager-copy-button"
        >
          {t('Copy the token')}
        </button>
      </div>
    {/each}
  </div>

  {#if loading}
    <p class="muted">{t('Loading...')}</p>
  {:else if tokens.length === 0}
    <p class="muted" data-testid="token-manager-empty-message">{t('No token yet.')}</p>
  {:else}
    <ul class="token-list">
      {#each tokens as token (token.name)}
        <li class="token-card" data-testid="token-manager-item-{token.name}">
          <div class="token-info">
            <span class="token-name" translate="no">{token.name}</span>
            <span class="muted">
              {scopeText(token.scope)}
              {#if token.scope !== 'admin'}
                · {token.groups.length ? token.groups.join(', ') : t('no group left: it opens nothing')}
              {/if}
            </span>
            <span class="muted">
              {t('Created by {0} on {1}', token.created_by, day(token.created_at))} ·
              {#if token.revoked}
                <span class="badge badge-expired">{t('Revoked, but still on the disk: revoke it again')}</span>
              {:else if token.expires_at <= Date.now()}
                <span class="badge badge-expired">{t('Expired')}</span>
              {:else}
                {t('ends on {0}', day(token.expires_at))}
              {/if}
            </span>
          </div>
          <button
            type="button"
            class="btn btn-sm btn-danger-outline"
            aria-label={t('Revoke the token {0}', token.name)}
            onclick={() => (revokePending = token.name)}
            data-testid="token-manager-revoke-button-{token.name}"
          >
            {t('Revoke')}
          </button>
        </li>
      {/each}
    </ul>
  {/if}

  <ConfirmDialog
    open={revokePending !== null}
    title={t('Revoke a token')}
    message={t('Revoke "{0}"? What uses it is refused from its next call on.', revokePending ?? '')}
    confirmLabel={t('Revoke')}
    onConfirm={revoke}
    onCancel={() => (revokePending = null)}
  />
</div>

<style>
  .token-manager {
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
  .token-form,
  .token-created,
  .token-card {
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    padding: var(--space-4) var(--space-5);
    margin-bottom: var(--space-4);
  }
  .token-groups {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-5);
    border: 0;
    padding: 0;
    margin: 0 0 var(--space-4);
  }
  .token-groups legend {
    padding: 0;
    margin-bottom: var(--space-2);
    font-weight: var(--weight-strong);
  }
  .token-created code {
    overflow-wrap: anywhere;
  }
  .token-list {
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .token-card {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-4);
    flex-wrap: wrap;
  }
  .token-info {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .token-name {
    font-family: var(--font-code);
    font-weight: var(--weight-strong);
  }
  .muted {
    color: var(--color-text-muted);
    font-size: var(--text-s);
  }
</style>
