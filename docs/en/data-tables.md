[Français](../fr/data-tables.md)

# Answer from a table of test data

Test data often lives in a spreadsheet: twenty customers, their status, their balance. With a **data table**, one rule answers for all of them, with no script: it finds the row whose value the request asks for.

## Add the table to the service

In the form of the service, open **"Data tables (optional)"** and click **"+ Table"**. Give the table a name, then open a CSV file, or paste the cells copied from the spreadsheet. The first line names the columns. The separator is found by itself: tab, semicolon or comma.

The rows are then shown in a grid, 50 at a time, where every cell can be corrected:

![The table of a service: its name, customers, and the grid of its rows, with the columns id, name, status and balance](screenshots/tables-form.png)

- **Find in the rows** keeps the rows one cell of which holds a text.
- **Enter**, or the up and down arrows, goes from row to row; Tab goes from cell to cell. Page Up and Page Down go 50 rows away. Alt + Enter starts a new line within a cell.
- Cells copied from a spreadsheet are **pasted** from the cell where you are, with the rows and the columns that they need.
- **Save as a CSV file** gives the table back to a spreadsheet. A cell that starts with `=`, `+`, `-` or `@` is written there after an apostrophe, so that the spreadsheet does not run it; opened here again, the file gives the cell as it was.

The files are read and written in the browser. Nothing changes in the service until it is saved. A table or a column that the condition of a rule reads and that is no longer there is said under the tables: this condition would never be true. A `{{row.name}}` whose column is gone is not said: it gives an empty text.

## Share it within a group

Several services that know the same customers read one table: put it in their [group](groups.md). On the **"Groups"** screen, **"Manage"** opens the group, with the same **"Data tables (optional)"**; **"Save the tables"** changes them for all its services at once.

A service reads its own tables and those of its group. When both have a table of the same name, it reads its own.

## Read it from a rule

Add a [rule](matching-rules.md) on `GET /customers/{id}`, with a condition:

- **Source**: what the request says, here the path parameter `id`. It may also be a query parameter, a header, or a field of the body.
- **Operator**: **"Is in a table of the service"**.
- **Table and column**: the column to look in, here `id` of `customers`.

![The condition of a rule: the path parameter id is in the table customers, column id](screenshots/tables-condition.png)

In the response, `{{row.<column>}}` is the cell of the row found:

```json
{ "id": {{path.id}}, "name": {{row.name | json_value}}, "balance": {{row.balance}} }
```

**When no row matches**, the rule does not answer, and the next ones are tried: add one on the same path, without a condition, that answers 404. Place it after.

In the file of the configuration, or in an export:

```json
"tables": [{ "name": "customers", "columns": ["id", "name"], "rows": [["1", "Ada"], ["2", "Grace"]] }]
```

## Requirements and limits

- No requirement: available in every installation, for services in mock mode.
- The tables are part of the service or of the group, and so of the configuration file, its exports and its backups. Use test data, never real customers.
- Every cell is a text, compared as it is written: `7` is not `07`, `Ada` is not `ada`. When two rows hold the value, the first one answers.
- A rule that reads several tables answers with the row of its first condition on a table that holds.
- A service, or a group, has at most 20 tables, of 50 columns and 10,000 rows each, and 1 MiB of text for all of them. The configuration file has a bound of its own, for all the services: 2 MiB (`MAX_CONFIG_BYTES`), where each cell takes about ten bytes more than its text. A table of 10,000 rows and 10 columns takes most of it.
- Kafka rules read no table: for a message, such a condition is never true.
- A problem report holds the rule and the request, never the table: replayed elsewhere, the condition on the table is marked "Cannot be checked".
