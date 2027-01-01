<script>
  // What a configuration file would change here, before it does: each group and service of the file, new, already
  // here, different or refused, as the server compared them (src/server/api/comparison.rs). What is here stays unless
  // the user asks to replace it, service by service; a user who may replace the whole configuration can still do so.
  // Loaded when a file is chosen.
  import { createGroup, createService, isFileHere, updateService } from '../api.js';
  import { filesNamed } from '../export-file.js';
  import { sendFiles } from '../files.js';
  import { t, tCount } from '../i18n.svelte.js';

  // `file`: the configuration of the file. `files`: the files of its rules, if it has any (`sendFiles`). `comparison`: the answer of `compareConfig`, in the order of the file.
  // `onImported(added, addedGroups, replaced)`; `onError(error)` once a request failed, what came before it done.
  let { file, files = null, comparison, canReplaceAll = false, onReplaceAll, onImported, onError, onClose } = $props();

  // By place in the file.
  let replaced = $state({});
  let importing = $state(false);
  let closeButton = $state();
  $effect(() => closeButton?.focus());

  const STATES = $derived({
    new: t('New'),
    same: t('Already here'),
    different: t('Different here'),
    refused: t('Cannot be imported'),
  });
  const count = (items, state) => items.filter((item) => item.state === state).length;
  let toAdd = $derived(count(comparison.services, 'new') + count(comparison.groups, 'new'));
  let toReplace = $derived(comparison.services.filter((s, i) => s.state === 'different' && replaced[i]).length);

  // The group a code of the file no longer leads to: calls that hold the old address would miss.
  function otherCode(verdict, i) {
    const code = file.groups[i].code?.trim().toLowerCase();
    return verdict.state !== 'refused' && code && code !== verdict.code ? code : null;
  }

  function differences({ settings, added, removed, changed, reordered }) {
    const list = (names) => names.join(', ');
    return [
      settings && t('its settings (address, target, mode)'),
      added.length > 0 && t('rules only in the file: {0}', list(added)),
      removed.length > 0 && t('rules only here: {0}', list(removed)),
      changed.length > 0 && t('rules that differ: {0}', list(changed)),
      reordered && t('the order of its rules'),
    ].filter(Boolean);
  }

  async function importFile() {
    importing = true;
    // Read before the first answer: the props may change under the calls.
    const { groups, services } = file;
    const said = comparison;
    const chosen = { ...replaced };
    let [added, addedGroups, updated] = [0, 0, 0];
    try {
      const taken = (one) => (_, i) => {
        const { state } = said.services[i];
        return state === one || (one === 'new' && state === 'different' && chosen[i]);
      };
      await sendFiles(files, filesNamed({ services: services.filter(taken('new')) }));
      // A service that is here already may have lost its files, in a configuration copied without them.
      await sendFiles(files, filesNamed({ services: services.filter(taken('same')) }), isFileHere);
      for (const [i, { state, code }] of said.groups.entries()) {
        if (state !== 'new') continue;
        await createGroup({ admins: [], members: [], ...groups[i], code });
        addedGroups++;
      }
      for (const [i, { state, name, group_name }] of said.services.entries()) {
        if (state === 'new') {
          await createService(services[i]);
          added++;
        } else if (state === 'different' && chosen[i]) {
          await updateService(name, group_name, services[i]);
          updated++;
        }
      }
      onImported(added, addedGroups, updated);
    } catch (e) {
      onError(e);
    }
  }

  async function replaceAll() {
    importing = true;
    try {
      await sendFiles(files, filesNamed(file));
      onReplaceAll();
    } catch (e) {
      onError(e);
    }
  }

  function handleKeydown(e) {
    if (e.key === 'Escape' && !importing) onClose();
  }
</script>

<!-- The dialog itself only listens for Escape; its buttons are the controls. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="modal-overlay"
  role="dialog"
  aria-modal="true"
  aria-labelledby="config-import-title"
  tabindex="-1"
  onkeydown={handleKeydown}
  data-testid="app-import-modal"
