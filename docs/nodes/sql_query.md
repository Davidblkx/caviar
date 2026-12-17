# SQL query (`sql_query`)

Runs a **read-only** `SELECT` against Caviar's own SQLite database, for lists and reports no other node covers.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `query` | `string` | Yes | — | One `SELECT` (or `WITH ... SELECT`) statement. Use `?` where a value goes. |
| `params` | `array` | No | `[]` | Values for the `?` placeholders, in order. There must be exactly one per placeholder. |
| `max_rows` | `int` | No | `500` | Maximum rows to return (1–5000). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Rows | The query returned rows | `{ "rows": [{ "name": "Rent", "total": 90000 }], "values": ["Rent"], "columns": ["name", "total"], "count": 1, "truncated": false }` |
| `empty` | Empty | The query returned no rows | Same shape, with empty `rows` and `values` and `count: 0` |

- `values` is the first column of each row: handy as a list of options.
- `truncated` is `true` when `max_rows` cut off more rows.

## Examples

### 1. Category names as a list

```json
{ "query": "SELECT name FROM categories ORDER BY name" }
```

Use it as `{{sql_query.values}}`.

### 2. Open invoices of a provider

```json
{
  "query": "SELECT id, provider, amount_cents, due_date FROM invoices WHERE status = 'unpaid' AND provider = ? ORDER BY due_date",
  "params": ["{{$input.provider}}"]
}
```

## Safety

- Only a single `SELECT` / `WITH ... SELECT` runs. Statements that write or change settings are refused, and the connection is also switched to read-only while the query runs.
- The tables holding sign-in sessions and API tokens cannot be queried.
- Queries are stopped after 30 seconds.

## Tips & Gotchas

- **Always pass dynamic values through `params`.** Templates inside `query` are pasted as text, so a quote in an email subject would break the query, or change its meaning.
- Dates are ISO text and amounts are integer cents. Booleans are `0` / `1`, JSON columns are text, and BLOBs are returned as hexadecimal.
- Two columns with the same name get distinct names (`id`, `id:1`); name them with `AS`.
- The tables are Caviar's internal schema and may change between versions. Prefer the `finance_find_*` and `package_find` nodes when they are enough.
