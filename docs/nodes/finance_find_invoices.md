# Find invoices (`finance_find_invoices`)

Queries invoices in Caviar Finance by status, provider substring, exact reference, user, category, invoice date, due date range, and amount range.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `status` | `string` | No | Any | One of `"undefined"`, `"unpaid"` (Not Paid), `"partially_paid"`, `"paid"`, `"overdue"`, `"cancelled"`. |
| `provider` | `string` | No | Any | Case-insensitive substring match against `provider`. |
| `reference` | `string` | No | Any | Whole `reference`, ignoring case and surrounding spaces (`"2026"` does not match `"INV-2026-001"`). Blank means no filter. |
| `user_id` | `string` | No | Any | Filter by finance user UUID. |
| `category_id` | `string` | No | Any | Filter by category UUID. |
| `invoice_date` | `string` | No | — | Invoice date equal to `YYYY-MM-DD`. Cannot be combined with the two bounds below. |
| `invoice_date_after` | `string` | No | — | Invoice date on or after `YYYY-MM-DD`. |
| `invoice_date_before` | `string` | No | — | Invoice date on or before `YYYY-MM-DD`. |
| `due_before` | `string` | No | — | Due on or before `YYYY-MM-DD`. |
| `due_after` | `string` | No | — | Due on or after `YYYY-MM-DD`. |
| `min_amount_cents` | `int` | No | — | Minimum `amount_cents` (inclusive). |
| `max_amount_cents` | `int` | No | — | Maximum `amount_cents` (inclusive). |
| `limit` | `int` | No | `100` | Maximum number of invoices to return (positive integer). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Found | At least one invoice matched | `{ "invoices": [...], "count": 3 }` |
| `empty` | None | Zero invoices matched | `{ "invoices": [], "count": 0 }` |

Each item in `invoices` has the standard invoice shape (`id`, `provider`, `reference`, `amount_cents`, `paid_cents`, `currency`, `invoice_date`, `due_date`, `status`, `category_id`, `user_id`, `file_ids`, `allocations`, …).

## Examples

### 1. Daily overdue invoice reminder (cron workflow)

```json
{
  "status": "overdue",
  "limit": 50
}
```

Wire `ok` → `openrouter` (to format a clean summary) → `telegram`, or directly to `emit_event` (`split_array: true`) for per-invoice alerts. Leave `empty` unconnected.

### 2. Find an open invoice matching an incoming bank transaction

Triggered by `finance.ledger_row.created` (`$input` is the new ledger row):

```json
{
  "status": "undefined",
  "provider": "{{$input.merchant}}",
  "min_amount_cents": "{{$input.amount_cents}}",
  "max_amount_cents": "{{$input.amount_cents}}",
  "limit": 5
}
```

New invoices are `undefined` until a payment is linked, so this finds the ones still waiting for their statement. Invoices someone marked **Not Paid** are `unpaid` (or `overdue` once past due): add a second lookup with those statuses if you use them.

Wire `ok` → `switch` (`$count == 1`) → `finance_consolidate_invoice` (match mode) to auto-reconcile exact matches!

### 3. Check if an invoice from a provider due this month already exists

```json
{
  "provider": "EDP",
  "due_after": "2026-05-01",
  "due_before": "2026-05-31"
}
```

### 4. Detect a duplicate before creating an invoice

Look for the same provider, invoice date and reference (here `extract` is the node that read the invoice):

```json
{
  "provider": "{{extract.parsed.provider}}",
  "invoice_date": "{{extract.parsed.invoice_date}}",
  "reference": "{{extract.parsed.reference}}",
  "limit": 1
}
```

Wire `empty` → `finance_create_invoice`, and `ok` → `end` (skip it) or `finance_update_invoice` with `"id": "{{$invoices.0.id}}"`. An empty `reference` is ignored, so an invoice without one is compared by provider and date only.

## Tips

- Every status is searched unless `status` is set, so a cancelled invoice still counts as a duplicate.
- Invoice status lifecycle: new invoices are `undefined`; linking ledger rows makes them `paid` / `partially_paid`, and unlinking every payment returns them to `undefined`. `unpaid` (**Not Paid**) is only set by hand (UI, `finance_create_invoice` or `finance_update_invoice`); `paid` can be too, so a `paid` invoice may have `paid_cents: 0` and no `allocations`.
- `status: "overdue"` is computed dynamically from `unpaid` invoices whose `due_date` is before today; `undefined` invoices never become overdue.
- Combine `min_amount_cents` and `max_amount_cents` with the same value to match an exact amount.
