# Update package (`package_update`)

Updates only the specified fields of an existing tracked package; omitted fields are kept unchanged.

When `status` transitions to `"delivered"`, Caviar automatically sets `delivered_at` (to now unless you provide an explicit RFC 3339 timestamp) and emits `packages.package.delivered` in addition to `packages.package.updated` (unless `emit_events` is `false` or suppressed in Debug mode).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `id` | `string` | Yes | — | Package UUID. |
| `description` | `string` | No | Keep existing | Updated description. |
| `provider` | `string` | No | Keep existing | Updated shop or carrier. |
| `tracking_id` | `string` | No | Keep existing | Updated tracking number. |
| `url` | `string` | No | Keep existing | Updated `http(s)` tracking page URL. |
| `status` | `string` | No | Keep existing | `"ordered"`, `"shipped"`, `"in_transit"`, `"out_for_delivery"`, `"delivered"`, or `"cancelled"`. |
| `expected_delivery` | `string` | No | Keep existing | `YYYY-MM-DD`, or `""` to clear. |
| `delivered_at` | `string` | No | Auto-set on `delivered` | Explicit RFC 3339 timestamp (e.g. `"2026-05-06T14:22:00Z"`). |
| `notes` | `string` | No | Keep existing | Updated notes. |
| `emit_events` | `bool` | No | `true` | Emit package domain events. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Updated | Package updated | Full updated package object (`id`, `description`, `provider`, `tracking_id`, `url`, `status`, `invoice_id`, `user_id`, `expected_delivery`, `delivered_at`, `notes`, `created_at`, `updated_at`). |
| `not_found` | Not found | No package with that `id` exists | `{ "id": "<requested id>" }` |

## Examples

### 1. Update status from a carrier email or tracking API

After `package_find` located the existing package by `tracking_id`:

```json
{
  "id": "{{find_pkg.packages.0.id}}",
  "status": "{{extract.parsed.status}}",
  "expected_delivery": "{{extract.parsed.expected_delivery}}",
  "notes": "Latest update: {{extract.parsed.latest_event}}"
}
```

### 2. Mark a package delivered and trigger delivery alerts

```json
{
  "id": "{{$input.package_id}}",
  "status": "delivered"
}
```

Any active workflow subscribed to `packages.package.delivered` (for instance, sending a Telegram alert) will fire automatically.

## Tips

- You can pair `packages.package.delivered` with a `telegram` workflow to get instant delivery notifications whenever any workflow or UI action marks a parcel delivered.
