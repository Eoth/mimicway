<script>
  // How many items the collections of a service hold (src/server/collections.rs), read again on request, and their
  // return to the items of the start.
  import { getCollections, resetCollections } from '../api.js';
  import { say, reasonOf, t, tCount, textOf } from '../i18n.svelte.js';

  // `service`: read again when it changes, since any change puts its items back.
  let { service } = $props();

  let counts = $state(null);
  let error = $state('');
  // The last question asked: the answer to an earlier one is no longer what the service holds.
  let asked = 0;
  let shown = '';

  async function ask(call) {
    const { name, group_name } = service;
    const turn = ++asked;
    try {
      const read = await call(name, group_name);
      if (turn === asked) [counts, error] = [read, ''];
    } catch (e) {
      if (turn === asked) error = say('Error: {0}', reasonOf(e));
    }
  }
  $effect(() => {
    if (!service) return;
    // Never the items of the service before.
    const identity = JSON.stringify([service.group_name, service.name]);
    if (identity !== shown) [shown, counts, error] = [identity, null, ''];
    ask(getCollections);
  });
</script>

<div class="dl-row">
  <dt>{t('Collections')}</dt>
  <dd class="collections">
    {#if counts}
      {#each counts as { path, count } (path)}
        <span data-testid="service-collection-{path}">
          <code>{path}</code>
          {tCount(count, '{0} item', '{0} items')}
        </span>
      {/each}
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => ask(getCollections)}
        data-testid="service-collections-refresh-button"
      >
        {t('Count again')}
      </button>
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => ask(resetCollections)}
        data-testid="service-collections-reset-button"
      >
        {t('Put the items of the start back')}
      </button>
    {/if}
    {#if error}<span class="form-error" role="alert">{textOf(error)}</span>{/if}
  </dd>
</div>

<style>
  .dl-row {
    display: flex;
    flex-wrap: wrap;
    column-gap: var(--space-2);
    margin-bottom: var(--space-1-5);
  }
  dt {
    font-weight: var(--weight-medium);
    color: var(--color-text-muted);
    min-width: 10rem;
  }
  dd {
    margin: 0;
  }
  .collections {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
  }
</style>
