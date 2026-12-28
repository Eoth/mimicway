<script>
  // The data tables of a service, once their section is open: the name of each, then its rows, opened from a file,
  // pasted or typed as text, and from then on in a grid.
  import { tick } from 'svelte';
  import { t } from '../i18n.svelte.js';
  import { openInto, saveAs } from '../table-files.js';
  import { parseCsv } from '../csv.js';
  import TableGrid from './TableGrid.svelte';

  // `blank()`: one more table, given rather than imported (lib/csv.js says why).
  let { fields = $bindable([]), blank } = $props();

  let block;
  // The table that a file or a text was refused for, and why.
  let refused = $state.raw({});

  const focus = async (...selectors) => {
    await tick();
    for (const selector of selectors) {
      const target = block?.querySelector(selector);
      if (target) return target.focus();
    }
  };
  // The first cell; the name of its column in a table that has no row yet.
  const focusRows = (at) => focus(`#table-${at}-cell-0-0`, `#table-${at}-column-0`);
  function add() {
    fields.push(blank());
    focus(`#table-name-${fields.length - 1}`);
  }
  function remove(at) {
    fields.splice(at, 1);
    refused = {};
    focus('[data-testid="service-form-table-add-button"]');
  }
  async function open(e, field) {
    const [file] = e.currentTarget.files;
    // The same file, corrected on the disk, may be opened again.
    e.currentTarget.value = '';
    if (file) refused = { field, why: await openInto(field, file) };
  }
  function show(field, at) {
    const read = parseCsv(field.text);
    const why = t('Name the columns on the first line, and close the quotes.');
    refused = { field, why: read?.length ? null : why };
    if (!read?.length) return;
    field.take(read);
    focusRows(at);
  }
  function paste(e, field, at) {
    const read = field.text.trim() ? null : parseCsv(e.clipboardData.getData('text/plain'));
    if (!read || (read.length < 2 && !(read[0]?.length > 1))) return;
    e.preventDefault();
    field.take(read);
    focusRows(at);
  }
</script>

<div bind:this={block}>
  {#each fields as field, at (field)}
    <fieldset class="section">
      <legend>{t('Table {0}', at + 1)}</legend>
      <div class="form-row">
        <div class="form-field">
          <label for="table-name-{at}">{t('Name of the table')}</label>
          <input
            id="table-name-{at}"
            type="text"
            required={field.columns.length > 0 || field.text.trim() !== ''}
            bind:value={field.name}
            data-testid="service-form-table-name-{at}"
          />
        </div>
        <div class="form-field">
          <label for="table-file-{at}">
            {field.columns.length ? t('Replace the rows with a CSV file') : t('Open a CSV file')}
          </label>
          <input
            id="table-file-{at}"
            type="file"
            accept=".csv,.tsv,.txt,text/csv"
            onchange={(e) => open(e, field)}
            data-testid="service-form-table-file-{at}"
          />
        </div>
      </div>
      {#if refused.why && refused.field === field}
        <div class="form-error" role="alert" data-testid="service-form-table-refused">{refused.why}</div>
      {/if}
      {#if field.columns.length}
        {#key field.taken}<TableGrid {field} {at} />{/key}
      {:else}
        <div class="form-field">
          <label for="table-text-{at}">{t('Or its rows, pasted from a spreadsheet or typed as CSV')}</label>
          <textarea
            id="table-text-{at}"
            rows="5"
            wrap="off"
            spellcheck="false"
            bind:value={field.text}
            onpaste={(e) => paste(e, field, at)}
            aria-describedby="table-text-hint-{at}"
            data-testid="service-form-table-text-{at}"></textarea>
          <span class="field-hint" id="table-text-hint-{at}">{t('The first line names the columns.')}</span>
        </div>
      {/if}
      <div class="actions">
        {#if field.columns.length}
          <button
            type="button"
            class="btn btn-outline btn-sm"
            onclick={() => saveAs(field)}
            data-testid="service-form-table-save-{at}"
          >
            {t('Save as a CSV file')}
          </button>
        {:else if field.text.trim()}
          <button
            type="button"
            class="btn btn-outline btn-sm"
            onclick={() => show(field, at)}
            data-testid="service-form-table-show-{at}"
          >
            {t('Show in a grid')}
          </button>
        {/if}
        <button
          type="button"
          class="btn btn-outline btn-sm"
          onclick={() => remove(at)}
          data-testid="service-form-table-remove-{at}"
        >
          {t('Remove the table {0}', at + 1)}
        </button>
      </div>
    </fieldset>
  {/each}
  <button type="button" class="btn btn-outline btn-sm" onclick={add} data-testid="service-form-table-add-button">
    {t('+ Table')}
  </button>
</div>

<style>
  fieldset {
    margin-bottom: var(--space-3);
  }
  textarea {
    font-family: var(--font-code);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
</style>
