// The data tables of a service (src/models/tables.rs): a rule looks a value of the request up in a column, and answers
// with its row. In the service form, a table is the text a spreadsheet gives: CSV, or cells pasted as they were copied.
import { t } from './i18n.svelte.js';

/** Between two cells: what the first line has the most of, outside quotes. A spreadsheet copies tabs. */
function separatorOf(text) {
  const [first] = text.replace(/"[^"]*"/g, '').split(/\r?\n/);
  const count = (separator) => first.split(separator).length;
  return ['\t', ';', ','].reduce((best, other) => (count(other) > count(best) ? other : best));
}

/** The rows of a CSV text (RFC 4180), each a list of texts; null when a quote is not closed. */
export function parseCsv(text, separator = separatorOf(text)) {
  const rows = [];
  let row = [];
  let cell = '';
  let quoted = false;
  let started = false;
  const endCell = () => {
    row.push(cell);
    [cell, started] = ['', false];
  };
  const endRow = () => {
    // An empty line is no row; `""` alone is a row of one empty cell.
    if (!row.length && !started) return;
    endCell();
    rows.push(row);
    row = [];
  };
  for (let i = text.charCodeAt(0) === 0xfeff ? 1 : 0; i < text.length; i += 1) {
    const c = text[i];
    if (quoted) {
      if (c !== '"') cell += c;
      else if (text[i + 1] === '"') [cell, i] = [`${cell}"`, i + 1];
      else quoted = false;
    } else if (c === '"' && !started) [quoted, started] = [true, true];
    else if (c === separator) endCell();
    else if (c === '\n' || (c === '\r' && text[i + 1] === '\n')) {
      if (c === '\r') i += 1;
      endRow();
    } else [cell, started] = [cell + c, true];
  }
  if (quoted) return null;
  endRow();
  return rows;
}

/** Rows as CSV, whose cells `parseCsv` reads back. */
export function writeCsv(rows) {
  const write = (cell, i, row) =>
    /[",;\t\r\n]/.test(cell) || (cell === '' && row.length === 1) ? `"${cell.replaceAll('"', '""')}"` : cell;
  return rows.map((row) => row.map(write).join(',')).join('\n');
}

/** The fields of the form: each table as a text whose first line names the columns. */
export function toFields(tables) {
  return (tables ?? []).map(({ name, columns, rows }) => ({ name, text: writeCsv([columns, ...(rows ?? [])]) }));
}

/**
 * The tables as the service keeps them, from the fields that say something; or `{ wrong }`, the name of the first one
 * that is no table. The server says the rest.
 */
export function fromFields(fields) {
  const tables = [];
  for (const { name, text } of fields) {
    if (!name.trim() && !text.trim()) continue;
    const read = parseCsv(text);
    if (!read?.length) return { wrong: name };
    const [columns, ...rows] = read;
    tables.push({ name: name.trim(), columns: columns.map((column) => column.trim()), rows });
  }
  return { tables };
}

/** What tells one column of one table in a list of choices. */
export const keyOf = ({ table, column }) => JSON.stringify([table, column]);

/** The columns a condition may read, `kept` included: the one it reads already, even when its table is gone. */
export function columnsOf(tables, kept) {
  const all = (tables ?? []).flatMap(({ name, columns }) => columns.map((column) => ({ table: name, column })));
  return kept && !all.some((one) => keyOf(one) === keyOf(kept)) ? [...all, kept] : all;
}

const isOnTable = ({ operator }) => operator.type === 'InTable';

/** The tables that the conditions of these rules read, for the tester: the others are of no use to it. */
export function tablesRead(tables, rules) {
  const conditions = rules.flatMap(({ conditions: c }) => [...(c?.all_of ?? []), ...(c?.any_of ?? [])]);
  const names = new Set(conditions.filter(isOnTable).map(({ operator }) => operator.value.table));
  return (tables ?? []).filter(({ name }) => names.has(name));
}

/** `customers, column "id"`: a column, as a list of choices and a condition name it. */
export const columnLabel = ({ table, column }) => t('{0}, column "{1}"', table, column);
