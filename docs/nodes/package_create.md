# Create package (`package_create`)

Starts tracking a package in Caviar Packages, optionally linked to an invoice and finance user. Emits `packages.package.created` (unless `emit_events` is `false` or suppressed in Debug mode).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `description` | `string` | Yes | — | What was ordered (e.g. `"USB-C dock"`). |
| `provider` | `string` | Yes | — | Shop or carrier (e.g. `"Amazon ES"`, `"DHL"`, `"CTT"`). |
| `tracking_id` | `string` | No | — | Carrier tracking number. |
| `url` | `string` | No | — | Tracking page URL (must be `http://` or `https://`). |
| `status` | `string` | No | `"ordered"` | One of `"ordered"`, `"shipped"`, `"in_transit"`, `"out_for_delivery"`, `"delivered"`, `"cancelled"`. |
| `invoice_id` | `string` | No | — | Optional linked invoice UUID. |
| `user_id` | `string` | No | `null` (shared) | Finance user UUID. |
| `expected_delivery` | `string` | No | — | Expected delivery date (`YYYY-MM-DD`). |
| `notes` | `string` | No | — | Free-text notes (order number, pickup locker, etc.). |
| `emit_events` | `bool` | No | `true` | Emit `packages.package.created`. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Created | Package saved | Full package object (`id`, `description`, `provider`, `tracking_id`, `url`, `status`, `invoice_id`, `user_id`, `expected_delivery`, `delivered_at`, `notes`, `created_at`, `updated_at`). |

## Examples

### 1. Create a tracked package from an LLM-parsed shipping email

```json
{
  "description": "{{extract.parsed.item_summary}}",
  "provider": "{{extract.parsed.carrier ?? extract.parsed.shop}}",
  "tracking_id": "{{extract.parsed.tracking_number}}",
  "url": "{{extract.parsed.tracking_url}}",
  "status": "shipped",
  "expected_delivery": "{{extract.parsed.expected_delivery}}",
  "notes": "From email: {{$input.item.subject}}"
}
```

### 2. Link a package to an invoice just created earlier in the same workflow

```json
{
  "description": "{{create_invoice.description}}",
  "provider": "{{create_invoice.provider}}",
  "invoice_id": "{{create_invoice.id}}",
  "status": "ordered"
}
```

## Tips

- Before calling `package_create` on shipping update emails, run [`package_find`](package_find.md) by `tracking_id`: if `ok`, call [`package_update`](package_update.md) instead of creating a duplicate package; if `empty`, call `package_create`.
- Only `http://` and `https://` URLs are accepted in `url`.
