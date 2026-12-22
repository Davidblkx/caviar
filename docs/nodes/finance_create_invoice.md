# Create invoice (`finance_create_invoice`)

Records a new invoice in Caviar Finance and emits `finance.invoice.created` (unless `emit_events` is `false` or suppressed in Debug mode).

If `category_id` is omitted, Caviar automatically matches `provider` against your **Provider Mappings** in Finance settings.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `provider` | `string` | Yes | — | Who issued the invoice (e.g. `"EDP Comercial"`). |
| `amount_cents` | `int` | Yes | — | Total amount in integer cents (e.g. `4990` for `49.90`, or `{{to_cents(extract.parsed.total)}}`). |
| `invoice_date` | `string` | No | Today (configured timezone) | Issue date in `YYYY-MM-DD` format. |
| `due_date` | `string` | No | `invoice_date` | Due date in `YYYY-MM-DD` format. |
| `status` | `string` | No | `"undefined"` | Initial manual status: `"undefined"`, `"unpaid"` (Not Paid; becomes `overdue` past `due_date`), `"paid"` (received after it was already paid; sets `paid_at` to now) or `"cancelled"`. Setting `partially_paid`/`overdue` is rejected: they follow from payments and dates. |
| `currency` | `string` | No | `general.default_currency` | 3-letter ISO currency code (e.g. `"EUR"`). |
| `reference` | `string` | No | — | Invoice number or reference. |
| `description` | `string` | No | — | Short description of what the invoice covers. |
| `category_id` | `string` | No | Provider mapping lookup | Explicit category UUID. |
| `user_id` | `string` | No | `null` (shared) | Finance user UUID (`null` = household shared). |
| `file_ids` | `array` | No | `[]` | Array of stored file UUIDs (typically `{{backup.file_ids}}`). |
| `emit_events` | `bool` | No | `true` | Emit `finance.invoice.created` on save. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Created | Invoice created | Full invoice object (`id`, `provider`, `reference`, `description`, `amount_cents`, `paid_cents`, `currency`, `invoice_date`, `due_date`, `paid_at`, `status` (as set by the `status` input, or `"overdue"` when it is `"unpaid"` and already past `due_date`), `category_id`, `user_id`, `file_ids`, `allocations`, `created_at`, `updated_at`). |

## Examples

### 1. Create an invoice from `openrouter` + `backup`

```json
{
  "provider": "{{extract.parsed.provider}}",
  "amount_cents": "{{to_cents(extract.parsed.total)}}",
  "invoice_date": "{{extract.parsed.invoice_date}}",
  "due_date": "{{extract.parsed.due_date ?? extract.parsed.invoice_date}}",
  "reference": "{{extract.parsed.reference}}",
  "description": "{{extract.parsed.description}}",
  "file_ids": "{{backup.file_ids}}"
}
```

Because `category_id` is omitted, Caviar automatically assigns the category configured for `extract.parsed.provider`.

### 2. Create an invoice with an explicit category and user

```json
{
  "provider": "Vodafone",
  "amount_cents": 3890,
  "currency": "EUR",
  "invoice_date": "2026-05-01",
  "due_date": "2026-05-20",
  "category_id": "{{lookup_cat.category_id}}",
  "user_id": "01960000-0000-7000-8000-000000000002"
}
```

### 3. Mark the invoice as Not Paid only when it is not due yet

```json
{
  "provider": "{{extract.parsed.provider}}",
  "amount_cents": "{{to_cents(extract.parsed.total)}}",
  "due_date": "{{extract.parsed.due_date}}",
  "status": "{{if(is_after_today(extract.parsed.due_date ?? today()), \"unpaid\", \"undefined\")}}"
}
```

`?? today()` covers invoices without a due date, which stay `"undefined"`. No `finance_update_invoice` step is needed after creation.

## Tips & Gotchas

- **Already-paid invoices**: `"status": "paid"` records no payment (`paid_cents` stays `0`). Link the bank debit later with [`finance_consolidate_invoice`](finance_consolidate_invoice.md) or from the Invoices table. Creating it emits only `finance.invoice.created`, not `finance.invoice.paid`.
- **Always use cents**: `49.90` must be passed as `4990`. Use `{{to_cents($total)}}` to safely convert decimal strings or floats without floating-point rounding bugs.
- **Attach PDFs via `backup` first**: Passing raw workspace filenames to `file_ids` will fail—run [`backup`](backup.md) first and pass `{{backup.file_ids}}`.
- **Debug runs**: This node **does** insert the invoice into SQLite during Debug runs (while suppressing `finance.invoice.created` when **Suppress emitted events** is checked).
