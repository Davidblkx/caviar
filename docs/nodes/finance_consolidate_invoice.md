# Consolidate invoice (`finance_consolidate_invoice`)

Settles one or more invoices in **two modes**:
1. **Pay mode** (`invoice_id` + `account_id`) — creates a new ledger row (an `expense`, or a `transfer_out` for credit card bills) and allocates it to the invoice in one transaction.
2. **Match mode** (`ledger_row_id` + `invoice_ids` or `invoice_id`) — links an **existing** `expense` or `transfer_out` ledger row to one or more invoices, allocating each invoice's remaining unpaid amount (or explicit `allocations`). A row without a category takes the category of the invoices, if they all have the same one (invoices without a category are ignored).

Updates invoice status automatically (`partially_paid` or `paid`) and emits `finance.invoice.paid` / `finance.invoice.updated` (unless `emit_events` is `false` or suppressed in Debug mode).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `invoice_id` | `string` | Pay mode (or single-invoice match) | — | Invoice UUID to pay or match. |
| `account_id` | `string` | Pay mode | — | Paying account UUID. |
| `credit_card_id` | `string` | No (Pay mode) | — | Optional credit card UUID used for payment. |
| `date` | `string` | No (Pay mode) | Today | Payment date (`YYYY-MM-DD`). |
| `amount_cents` | `int` | No (Pay mode) | Remaining unpaid amount | Amount to pay in cents (supports partial payments). |
| `description` | `string` | No (Pay mode) | Auto-generated | Ledger row description. |
| `kind` | `string` | No (Pay mode) | `"expense"` | `"expense"`, or `"transfer_out"` for a payment that must not count in budgets or expense totals. |
| `ledger_row_id` | `string` | Match mode | — | Existing ledger row UUID to reconcile against invoice(s). |
| `invoice_ids` | `array` | Match mode (or `invoice_id`) | — | Array of invoice UUIDs to allocate from `ledger_row_id`. |
| `allocations` | `array` or `map` | No (Match mode) | Remaining amount of each invoice | Explicit amounts in cents: either an array aligned with `invoice_ids` (`[2000, 1500]`) or a map (`{ "<invoice_uuid>": 2000 }`). |
| `emit_events` | `bool` | No | `true` | Emit domain events on settlement. |

> If `ledger_row_id` is provided, **Match mode** is used. Otherwise `invoice_id` + `account_id` runs **Pay mode**.

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Settled | Invoice(s) reconciled / paid | `{ "invoices": [<updated invoice objects>], "ledger_row_id": "<uuid>" }` |

## Examples

### 1. Match an imported bank row to a found unpaid invoice (Match mode)

In a workflow triggered by `finance.ledger_row.created` after `finance_find_invoices` found a unique match (`find_inv`):

```json
{
  "ledger_row_id": "{{$input.id}}",
  "invoice_id": "{{find_inv.invoices.0.id}}"
}
```

### 2. Split one bank transfer across two invoices (Match mode + `allocations`)

```json
{
  "ledger_row_id": "{{$input.ledger_row_id}}",
  "invoice_ids": [
    "{{inv_a.id}}",
    "{{inv_b.id}}"
  ],
  "allocations": [3500, 1500]
}
```

### 3. Record an immediate payment from a bank account (Pay mode)

```json
{
  "invoice_id": "{{create_invoice.id}}",
  "account_id": "01960000-0000-7000-8000-000000000001",
  "date": "2026-05-05",
  "description": "Direct debit — {{create_invoice.provider}}"
}
```

Omitting `amount_cents` automatically pays the invoice's full remaining balance (`amount_cents - paid_cents`).

### 4. Pay a credit card bill without counting it twice (Pay mode)

The purchases on the card are already expenses, so the bill itself is a transfer:

```json
{
  "invoice_id": "{{card_bill.id}}",
  "account_id": "01960000-0000-7000-8000-000000000001",
  "kind": "transfer_out"
}
```

## Tips & Gotchas

- **Over-allocation guard**: Caviar rejects allocations that exceed an invoice's remaining balance or the ledger row's unallocated amount.
- **Already-paid invoices**: Trying to match an invoice with `0` remaining balance fails the step—filter with `status: "undefined"` (or `unpaid` / `partially_paid`) in `finance_find_invoices` first.
