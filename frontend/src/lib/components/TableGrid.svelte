<script>
  // The rows of a data table, a page at a time. The keys are those of a spreadsheet: Enter or an arrow goes from row to
  // row, Tab from cell to cell, cells copied from a spreadsheet are pasted from the one that has the focus.
  import { tick } from 'svelte';
  import { t } from '../i18n.svelte.js';
  import { parseCsv } from '../csv.js';

  const PAGE = 50;

  let { field, at } = $props();

  let block;
  let search = $state('');
  // The rows found, by their number; null: all of them. What is typed since never hides the row it is typed in.
  let found = $state.raw(null);
  let page = $state(0);

  const count = $derived(found ? found.length : field.rows.length);
  const last = $derived(Math.max(0, Math.ceil(count / PAGE) - 1));
  const rowAt = (place) => (found ? found[place] : place < field.rows.length ? place : undefined);
  const first = $derived(Math.min(page, last) * PAGE);
  const shown = $derived(Array.from({ length: Math.min(PAGE, count - first) }, (_, k) => rowAt(first + k)));

  const columnName = (c) => field.columns[c] || t('Column {0}', c + 1);

  async function focus(selector, select = false) {
    await tick();
    const target = block?.querySelector(selector);
    target?.focus();
    if (select) target?.select();
  }
  /** Goes to a place among the rows shown, on its page. */
  function go(place, column) {
    const to = Math.max(0, Math.min(place, count - 1));
    page = Math.floor(to / PAGE);
    focus(`#table-${at}-cell-${to % PAGE}-${column}`, true);
  }

  function find() {
    const wanted = search.toLowerCase();
    const holds = (row) => row.some((cell) => cell.toLowerCase().includes(wanted));
    found = wanted ? field.rows.flatMap((row, i) => (holds(row) ? [i] : [])) : null;
    page = 0;
  }

  function write(block, place, column) {
    const rows = block.map((_, i) => rowAt(place + i));
    const before = field.rows.length;
    field.write(block, rows, column);
    if (found) found = [...found, ...Array.from({ length: field.rows.length - before }, (_, i) => before + i)];
  }

  function paste(e, place, column) {
    const text = e.clipboardData.getData('text/plain');
    const cells = parseCsv(text, '\t', true);
    if (!cells?.length) return;
    if (cells.length === 1 && cells[0].length === 1) {
      // One cell goes to the caret, without the end of line that a spreadsheet puts after it. Its quotes are those of
      // the spreadsheet around a cell of several lines, and part of the text otherwise.
      const [[cell]] = cells;
      const one = /[\n"]/.test(cell) ? cell : text.replace(/\r?\n$/, '');
      if (one === text) return;
      const box = e.currentTarget;
      box.setRangeText(one, box.selectionStart, box.selectionEnd, 'end');
      write([[box.value]], place, column);
    } else write(cells, place, column);
    e.preventDefault();
  }

  function keydown(e, place, column) {
    if (e.isComposing || e.ctrlKey || e.metaKey) return;
    const cell = e.currentTarget;
    if (e.key === 'Enter' && e.altKey) {
      cell.setRangeText('\n', cell.selectionStart, cell.selectionEnd, 'end');
      write([[cell.value]], place, column);
    } else if (e.altKey) return;
    else if (e.key === 'Enter') go(place + (e.shiftKey ? -1 : 1), column);
    // In a cell of several lines, or to extend a selection, an arrow moves the caret.
    else if (e.key === 'ArrowDown' && !e.shiftKey && !cell.value.includes('\n')) go(place + 1, column);
    else if (e.key === 'ArrowUp' && !e.shiftKey && !cell.value.includes('\n')) go(place - 1, column);
    else if (e.key === 'PageDown') go(place + PAGE, column);
    else if (e.key === 'PageUp') go(place - PAGE, column);
    else return;
    e.preventDefault();
  }
  // In the search and the names, Enter would save the service.
  const enter = (action) => (e) => {
    if (e.key !== 'Enter' || e.isComposing) return;
    e.preventDefault();
    action();
  };

  function addRow() {
    write([field.columns.map(() => '')], count, 0);
    go(count, 0);
  }
  function removeRow(row, k) {
    field.removeRow(row);
    found = found && found.filter((i) => i !== row).map((i) => (i > row ? i - 1 : i));
    page = Math.min(page, last);
    // The row that took its place, or the last one of the page.
    const next = Math.min(k, shown.length - 1);
    focus(next < 0 ? `#table-${at}-add-row` : `#table-${at}-remove-${next}`);
  }
  function addColumn() {
    field.columns = [...field.columns, ''];
    focus(`#table-${at}-column-${field.columns.length - 1}`);
  }
  function removeColumn(column) {
    field.removeColumn(column);
    focus(`#table-${at}-add-column`);
    // Without a column the grid is gone, and the text of the table asked for again (TableEditor.svelte).
    if (!field.columns.length) tick().then(() => document.getElementById(`table-text-${at}`)?.focus());
  }
</script>

<div bind:this={block} data-testid="table-grid-{at}">
  <div class="form-field">
    <label for="table-{at}-search">{t('Find in the rows')}</label>
    <input
      id="table-{at}-search"
      type="search"
      bind:value={search}
      oninput={find}
      onkeydown={enter(() => count && go(0, 0))}
      data-testid="table-grid-search-{at}"
    />
  </div>
  <div class="pages">
    <p role="status" data-testid="table-grid-status-{at}">
      {count ? t('Rows {0} to {1} of {2}', first + 1, first + shown.length, count) : t('No row')}
    </p>
    {#if last > 0}
      <!-- aria-disabled rather than disabled: the button keeps the focus on the last page. -->
      <button
        type="button"
        class="btn btn-outline btn-sm"
        aria-disabled={first === 0}
        onclick={() => (page = Math.max(0, Math.min(page, last) - 1))}
      >
        {t('Previous rows')}
      </button>
      <button
        type="button"
        class="btn btn-outline btn-sm"
        aria-disabled={page >= last}
        onclick={() => (page = Math.min(last, page + 1))}
        data-testid="table-grid-next-{at}"
      >
        {t('Next rows')}
      </button>
    {/if}
  </div>
  <div class="table-scroll rows">
    <table aria-label={field.name || t('Table {0}', at + 1)} aria-describedby="table-{at}-keys">
      <thead>
        <tr>
          <th scope="col"><span class="sr-only">{t('Row')}</span></th>
          {#each field.columns as column, c}
            <th scope="col">
              <div class="column">
                <input
                  id="table-{at}-column-{c}"
                  type="text"
                  required
                  value={column}
                  oninput={(e) => (field.columns = field.columns.with(c, e.currentTarget.value))}
                  onkeydown={enter(() => count && go(first, c))}
                  aria-label={t('Name of the column {0}', c + 1)}
                />
                <button
                  type="button"
                  class="btn-icon btn-icon-xs btn-delete"
                  aria-label={t('Remove the column {0}', columnName(c))}
                  onclick={() => removeColumn(c)}
                >
                  ×
                </button>
              </div>
            </th>
          {/each}
          <td></td>
        </tr>
      </thead>
      <tbody>
        {#each shown as row, k}
          <tr>
            <th scope="row">{row + 1}</th>
            {#each field.columns as _, c}
              <td>
                <textarea
                  id="table-{at}-cell-{k}-{c}"
                  rows={Math.min(4, (field.rows[row]?.[c] ?? '').split('\n').length)}
                  wrap="off"
                  spellcheck="false"
                  value={field.rows[row]?.[c] ?? ''}
                  oninput={(e) => write([[e.currentTarget.value]], first + k, c)}
                  onkeydown={(e) => keydown(e, first + k, c)}
                  onkeyup={(e) => e.key === 'Tab' && e.currentTarget.select()}
                  onpaste={(e) => paste(e, first + k, c)}
                  aria-label={t('{0}, row {1}', columnName(c), row + 1)}></textarea>
              </td>
            {/each}
            <td>
              <button
                id="table-{at}-remove-{k}"
                type="button"
                class="btn-icon btn-icon-xs btn-delete"
                aria-label={t('Remove the row {0}', row + 1)}
                onclick={() => removeRow(row, k)}
              >
                ×
              </button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
  <p class="field-hint" id="table-{at}-keys">
    {t(
      'Enter goes to the next row, Alt + Enter starts a line in the cell. Cells copied from a spreadsheet can be pasted.',
    )}
  </p>
  <div class="add">
    <button id="table-{at}-add-row" type="button" class="btn btn-outline btn-sm" onclick={addRow}>{t('+ Row')}</button>
    <button id="table-{at}-add-column" type="button" class="btn btn-outline btn-sm" onclick={addColumn}>
      {t('+ Column')}
    </button>
  </div>
</div>

<style>
  .pages,
  .add {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-2);
  }
  .pages p {
    font-size: var(--text-s);
    color: var(--color-text-muted);
  }
  [aria-disabled='true'] {
    opacity: 0.6;
    cursor: not-allowed;
  }
  /* The names of the columns stay in sight, and never over the cell that has the focus. */
  .rows {
    max-height: 22rem;
    overflow-y: auto;
    scroll-padding-top: 3rem;
  }
  thead {
    position: sticky;
    top: 0;
    background: var(--color-surface);
  }
  table {
    border-collapse: collapse;
  }
  th,
  td {
    padding: 0 var(--space-1) var(--space-1) 0;
  }
  th[scope='row'] {
    font-size: var(--text-s);
    font-weight: var(--weight-regular);
    color: var(--color-text-muted);
    text-align: right;
  }
  .column {
    display: flex;
    align-items: center;
    gap: var(--space-1);
  }
  input:not([type='search']),
  textarea {
    display: block;
    width: 9.25rem;
    padding: var(--space-1) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-s);
    background: var(--color-surface);
    color: var(--color-text);
    font-size: var(--text-s);
  }
  .column input {
    font-weight: var(--weight-strong);
  }
  textarea {
    font-family: var(--font-code);
    resize: none;
    overflow-x: hidden;
  }
  input:focus-visible,
  textarea:focus-visible {
    outline-offset: -1px;
  }
</style>
