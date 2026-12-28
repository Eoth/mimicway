import { describe, it, expect, vi } from 'vitest';
import { render, fireEvent, waitFor } from '@testing-library/svelte';
import fc from 'fast-check';
import ConditionForm from '../lib/components/ConditionForm.svelte';
import ServiceForm from '../lib/components/ServiceForm.svelte';
import { conditionLabel } from '../lib/condition-labels.js';
import { fromFields, parseCsv, tablesRead, toFields } from '../lib/tables.js';
import { seeded } from './helpers/fast-check-seed.js';

const tables = [{ name: 'customers', columns: ['id', 'name'], rows: [['1', 'Ada']] }];

describe('the text of a table', () => {
  const cell = fc.oneof(
    fc.string(),
    fc.string({ unit: fc.constantFrom('"', ',', ';', '\t', '\n', '\r', ' ', 'a', '=') }),
  );

  it('gives back the cells it was written from', () => {
    const width = fc.integer({ min: 1, max: 4 });
    const table = width.chain((n) =>
      fc.record({
        name: fc.constant('t'),
        columns: fc.constant(['a', 'b c', 'd', 'é'].slice(0, n)),
        rows: fc.array(fc.array(cell, { minLength: 1, maxLength: n })),
      }),
    );
    fc.assert(
      fc.property(fc.array(table), (all) => {
        expect(fromFields(toFields(all))).toEqual({ tables: all });
      }),
      seeded(3201, { numRuns: 1000 }),
    );
    expect(toFields(undefined)).toEqual([]);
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
  });

  it('is refused when it is no table, and left out when it says nothing', () => {
    expect(fromFields([{ name: ' ', text: '\n' }])).toEqual({ tables: [] });
    expect(
      fromFields([
        { name: 'x', text: ' "a' },
        { name: 'y', text: '"' },
      ]),
    ).toEqual({ wrong: 'y' });
    expect(fromFields([{ name: 'x', text: '' }])).toEqual({ wrong: 'x' });
  });
});

it('only sends the tester the tables that its rules read', () => {
  const on = (table) => ({ operator: { type: 'InTable', value: { table, column: 'id' } } });
  const rules = [{ conditions: { all_of: [{ operator: { type: 'Exists' } }], any_of: [on('a')] } }, {}];
  expect(tablesRead([{ name: 'a' }, { name: 'b' }], rules)).toEqual([{ name: 'a' }]);
  expect(tablesRead(undefined, rules)).toEqual([]);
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
    const { container, getByTestId } = render(ServiceForm, { props: { service, isEdit: true, onSave } });
    const submit = () => fireEvent.submit(container.querySelector('form'));
    await submit();
    expect(onSave.mock.lastCall[0].tables).toEqual(tables);

    await fireEvent.click(getByTestId('service-form-table-add-button'));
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
    expect(onSave.mock.lastCall[0].tables).toEqual([{ name: 'plans', columns: ['code'], rows: [['vip']] }]);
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
