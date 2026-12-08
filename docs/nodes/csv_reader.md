# CSV reader (`csv_reader`)

Parses a CSV file in the job workspace into an array of row objects keyed by column name. Automatically strips UTF-8 BOMs, falls back to Latin-1 for legacy European bank exports, and skips completely blank lines.

All cell values remain strings—convert amounts using `to_cents(...)` in a downstream [`transform`](transform.md) or finance node.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `file` | `string` | No | First `*.csv` in workspace | Workspace relative path (e.g. `"uploads/statement.csv"`). |
| `delimiter` | `string` | No | `","` | Single-character separator: `","`, `";"`, `"\\t"`, or `"tab"`. |
| `has_headers` | `bool` | No | `true` | Treat the first non-skipped row as column names. When `false`, columns are named `col_1`, `col_2`, … |
| `skip_rows` | `int` | No | `0` | Number of preamble rows to skip before reading the header (or first data row). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Rows | At least one non-empty data row | `{ "headers": ["Date", "Description", "Amount"], "rows": [{ "Date": "2026-05-01", "Description": "EDP", "Amount": "-49,90" }], "count": 42, "file": "uploads/statement.csv" }` |
| `empty` | Empty | Header only or empty file | `{ "headers": [...], "rows": [], "count": 0, "file": "..." }` |

## Examples

### 1. European semicolon bank export with 3 preamble lines

Many Portuguese/European bank CSVs have 3 metadata rows at the top and use `;` as delimiter:

```json
{
  "file": "{{$files.0.rel_path}}",
  "delimiter": ";",
  "has_headers": true,
  "skip_rows": 3
}
```

Then wire `ok` → `emit_event` with `events: "custom.bank_row"`, `data: "{{$rows}}"`, `split_array: true` to import each row with `finance_create_ledger_row`.

### 2. Auto-detect the uploaded CSV with default comma delimiter

```json
{}
```

### 3. Tab-separated export without headers

```json
{
  "delimiter": "\\t",
  "has_headers": false
}
```

Rows will have keys `col_1`, `col_2`, `col_3`, …

## Tips & Gotchas

- **Column names with spaces or punctuation**: Reference them with double quotes in templates, e.g. `{{$input.item."Data Mov."}}` or `{{csv.rows.0."Total (EUR)"}}`.
- **Duplicate or blank headers**: Blank headers become `col_N`; duplicate headers get `_2`, `_3`, … appended automatically so no data is lost.
- **Inspecting real column names**: Put a breakpoint on `csv_reader` and run **Debug** with a sample CSV—the **Output** tree and `+ Var` picker will show the exact quoted references for every column.
