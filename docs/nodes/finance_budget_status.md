# Budget status (`finance_budget_status`)

Computes current-period spending for your configured budgets (monthly, weekly, yearly, etc.) and flags every budget at or above `threshold_percent`.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `budget_id` | `string` | No | All budgets | Restrict to a single budget UUID. |
| `user_id` | `string` | No | All users | Restrict to this user's personal budgets **plus** shared household budgets. |
| `threshold_percent` | `float` | No | `100` | Percentage of budget limit at or above which a budget is included in `over_threshold` (e.g. `80` for early warnings, `100` for exceeded). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Status | Always | `{ "has_alerts": true, "budgets": [...], "over_threshold": [...] }` |

Each element of `budgets` and `over_threshold` includes:

```json
{
  "budget": { "id": "...", "name": "Groceries", "limit_cents": 50000, "period": "monthly" },
  "spent_cents": 43500,
  "remaining_cents": 6500,
  "percent_used": 87.0,
  "period_start": "2026-05-01",
  "period_end": "2026-05-31"
}
```

## Examples

### 1. Send an early-warning Telegram alert at 80% spend

Trigger on `finance.ledger_row.created` (or a daily cron):

```json
{
  "threshold_percent": 80
}
```

Wire:
1. `finance_budget_status` (`ok`) → `switch` with case `alert`: `$has_alerts == true`
2. `switch` (`alert`) → `openrouter` (format a friendly message from `{{budget_status.over_threshold}}`) → `telegram`

### 2. Check a single budget after recording an expense

```json
{
  "budget_id": "01960000-0000-7000-8000-000000000020",
  "threshold_percent": 100
}
```

## Tips

- Pair with [`deduplicate`](deduplicate.md) (e.g. `scope: "budget_alert_month"`, `ttl_secs: 86400`) if running on every `finance.ledger_row.created` event so you don't get spammed on every subsequent grocery purchase in the same day.
- Ledger rows with `excluded_from_budget: true` are automatically excluded from `spent_cents`.
