import { describe, it, expect, vi } from 'vitest';
import { render, fireEvent, waitFor } from '@testing-library/svelte';
import fc from 'fast-check';
import { tick } from 'svelte';
import ConditionForm from '../lib/components/ConditionForm.svelte';
import ServiceForm from '../lib/components/ServiceForm.svelte';
import TableEditor from '../lib/components/TableEditor.svelte';
import TableGrid from '../lib/components/TableGrid.svelte';
import { conditionLabel } from '../lib/condition-labels.js';
import { parseCsv } from '../lib/csv.js';
import { TableField } from '../lib/table-field.svelte.js';
import { decode, fileText, openInto } from '../lib/table-files.js';
import { fromFields, inReach, readInVain, tablesRead, toFields } from '../lib/tables.js';
import { seeded } from './helpers/fast-check-seed.js';

const tables = [{ name: 'customers', columns: ['id', 'name'], rows: [['1', 'Ada']] }];

describe('the text of a table', () => {
  const cell = fc.oneof(
    fc.string(),
    fc.string({ unit: fc.constantFrom('"', ',', ';', '\t', '\n', '\r', ' ', 'a', '=') }),
  );

  const width = fc.integer({ min: 1, max: 4 });
  const table = width.chain((n) =>
    fc.record({
      name: fc.constant('t'),
      columns: fc.constant(['a', 'b c', 'd', '@é'].slice(4 - n)),
      rows: fc.array(fc.array(cell, { minLength: n, maxLength: n })),
    }),
  );

  it('gives back the cells of a file it was saved to, none of which a spreadsheet runs', async () => {
    await fc.assert(
      fc.asyncProperty(table, fc.constantFrom(',', ';'), async (saved, separator) => {
        const text = fileText(saved, separator);
        // As a spreadsheet reads the file.
        for (const read of parseCsv(text, separator).flat()) expect(read).not.toMatch(/^[=+\-@\t\r\n]/);
        const field = new TableField({ name: 't' });
        expect(await openInto(field, new Blob([text]))).toBeNull();
        expect(fromFields([field])).toEqual({ tables: [saved] });
      }),
      seeded(3201, { numRuns: 1000 }),
    );
  });

  it('is kept as it is by a form that does not change it, a row shorter than the others too', () => {
    const all = [{ name: 't', columns: ['a', 'b'], rows: [['1'], ['2', '=3'], []] }];
    expect(fromFields(toFields(all))).toEqual({ tables: all });
    expect(toFields(undefined)).toEqual([]);
  });

  it('is read in the encodings spreadsheets write', () => {
    expect(decode(new TextEncoder().encode('\ufeffé'))).toBe('é');
    expect(decode(new Uint8Array([0xff, 0xfe, 0xe9, 0]))).toBe('é');
    expect(decode(new Uint8Array([0xe9, 0x3b, 0x80]))).toBe('é;€');
    expect(decode(new Uint8Array([0xfe, 0xff, 0, 0xe9]))).toBe('é');
  });

  it('is refused by its file when it is none, and keeps the rows there were', async () => {
    const field = new TableField(tables[0]);
    expect(await openInto(field, new Blob(['a,"b']))).toContain('no table');
    expect(await openInto(field, { size: 5 * 1024 * 1024 })).toContain('too large');
    expect(fromFields([field])).toEqual({ tables });
  });

  it('is read as spreadsheets write it', () => {
    const rows = [
      ['id', 'name'],
      ['1', 'Ada, "Countess"'],
    ];
    for (const text of [
      'id,name\r\n1,"Ada, ""Countess"""\r\n',
      'id\tname\n1\t"Ada, ""Countess"""',
      '\ufeffid;name\n\n1;"Ada, ""Countess"""\n',
      // A quote within a cell that has none around it is itself.
      'id\tname\n1\tAda, "Countess"',
    ]) {
      expect(parseCsv(text), text).toEqual(rows);
    }
    expect(parseCsv('a,b\n"1,2')).toBeNull();
    // Nor are quotes that end before the cell does.
    expect(parseCsv('1\t"Ada" Ltd\n2\t"a ""b"" c"\n"a""b"c', '\t')).toEqual([
      ['1', '"Ada" Ltd'],
      ['2', 'a "b" c'],
      ['"a""b"c'],
    ]);
    // A column of cells that were copied, the second of which is empty.
    expect(parseCsv('a\n\nb\n', '\t', true)).toEqual([['a'], [''], ['b']]);
  });

  it('is refused when it is no table, and left out when it says nothing', () => {
    const typed = (name, text) => Object.assign(new TableField({ name }), { text });
    expect(fromFields([typed(' ', '\n')])).toEqual({ tables: [] });
    expect(fromFields([typed('x', ' "a'), typed('y', '"')])).toEqual({ wrong: 'y' });
    expect(fromFields([typed('x', '')])).toEqual({ wrong: 'x' });
  });
});

