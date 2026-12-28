<script>
  // How many items the collections of a service hold (src/server/collections.rs), read again on request, and their
  // return to the items of the start.
  import { getCollections, resetCollections } from '../api.js';
  import { Asked } from '../asked.svelte.js';
  import { t, tCount, textOf } from '../i18n.svelte.js';

  // `service`: read again when it changes, since any change puts its items back.
  let { service } = $props();

  const asked = new Asked();
  let counts = $derived(asked.answer);
  $effect(() => asked.show(service, getCollections));
</script>

<div class="dl-row">
  <dt>{t('Collections')}</dt>
  <dd class="collections">
    {#if counts}
      <!-- By place: a file written by hand may hold one path twice. -->
      {#each counts as { path, count, left_out }, at (at)}
        <span data-testid="service-collection-{path}">
          <code>{path}</code>
          {tCount(count, '{0} item', '{0} items')}
          {#if left_out}
            {tCount(
              left_out,
              '({0} left out of the start: its identifier is taken or not valid, or there is no more room)',
              '({0} left out of the start: their identifier is taken or not valid, or there is no more room)',
            )}
          {/if}
        </span>
      {/each}
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => asked.ask(getCollections)}
        data-testid="service-collections-refresh-button"
      >
        {t('Count again')}
      </button>
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => asked.ask(resetCollections)}
        data-testid="service-collections-reset-button"
      >
        {t('Put the items of the start back')}
      </button>
    {/if}
    {#if asked.error}<span class="form-error" role="alert">{textOf(asked.error)}</span>{/if}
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
