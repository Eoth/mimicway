<script>
  // The data tables of a service in its form (src/models/tables.rs). The fields belong to the parent, which saves them,
  // shown or not. Folded for the services that have none, and loaded when opened; then the editor stays mounted, so
  // that folding loses nothing.
  import { t } from '../i18n.svelte.js';
  import { TableField } from '../table-field.svelte.js';
  import { fromFields, readInVain } from '../tables.js';

  // `fields`: a TableField for each table (lib/table-field.svelte.js).
  // `rules`: those of the service, which may read a table that is renamed or removed here.
  let { fields = $bindable([]), rules = [] } = $props();

  // svelte-ignore state_referenced_locally
  let open = $state(fields.length > 0);
  let editor = $state.raw(null);
  // While a table is no table yet, the form says it when it is saved.
  const missing = $derived.by(() => {
    const { tables } = fromFields(fields);
    return tables ? readInVain(tables, rules) : [];
  });
  $effect(() => {
    if (open) editor ??= import('./TableEditor.svelte');
  });
</script>

<!-- A field refused while folded: the browser can only say why on a field that is seen. -->
<details
  class="section"
  bind:open
  oninvalidcapture={(e) => (e.currentTarget.open = true)}
  data-testid="service-form-tables"
>
  <summary>{t('Data tables (optional)')}</summary>
  <p class="section-help">
    {t(
      'For test data held in a spreadsheet: one rule answers for all the rows, with the one whose value the request asks for.',
    )}
  </p>
  {#await editor then loaded}
    {#if loaded}<loaded.default bind:fields blank={() => new TableField()} />{/if}
  {/await}
  <div role="status" data-testid="service-form-tables-missing">
    {#each missing as { rule, table, column }}
      <p class="callout callout-warning">
        {t(
          'The rule "{0}" reads the column "{1}" of the table "{2}", which is not there: this condition is never true.',
          rule,
          column,
          table,
        )}
      </p>
    {/each}
  </div>
</details>

<style>
  summary {
    cursor: pointer;
    font-weight: var(--weight-strong);
  }
</style>
