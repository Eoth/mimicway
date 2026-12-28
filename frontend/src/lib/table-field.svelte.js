// One data table in the form of its service (components/TableEditor.svelte): its rows once they are read, or the text
// typed in place of them until then. Raw state: a table of 10,000 rows is replaced, never watched cell by cell.

export class TableField {
  name = $state('');
  text = $state('');
  columns = $state.raw([]);
  rows = $state.raw([]);
  /** How many times rows took the place of the others: a search made in those is over. */
  taken = $state(0);

  constructor({ name = '', columns = [], rows } = {}) {
    this.name = name;
    this.columns = columns;
    this.rows = rows ?? [];
  }

  /** Takes rows, the first of which names the columns. */
  take([columns, ...rows]) {
    this.columns = columns.map((column) => column.trim());
    this.rows = rows;
    this.widen(rows);
    this.text = '';
    this.taken += 1;
  }

  /** A column for each cell of these rows: one that nothing names is seen, and asks for its name. */
  widen(rows, from = 0) {
    const width = rows.reduce((most, row) => Math.max(most, from + row.length), 0);
    if (width > this.columns.length) {
      this.columns = Array.from({ length: width }, (_, c) => this.columns[c] ?? '');
    }
  }

  /** Writes a block of cells from a column of these rows (their numbers); one more row for each number missing. */
  write(block, rows, column) {
    this.widen(block, column);
    const next = [...this.rows];
    block.forEach((cells, i) => {
      const at = rows[i] ?? next.length;
      const row = next[at] ? [...next[at]] : this.columns.map(() => '');
      // A row may be shorter than the columns: its last cells are empty.
      while (row.length < column) row.push('');
      row.splice(column, cells.length, ...cells);
      next[at] = row;
    });
    this.rows = next;
  }

  removeRow(at) {
    this.rows = this.rows.toSpliced(at, 1);
  }

  /** With its last column, a table loses its rows. */
  removeColumn(at) {
    this.columns = this.columns.toSpliced(at, 1);
    this.rows = this.columns.length ? this.rows.map((row) => row.toSpliced(at, 1)) : [];
  }
}
