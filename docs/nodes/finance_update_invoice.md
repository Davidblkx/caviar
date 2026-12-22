# Update invoice (`finance_update_invoice`)

Updates only the fields you provide on an existing invoice; omitted fields stay unchanged. Emits `finance.invoice.updated`, or `finance.invoice.paid` when `status` changes to `"paid"` (unless `emit_events` is `false` or suppressed in Debug mode).

To record payments, use [`finance_consolidate_invoice`](finance_consolidate_invoice.md)—`status` here only accepts `"undefined"`, `"unpaid"` (Not Paid), `"paid"` (without recording a payment) or `"cancelled"`, and only while the invoice has no linked payment (otherwise the step fails with a conflict).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `id` | `string` | Yes | — | Invoice UUID. |
| `provider` | `string` | No | Keep existing | Updated provider name. |
| `amount_cents` | `int` | No | Keep existing | Updated total in cents. |
| `invoice_date` | `string` | No | Keep existing | `YYYY-MM-DD`. |
| `due_date` | `string` | No | Keep existing | `YYYY-MM-DD`. |
| `status` | `string` | No | Keep existing | `"undefined"`, `"unpaid"` (Not Paid; becomes `overdue` past the due date), `"paid"` (sets `paid_at` to now unless it was already paid; any other status clears it) or `"cancelled"`. Setting `partially_paid`/`overdue` directly is rejected, as is any change while payments are linked. |
| `category_id` | `string` | No | Keep existing | Category UUID, or `""` to clear. |
| `user_id` | `string` | No | Keep existing | Finance user UUID, or `""` to make shared. |
| `description` | `string` | No | Keep existing | Updated description. |
| `reference` | `string` | No | Keep existing | Updated invoice reference. |
| `file_ids` | `array` | No | Keep existing | Replaces the invoice's attached `file_ids` list. |
| `emit_events` | `bool` | No | `true` | Emit `finance.invoice.updated` / `finance.invoice.paid`. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Updated | Invoice existed and was updated | Full updated invoice object (`id`, `provider`, `amount_cents`, `paid_cents`, `status`, `allocations`, …). |
| `not_found` | Not found | No invoice with that `id` exists | `{ "id": "<requested id>" }` |

## Examples

### 1. Assign a category after a person picks one via `await_input`

```json
{
  "id": "{{$input.id}}",
  "category_id": "{{pick_category.category_id}}"
}
```

### 2. Cancel a duplicate or voided invoice

```json
{
  "id": "{{find_inv.invoices.0.id}}",
  "status": "cancelled",
  "description": "Voided by credit note"
}
```

### 3. Attach a newly backed-up PDF to an existing invoice

```json
{
  "id": "{{$input.invoice_id}}",
  "file_ids": "{{backup.file_ids}}"
}
```

## Tips

- Passing `""` for `category_id` or `user_id` clears the field (sets it to `null`), whereas omitting the input altogether leaves the existing value untouched.
- Note that `file_ids` **replaces** the full list on the invoice.