describe('the grid of a table', () => {
  const grid = (field) => {
    const view = render(TableGrid, { props: { field, at: 0 } });
    const cell = (k, c) => view.container.querySelector(`#table-0-cell-${k}-${c}`);
    const paste = (target, text) => fireEvent.paste(target, { clipboardData: { getData: () => text } });
    return { ...view, cell, paste };
  };
  const numbers = (n) =>
    new TableField({ name: 't', columns: ['id', 'b'], rows: Array.from({ length: n }, (_, i) => [`${i + 1}`]) });

  it('finds a row, changes it, and keeps it in sight while it is typed in', async () => {
    const field = numbers(120);
    const { getByTestId, cell } = grid(field);
    expect(getByTestId('table-grid-status-0').textContent.trim()).toBe('Rows 1 to 50 of 120');
    await fireEvent.input(getByTestId('table-grid-search-0'), { target: { value: '117' } });
    expect(getByTestId('table-grid-status-0').textContent.trim()).toBe('Rows 1 to 1 of 1');
    await fireEvent.input(cell(0, 0), { target: { value: 'x' } });
    await fireEvent.input(cell(0, 1), { target: { value: 'y' } });
    expect(field.rows[116]).toEqual(['x', 'y']);
    expect(field.rows[115]).toEqual(['116']);
    await fireEvent.input(getByTestId('table-grid-search-0'), { target: { value: 'nowhere' } });
    expect(getByTestId('table-grid-status-0').textContent.trim()).toBe('No row');
  });

  it('goes from row to row by the keys of a spreadsheet, across the pages', async () => {
    const field = numbers(120);
    const { cell, container, getByTestId } = grid(field);
    const at = () => document.activeElement.getAttribute('aria-label');
    const press = async (key, more = {}) => {
      await fireEvent.keyDown(document.activeElement, { key, ...more });
      await tick();
    };
    cell(49, 1).focus();
    await press('Enter');
    expect(at()).toBe('b, row 51');
    await press('Enter', { shiftKey: true });
    expect(at()).toBe('b, row 50');
    await press('PageDown');
    expect(at()).toBe('b, row 100');
    await press('PageDown');
    await press('ArrowDown');
    expect(at()).toBe('b, row 120');
    await press('ArrowUp');
    expect(at()).toBe('b, row 119');
    document.activeElement.value = 'one';
    document.activeElement.setSelectionRange(3, 3);
    await press('Enter', { altKey: true });
    expect(field.rows[118]).toEqual(['119', 'one\n']);
    // Its lines are read by the arrows.
    await press('ArrowUp');
    expect(at()).toBe('b, row 119');
    // In the search, Enter goes to the rows found, and saves nothing.
    const search = getByTestId('table-grid-search-0');
    await fireEvent.input(search, { target: { value: '7' } });
    search.focus();
    await press('Enter');
    expect(at()).toBe('id, row 7');
    expect(container.querySelectorAll('tbody tr')).toHaveLength(21);
  });

  it('takes a block of cells where it is pasted, with the rows and the columns that it needs', async () => {
    const field = numbers(2);
    const { cell, paste, getByTestId, container } = grid(field);
    await paste(cell(0, 1), 'one cell');
    expect(field.rows).toEqual([['1'], ['2']]);
    await paste(cell(1, 1), 'x\ty\r\n\r\nz\t"a\nb"\r\n');
    expect(field.columns).toEqual(['id', 'b', '']);
    expect(field.rows).toEqual([['1'], ['2', 'x', 'y'], ['', '', ''], ['', 'z', 'a\nb']]);
    // The new column asks for its name.
    expect(container.querySelector('#table-0-column-2').checkValidity()).toBe(false);

    // Among the rows found, the block goes to those that are shown, then to new ones.
    await fireEvent.input(getByTestId('table-grid-search-0'), { target: { value: '1' } });
    await paste(cell(0, 0), '10\n20');
    expect(field.rows.map(([id]) => id)).toEqual(['10', '2', '', '', '20']);
    expect(getByTestId('table-grid-status-0').textContent.trim()).toBe('Rows 1 to 2 of 2');
  });

  it('takes one cell at the caret, without the end of line and the quotes that a spreadsheet adds', async () => {
    for (const [copied, pasted] of [
      ['12\r\n', '12'],
      ['"a\nb"\r\n', 'a\nb'],
      ['"a ""b"""\n', 'a "b"'],
      ['"quoted"\n', '"quoted"'],
    ]) {
      const field = new TableField({ name: 't', columns: ['id'], rows: [['<>']] });
      const { cell, paste, unmount } = grid(field);
      cell(0, 0).setSelectionRange(1, 1);
      await paste(cell(0, 0), copied);
      expect(field.rows, copied).toEqual([[`<${pasted}>`]]);
      unmount();
    }
  });

  it('starts again on the rows of another file, and gives the focus back once empty', async () => {
    const field = numbers(120);
    const { container, getByTestId, getByLabelText } = render(TableEditor, {
      props: { fields: [field], blank: () => new TableField() },
    });
    await fireEvent.input(getByTestId('table-grid-search-0'), { target: { value: '117' } });
    const file = new File(['sep=|\r\nid|b\nA|1\nB|2\n'], 'other.csv');
    await fireEvent.change(getByTestId('service-form-table-file-0'), { target: { files: [file] } });
    await waitFor(() => expect(getByTestId('table-grid-status-0').textContent.trim()).toBe('Rows 1 to 2 of 2'));
    expect(getByTestId('table-grid-search-0')).toHaveValue('');
    await fireEvent.input(container.querySelector('#table-0-cell-0-0'), { target: { value: 'x' } });
    expect(field.rows).toEqual([
      ['x', '1'],
      ['B', '2'],
    ]);
    await fireEvent.click(getByLabelText('Remove the column id'));
    await fireEvent.click(getByLabelText('Remove the column b'));
    await waitFor(() => expect(getByTestId('service-form-table-text-0')).toHaveFocus());
  });

  it('adds and removes rows and columns, and never loses the focus', async () => {
    const field = numbers(51);
    const { getByText, getByLabelText, cell, container } = grid(field);
    await fireEvent.click(getByText('+ Row'));
    await waitFor(() => expect(document.activeElement.getAttribute('aria-label')).toBe('id, row 52'));
    expect(field.rows).toHaveLength(52);
    await fireEvent.click(getByLabelText('Remove the row 52'));
    await waitFor(() => expect(document.activeElement).toBe(getByLabelText('Remove the row 51')));
    await fireEvent.click(getByLabelText('Remove the row 51'));
    // The page is gone with its last row.
    await waitFor(() => expect(document.activeElement).toBe(getByLabelText('Remove the row 1')));
    expect(field.rows).toHaveLength(50);
    expect(cell(0, 0).value).toBe('1');

    await fireEvent.click(getByText('+ Column'));
    await waitFor(() => expect(document.activeElement).toBe(getByLabelText('Name of the column 3')));
    await fireEvent.click(getByLabelText('Remove the column id'));
    expect(field.columns).toEqual(['b', '']);
    expect(field.rows[0]).toEqual([]);
    expect(container.contains(document.activeElement)).toBe(true);
    await fireEvent.click(getByLabelText('Remove the column b'));
    await fireEvent.click(getByLabelText('Remove the column Column 1'));
    expect(field.rows).toEqual([]);
  });
});

