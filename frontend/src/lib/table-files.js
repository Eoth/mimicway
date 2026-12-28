// The CSV files of the data tables, opened and written in the browser. A spreadsheet may run a cell that starts with =,
// +, -, @, a tab or a line break: such a cell is written after an apostrophe, which makes it a text, and read back
// without it.
import { parseCsv, writeCsv } from './csv.js';
import { t } from './i18n.svelte.js';
import { save } from './save-file.js';

const RUN = /^'*[=+\-@\t\r\n]/;
const guarded = (cell) => (RUN.test(cell) ? `'${cell}` : cell);
const unguarded = (cell) => (cell.startsWith("'") && RUN.test(cell) ? cell.slice(1) : cell);

/** More than the server takes for all the tables of a service (src/server/validation.rs). */
const MAX_FILE_BYTES = 4 * 1024 * 1024;

/** The text of a file: UTF-8, UTF-16 with its mark, or else what older spreadsheets write in Western Europe. */
export function decode(bytes) {
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return new TextDecoder('utf-16le').decode(bytes);
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return new TextDecoder('utf-16be').decode(bytes);
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    return new TextDecoder('windows-1252').decode(bytes);
  }
}

/** Reads a file in place of the rows of a table; says why not, or null. */
export async function openInto(field, file) {
  if (file.size > MAX_FILE_BYTES) return t('This file is too large: the tables of a service hold 1 MiB in all.');
  const text = decode(new Uint8Array(await file.arrayBuffer()));
  // A first line `sep=;` tells a spreadsheet what is between two cells.
  const said = /^\ufeff?sep=([^\r\n])\r?\n/i.exec(text);
  const read = said ? parseCsv(text.slice(said[0].length), said[1]) : parseCsv(text);
  if (!read?.length) {
    return t('This file is no table: its first line names the columns, and its quotes are closed.');
  }
  field.take(read.map((row) => row.map(unguarded)));
  return null;
}

/** What a spreadsheet of this computer puts between two cells: a semicolon where the comma is the decimal mark. */
const separator = () => (new Intl.NumberFormat(navigator.language).format(0.5).includes(',') ? ';' : ',');

/** The text of a CSV file; `between` its cells. The mark at its start tells a spreadsheet that it is UTF-8. */
export function fileText({ columns, rows }, between = separator()) {
  const whole = rows.map((row) => columns.map((_, c) => row[c] ?? ''));
  return `\ufeff${writeCsv(
    [columns, ...whole].map((row) => row.map(guarded)),
    between,
  )}\n`;
}

export const saveAs = (field) => save(fileText(field), 'text/csv', `${field.name || t('table')}.csv`);
