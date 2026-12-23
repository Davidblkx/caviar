# Find ledger rows (`finance_find_ledger_rows`)

Queries ledger rows by account, credit card, category, user, kind, and inclusive date range, and returns both the matching `rows` and their summed `total_cents`.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `account_id` | `string` | No | Any | Account UUID. |
| `credit_card_id` | `string` | No | Any | Credit card UUID. |
| `category_id` | `string` | No | Any | Category UUID. |
| `user_id` | `string` | No | Any | Finance user UUID. |
| `kind` | `string` | No | Any | `"expense"`, `"income"`, `"transfer_out"` or `"transfer_in"`. |
| `date_from` | `string` | No | — | Start date (`YYYY-MM-DD`, inclusive). |
| `date_to` | `string` | No | — | End date (`YYYY-MM-DD`, inclusive). |
| `limit` | `int` | No | `100` | Maximum rows returned (positive integer). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Found | At least one row matched | `{ "rows": [...], "count": 14, "total_cents": 64250 }` |
| `empty` | None | Zero rows matched | `{ "rows": [], "count": 0, "total_cents": 0 }` |

## Examples

### 1. Monthly spending summary for one category

```json
{
  "kind": "expense",
  "category_id": "01960000-0000-7000-8000-000000000010",
  "date_from": "2026-05-01",
  "date_to": "2026-05-31",
  "limit": 500
}
```

Wire `ok` → `telegram` or `openrouter` using `{{$count}}` and `{{$total_cents}}`.

### 2. List recent credit card transactions for a weekly digest

```json
{
  "credit_card_id": "01960000-0000-7000-8000-000000000005",
  "date_from": "{{$input.week_start}}",
  "date_to": "{{$input.week_end}}"
}
```

## Tips

- `total_cents` sums the `amount_cents` of the returned rows (capped by `limit`—increase `limit` if you expect more than 100 rows in the period).
- With `kind` set, `total_cents` sums every returned row, transfers included. With `kind` unset, transfers are still in `rows` and `count`, but `total_cents` leaves them out so that they don't inflate spending.
- With `kind` unset, expenses and income are still added together (all rows store positive cents). Filter by `kind: "expense"` or `kind: "income"` for meaningful totals.