it('only sends the tester the tables that its rules read', () => {
  const on = (table) => ({ operator: { type: 'InTable', value: { table, column: 'id' } } });
  const rules = [{ conditions: { all_of: [{ operator: { type: 'Exists' } }], any_of: [on('a')] } }, {}];
  expect(tablesRead([{ name: 'a' }, { name: 'b' }], rules)).toEqual([{ name: 'a' }]);
  expect(tablesRead(undefined, rules)).toEqual([]);
});

it('says which rules read a table or a column that is no longer there', () => {
  const on = (table, column) => ({ operator: { type: 'InTable', value: { table, column } } });
  const rules = [
    { name: 'kept', conditions: { all_of: [on('customers', 'id')] } },
    { name: 'renamed', conditions: { all_of: [on('customers', 'id'), on('customers', 'key')], any_of: [] } },
    { name: 'gone', conditions: { any_of: [on('plans', 'id')] } },
    { name: 'none' },
  ];
  expect(readInVain(tables, rules)).toEqual([
    { rule: 'renamed', table: 'customers', column: 'key' },
    { rule: 'gone', table: 'plans', column: 'id' },
  ]);
  expect(readInVain(undefined, undefined)).toEqual([]);
});

it('of a group is hidden by one of the service under the same name', () => {
  const [own, hidden, other] = [{ name: 'a', columns: ['x'] }, { name: 'a' }, { name: 'b' }];
  expect(inReach([own], [hidden, other])).toEqual([own, other]);
  expect(inReach(undefined, undefined)).toEqual([]);
});

