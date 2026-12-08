# Find packages (`package_find`)

Queries tracked packages by status, `active_only`, tracking number, provider, linked invoice, or finance user.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `status` | `string` | No | Any | `"ordered"`, `"shipped"`, `"in_transit"`, `"out_for_delivery"`, `"delivered"`, or `"cancelled"`. |
| `active_only` | `bool` | No | `false` | When `true`, excludes `delivered` and `cancelled` packages (only returns parcels still on the way). |
| `tracking_id` | `string` | No | Any | Exact tracking number filter. |
| `provider` | `string` | No | Any | Case-insensitive substring match against `provider`. |
| `invoice_id` | `string` | No | Any | Linked invoice UUID. |
| `user_id` | `string` | No | Any | Finance user UUID. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Found | At least one package matched | `{ "packages": [...], "count": 2 }` |
| `empty` | None | Zero packages matched | `{ "packages": [], "count": 0 }` |

## Examples

### 1. Upsert pattern: update if tracking number exists, create otherwise

Right after an LLM extracts `tracking_number` from a shipping email:

```json
{
  "tracking_id": "{{extract.parsed.tracking_number}}"
}
```

- Wire `ok` → `package_update` using `id: "{{$packages.0.id}}"`.
- Wire `empty` → `package_create`.

### 2. Poll every active shipment on a schedule

In a cron workflow running every 6 hours:

```json
{
  "active_only": true
}
```

Wire `ok` → `emit_event` with `events: "custom.check_package"`, `data: "{{$packages}}"`, `split_array: true` to poll each active parcel's tracking status independently.

### 3. Send a morning summary of packages out for delivery

```json
{
  "status": "out_for_delivery"
}
```

Wire `ok` → `telegram` (or `openrouter` → `telegram`).
