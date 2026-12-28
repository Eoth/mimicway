<script>
  // The data tables of a service, or of a group, in its form (src/models/tables.rs). The fields belong to the parent, which saves them,
  // shown or not. Folded for the services that have none, and loaded when opened; then the editor stays mounted, so
  // that folding loses nothing.
  import { t } from '../i18n.svelte.js';
  import { TableField } from '../table-field.svelte.js';
  import { fromFields, readInVain } from '../tables.js';

  // `fields`: a TableField for each table (lib/table-field.svelte.js).
  // `readers`: `{ rules, reach }` for each service that may read a table renamed or removed here; `reach(tables)` gives
  // the tables that they would read. `starts`: the names of those its collections start from.
  let { fields = $bindable([]), readers = [] } = $props();

  // svelte-ignore state_referenced_locally
  let open = $state(fields.length > 0);
  let editor = $state.raw(null);
  // While a table is no table yet, the form says it when it is saved.
  const missing = $derived.by(() => {
    const { tables } = fromFields(fields);
    return tables ? readers.flatMap(({ rules, reach }) => readInVain(reach(tables), rules)) : [];
  });
  const startless = $derived.by(() => {
    const { tables } = fromFields(fields);
    const names = ({ reach, starts }) => (starts ?? []).filter((name) => !reach(tables).some((t) => t.name === name));
    return tables ? new Set(readers.flatMap(names)) : [];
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
    {#each startless as table}
      <p class="callout callout-warning">
        {t('A collection starts from the table "{0}", which is not there: it starts without its rows.', table)}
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