describe('a table in the forms', () => {
  const service = {
    name: 'shop',
    listen_path: '',
    real_target_url: '',
    is_mocked: true,
    wsdl_mode: 'auto',
    rules: [],
    tables,
  };

  it('is kept by a change of something else, and saved when it changes', async () => {
    const onSave = vi.fn();
    const view = render(ServiceForm, { props: { service, isEdit: true, onSave } });
    const { container, getByTestId } = view;
    const submit = () => fireEvent.submit(container.querySelector('form'));
    // Before the editor is loaded.
    await submit();
    expect(onSave.mock.lastCall[0].tables).toEqual(tables);

    await fireEvent.click(await view.findByTestId('service-form-table-add-button'));
    const name = getByTestId('service-form-table-name-1');
    await waitFor(() => expect(document.activeElement).toBe(name));
    await fireEvent.input(name, { target: { value: 'plans' } });
    await fireEvent.input(getByTestId('service-form-table-text-1'), { target: { value: '"code\nvip' } });
    await submit();
    expect(getByTestId('service-form-error').textContent).toContain('plans');
    expect(onSave).toHaveBeenCalledTimes(1);

    await fireEvent.input(getByTestId('service-form-table-text-1'), { target: { value: 'code\nvip' } });
    await fireEvent.click(getByTestId('service-form-table-remove-0'));
    await submit();
    const plans = [{ name: 'plans', columns: ['code'], rows: [['vip']] }];
    expect(onSave.mock.lastCall[0].tables).toEqual(plans);
    await fireEvent.click(getByTestId('service-form-table-show-0'));
    await waitFor(() => expect(document.activeElement.value).toBe('vip'));
    await submit();
    expect(onSave.mock.lastCall[0].tables).toEqual(plans);
  });

  it('is offered to a condition when there is one, or when it reads one that is gone', async () => {
    const operators = (view) => [...view.getByTestId('condition-form-operator-select').options].map((o) => o.value);
    const none = render(ConditionForm, { props: {} });
    expect(operators(none)).not.toContain('InTable');
    none.unmount();

    const onSave = vi.fn();
    const view = render(ConditionForm, { props: { tables, onSave } });
    await fireEvent.input(view.getByTestId('condition-form-key-input'), { target: { value: 'customer' } });
    await fireEvent.change(view.getByTestId('condition-form-operator-select'), { target: { value: 'InTable' } });
    const column = view.getByTestId('condition-form-column-select');
    expect(column.checkValidity()).toBe(false);
    await fireEvent.change(column, { target: { value: '["customers","id"]' } });
    await fireEvent.submit(view.container.querySelector('form'));
    const saved = onSave.mock.lastCall[0];
    const source = { type: 'QueryParam', key: 'customer' };
    expect(saved).toEqual({ source, operator: { type: 'InTable', value: { table: 'customers', column: 'id' } } });
    expect(conditionLabel(saved)).toBe('Query parameter "customer" is in the table customers, column "id"');
    view.unmount();

    const gone = render(ConditionForm, { props: { condition: saved, onSave } });
    await fireEvent.submit(gone.container.querySelector('form'));
    expect(onSave.mock.lastCall[0]).toEqual(saved);
    await fireEvent.change(gone.getByTestId('condition-form-operator-select'), { target: { value: 'Exists' } });
    await fireEvent.submit(gone.container.querySelector('form'));
    expect(onSave.mock.lastCall[0]).toEqual({ source, operator: { type: 'Exists' } });
  });
});
