// The text a spreadsheet gives and reads: CSV, or cells as they were copied. Apart from lib/tables.js, and importing
// nothing: shared with a part loaded on demand, a module that imports makes the bundler split the first load in two.

/** Between two cells: what the first line has the most of, outside quotes. A spreadsheet copies tabs. */
function separatorOf(text) {
  const [first] = text.replace(/"[^"]*"/g, '').split(/\r?\n/);
  const count = (separator) => first.split(separator).length;
  return ['\t', ';', ','].reduce((best, other) => (count(other) > count(best) ? other : best));
}

/**
 * The rows of a CSV text (RFC 4180), each a list of texts; null when a quote is not closed. An empty line is no row,
 * unless `everyLine`: in a column of cells that were copied, it is the empty one.
 */
export function parseCsv(text, separator = separatorOf(text), everyLine = false) {
  const rows = [];
  let row = [];
  let cell = '';
  let quoted = false;
  let started = false;
  let start = 0;
  const isEnd = (i) => i >= text.length || text[i] === separator || /^\r?\n/.test(text.slice(i, i + 2));
  const endCell = () => {
    row.push(cell);
    [cell, started] = ['', false];
  };
  const endRow = () => {
    // `""` alone is a row of one empty cell.
    if (!row.length && !started && !everyLine) return;
    endCell();
    rows.push(row);
    row = [];
  };
  for (let i = text.charCodeAt(0) === 0xfeff ? 1 : 0; i < text.length; i += 1) {
    const c = text[i];
    if (quoted) {
      if (c !== '"') cell += c;
      else if (text[i + 1] === '"') [cell, i] = [`${cell}"`, i + 1];
      else {
        // `"Ada" Ltd`: quotes that are part of a text, as a spreadsheet copies it.
        if (!isEnd(i + 1)) cell = text.slice(start, i + 1);
        quoted = false;
      }
    } else if (c === '"' && !started) [quoted, started, start] = [true, true, i];
    else if (c === separator) endCell();
    else if (c === '\n' || (c === '\r' && text[i + 1] === '\n')) {
      if (c === '\r') i += 1;
      endRow();
    } else [cell, started] = [cell + c, true];
  }
  if (quoted) return null;
  if (row.length || started) endRow();
  return rows;
}

/** Rows as CSV, whose cells `parseCsv` reads back. */
export function writeCsv(rows, separator = ',') {
  const write = (cell, i, row) =>
    /[",;\t\r\n]/.test(cell) || (cell === '' && row.length === 1) ? `"${cell.replaceAll('"', '""')}"` : cell;
  return rows.map((row) => row.map(write).join(separator)).join('\n');
}
