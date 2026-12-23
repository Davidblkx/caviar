# Create ledger row (`finance_create_ledger_row`)

Records an `expense`, `income`, `transfer_out` or `transfer_in` movement in Caviar Finance and emits `finance.ledger_row.created` (unless `emit_events` is `false` or suppressed in Debug mode).

- Without `category_id`, Caviar automatically looks up a category from your **Provider Mappings** (trying `merchant` first, then `description`).
- With `external_fingerprint`, importing the same bank transaction twice for the same `account_id` cleanly takes the `duplicate` branch instead of creating a duplicate row.
- Use `transfer_out` and `transfer_in` for money moved between your own accounts, such as paying a credit card bill from a bank account. Transfers are listed in the ledger but count in no budget and in none of the Overview's income, expenses and net.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `kind` | `string` | Yes | — | `"expense"`, `"income"`, `"transfer_out"` or `"transfer_in"`. |
| `amount_cents` | `int` | Yes | — | **Positive** amount in cents (even for expenses—direction is controlled by `kind`). |
| `account_id` | `string` | Yes | — | Account UUID from Finance → Accounts & Cards. |
| `date` | `string` | Yes | — | Transaction date (`YYYY-MM-DD`). |
| `description` | `string` | Yes | — | Movement description (e.g. bank statement text). |
| `merchant` | `string` | No | — | Clean merchant/payee name. |
| `notes` | `string` | No | — | Extra notes. |
| `currency` | `string` | No | `general.default_currency` | 3-letter ISO currency code. |
| `credit_card_id` | `string` | No | — | Optional credit card UUID. |
| `category_id` | `string` | No | Provider mapping lookup | Explicit category UUID. |
| `user_id` | `string` | No | `null` (shared) | Finance user UUID. |
| `external_fingerprint` | `string` | No | — | Idempotency key, unique per `account_id` (e.g. `date|amount|description` or bank transaction ID). |
| `excluded_from_budget` | `bool` | No | `false` | Set `true` for one-offs or reimbursements that shouldn't count toward budgets. Transfers never do. |
| `emit_events` | `bool` | No | `true` | Emit `finance.ledger_row.created`. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `created` | Created | New row inserted | Full ledger row object (`id`, `kind`, `amount_cents`, `allocated_cents`, `currency`, `date`, `description`, `merchant`, `notes`, `account_id`, `credit_card_id`, `category_id`, `user_id`, `external_fingerprint`, `excluded_from_budget`, `linked_invoice_ids`, `created_at`, `updated_at`). |
| `duplicate` | Duplicate | Row with the same `(account_id, external_fingerprint)` already existed | The **existing** ledger row object (same shape). |

## Examples

### 1. Import a bank CSV row safely with fingerprint deduplication

Inside a workflow subscribed to `custom.bank_row` (after a `transform` node computed `kind`, positive `amount_cents`, and `fingerprint`):

```json
{
  "kind": "{{norm.kind}}",
  "amount_cents": "{{norm.amount_cents}}",
  "account_id": "{{$input.context.account_id}}",
  "date": "{{norm.date}}",
  "description": "{{$input.item.Description}}",
  "merchant": "{{norm.merchant}}",
  "external_fingerprint": "{{norm.fingerprint}}"
}
```

- Wire `created` → check for matching unpaid invoices (`finance_find_invoices`) or check budgets (`finance_budget_status`).
- Leave `duplicate` unconnected so re-uploading an overlapping monthly statement is completely idempotent!

### 2. Record a manual cash expense excluded from budgets

```json
{
  "kind": "expense",
  "amount_cents": 2500,
  "account_id": "01960000-0000-7000-8000-000000000001",
  "date": "2026-05-03",
  "description": "Shared dinner advance (reimbursed)",
  "excluded_from_budget": true
}
```

## Tips & Gotchas

- **`amount_cents` must always be positive**: If your bank CSV has negative expenses like `"-49,90"`, branch or transform on `to_cents($Amount) < 0` to set `kind: "expense"` and negate the cents (`-to_cents($Amount)`).
- **Per-account uniqueness**: `external_fingerprint` is unique per `account_id`, not globally. Always set `external_fingerprint` for automated imports.
