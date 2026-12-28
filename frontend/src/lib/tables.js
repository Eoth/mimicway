// The data tables of a service, or of a group for all its services (src/models/tables.rs): a rule looks a value of the request up in a column, and answers
// with its row.
import { parseCsv } from './csv.js';
import { t } from './i18n.svelte.js';
import { TableField } from './table-field.svelte.js';

/** The fields of the form, one for each table. */
export const toFields = (tables) => (tables ?? []).map((table) => new TableField(table));

/**
 * The tables as the service keeps them, from the fields that say something; or `{ wrong }`, the name of the first one
 * that is no table. The server says the rest.
 */
export function fromFields(fields) {
  const tables = [];
  for (const field of fields) {
    const { name, text } = field;
    if (!field.columns.length && !name.trim() && !text.trim()) continue;
    // Rows typed as text, and saved before they were shown in the grid.
    const read = field.columns.length ? [field.columns, ...field.rows] : parseCsv(text);
    if (!read?.length) return { wrong: name };
    const [columns, ...rows] = read;
    tables.push({ name: name.trim(), columns: columns.map((column) => column.trim()), rows });
  }
  return { tables };
}

/** The tables that the rules of a service read: its own, and those of its group whose names it does not use. */
export function inReach(own, ofGroup) {
  const names = new Set((own ?? []).map(({ name }) => name));
  return [...(own ?? []), ...(ofGroup ?? []).filter(({ name }) => !names.has(name))];
}

/** What tells one column of one table in a list of choices. */
export const keyOf = ({ table, column }) => JSON.stringify([table, column]);

/** The columns a condition may read, `kept` included: the one it reads already, even when its table is gone. */
export function columnsOf(tables, kept) {
  const all = (tables ?? []).flatMap(({ name, columns }) => columns.map((column) => ({ table: name, column })));
  return kept && !all.some((one) => keyOf(one) === keyOf(kept)) ? [...all, kept] : all;
}

const isOnTable = ({ operator }) => operator.type === 'InTable';

/** What the conditions of a rule read: `{ table, column }` for each one on a table. */
const readBy = ({ conditions: c }) =>
  [...(c?.all_of ?? []), ...(c?.any_of ?? [])].filter(isOnTable).map(({ operator }) => operator.value);

/** The columns that a rule reads and that are not in the tables: its conditions on them are never true. */
export function readInVain(tables, rules) {
  const there = new Set(columnsOf(tables).map(keyOf));
  return (rules ?? []).flatMap((rule) =>
    readBy(rule)
      .filter((column) => !there.has(keyOf(column)))
      .map((column) => ({ rule: rule.name, ...column })),
  );
}

/** The tables that the conditions of these rules read, for the tester: the others are of no use to it. */
export function tablesRead(tables, rules) {
  const names = new Set(rules.flatMap(readBy).map(({ table }) => table));
  return (tables ?? []).filter(({ name }) => names.has(name));
}

/** `customers, column "id"`: a column, as a list of choices and a condition name it. */
export const columnLabel = ({ table, column }) => t('{0}, column "{1}"', table, column);
