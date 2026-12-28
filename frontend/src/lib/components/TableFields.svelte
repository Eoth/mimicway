<script>
  // The data tables of a service in its form (src/models/tables.rs). The fields belong to the parent, which saves them.
  // Folded for the services that have none; the fields stay mounted, so that folding loses nothing.
  import { tick } from 'svelte';
  import { t } from '../i18n.svelte.js';

  // `fields`: `{ name, text }` for each table, its rows as CSV (lib/tables.js).
  let { fields = $bindable([]) } = $props();

  // svelte-ignore state_referenced_locally
  let open = $state(fields.length > 0);
  let block;

  const focus = async (selector) => {
    await tick();
    block?.querySelector(selector)?.focus();
  };
  function add() {
    fields.push({ name: '', text: '' });
    focus(`#table-name-${fields.length - 1}`);
  }
  function remove(at) {
    fields.splice(at, 1);
    focus('[data-testid="service-form-table-add-button"]');
  }
</script>

<!-- A field refused while folded: the browser can only say why on a field that is seen. -->
<details
  class="section"
  bind:this={block}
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
  {#each fields as field, at}
    <fieldset class="section">
      <legend>{t('Table {0}', at + 1)}</legend>
      <div class="form-field">
        <label for="table-name-{at}">{t('Name of the table')}</label>
        <input
          id="table-name-{at}"
          type="text"
          required={field.text.trim() !== ''}
          bind:value={field.name}
          data-testid="service-form-table-name-{at}"
        />
      </div>
      <div class="form-field">
        <label for="table-text-{at}">{t('Rows, pasted from a spreadsheet or as CSV')}</label>
        <textarea
          id="table-text-{at}"
          rows="5"
          wrap="off"
          spellcheck="false"
          bind:value={field.text}
          aria-describedby="table-text-hint-{at}"
          data-testid="service-form-table-text-{at}"></textarea>
        <span class="field-hint" id="table-text-hint-{at}">{t('The first line names the columns.')}</span>
      </div>
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => remove(at)}
        data-testid="service-form-table-remove-{at}"
      >
        {t('Remove the table {0}', at + 1)}
      </button>
    </fieldset>
  {/each}
  <button type="button" class="btn btn-outline btn-sm" onclick={add} data-testid="service-form-table-add-button">
    {t('+ Table')}
  </button>
</details>

<style>
  summary {
    cursor: pointer;
    font-weight: var(--weight-strong);
  }
  fieldset {
    margin-bottom: var(--space-3);
  }
  textarea {
    font-family: var(--font-code);
  }
</style>
