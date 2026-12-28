[Français](../fr/data-tables.md)

# Answer from a table of test data

Test data often lives in a spreadsheet: twenty customers, their status, their balance. With a **data table**, one rule answers for all of them, with no script: it finds the row whose value the request asks for.

## Add the table to the service

In the form of the service, open **"Data tables (optional)"** and click **"+ Table"**. Give the table a name, then paste the cells copied from the spreadsheet, or the text of a CSV file. The first line names the columns.

![The table of a service: its name, customers, and its rows, whose first line names the columns id, name, status and balance](screenshots/tables-form.png)

The separator is found by itself: tab, semicolon or comma. A cell between double quotes may hold any of them, or a line break.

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
- The tables are part of the service, and so of the configuration file, its exports and its backups. Use test data, never real customers.
- Every cell is a text, compared as it is written: `7` is not `07`, `Ada` is not `ada`. When two rows hold the value, the first one answers.
- A rule that reads several tables answers with the row of its first condition on a table that holds.
- A service has at most 20 tables, of 50 columns and 10,000 rows each, and 1 MiB for all of them.
- Kafka rules read no table: a rule with such a condition never answers a message.
- A problem report holds the rule and the request, never the table: replayed elsewhere, the condition on the table is marked "Cannot be checked".