>
  <div class="modal-content" role="document">
    <div class="modal-header">
      <h3 id="config-import-title">{t('Import the configuration')}</h3>
      <button
        type="button"
        class="btn-close"
        bind:this={closeButton}
        onclick={onClose}
        disabled={importing}
        aria-label={t('Close')}
        data-testid="app-import-modal-close-button"
      >
        &#10005;
      </button>
    </div>
    <p>
      {t('{0} service(s) and {1} group(s) found in the file.', comparison.services.length, comparison.groups.length)}
      {t('Nothing has changed yet.')}
    </p>
    <ul class="items" data-testid="config-import-items">
      {#each comparison.groups as verdict, i}
        {const code = $derived(otherCode(verdict, i))}
        <li data-testid="config-import-group-{i}">
          <span class="item-state state-{verdict.state}">{STATES[verdict.state]}</span>
          <span>{t('Group')} <strong>{verdict.name}</strong></span>
          {#if verdict.reason}<p class="item-detail">{verdict.reason}</p>{/if}
          {#if code}
            <p class="item-detail">
              {t('Its services answer under /{0} here, where the file has /{1}.', verdict.code, code)}
            </p>
          {/if}
        </li>
      {/each}
      {#each comparison.services as verdict, i}
        <li data-testid="config-import-service-{i}">
          <span class="item-state state-{verdict.state}">{STATES[verdict.state]}</span>
          <span>
            <strong>{verdict.group_name ? `${verdict.group_name} / ${verdict.name}` : verdict.name}</strong>
            {tCount(file.services[i].rules?.length ?? 0, '{0} rule', '{0} rules')}
          </span>
          {#if verdict.reason}<p class="item-detail">{verdict.reason}</p>{/if}
          {#if verdict.state === 'different'}
            <ul class="item-detail">
              {#each differences(verdict) as difference}<li>{difference}</li>{/each}
            </ul>
            <label class="item-detail">
              <input
                type="checkbox"
                bind:checked={replaced[i]}
                disabled={importing}
                data-testid="config-import-replace-{i}"
              />
              {t('Replace the one here')}
            </label>
          {/if}
        </li>
      {/each}
    </ul>
    <div class="modal-footer actions">
      <button
        type="button"
        class="btn btn-secondary"
        onclick={onClose}
        disabled={importing}
        data-testid="app-import-cancel-button"
      >
        {t('Cancel')}
      </button>
      {#if canReplaceAll}
        <button
          type="button"
          class="btn btn-danger-outline"
          onclick={replaceAll}
          disabled={importing}
          data-testid="app-import-replace-button"
        >
          {t('Replace everything')}
        </button>
      {/if}
      <button
        type="button"
        class="btn btn-primary"
        onclick={importFile}
        disabled={importing || toAdd + toReplace === 0}
        data-testid="app-import-merge-button"
      >
        {toReplace > 0 ? t('Add and replace') : t('Add what is missing')}
      </button>
    </div>
  </div>
</div>

<style>
  .items {
    list-style: none;
    margin: var(--space-3) 0 0;
    padding: 0;
  }
  .items > li {
    padding: var(--space-2) 0;
    border-top: var(--line-thin) solid var(--color-border);
    overflow-wrap: anywhere;
  }
  .item-state {
    display: inline-block;
    margin-inline-end: var(--space-2);
    font-size: var(--text-s);
    font-weight: var(--weight-strong);
  }
  .state-new {
    color: var(--color-success-text);
  }
  .state-same {
    color: var(--color-text-muted);
  }
  .state-refused {
    color: var(--color-danger-text);
  }
  .item-detail {
    margin: var(--space-1) 0 0;
    font-size: var(--text-s);
  }
  label.item-detail {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
  .actions {
    flex-wrap: wrap;
  }
</style>
