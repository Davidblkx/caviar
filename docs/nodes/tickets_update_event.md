# Update event (`tickets_update_event`)

Updates only the given fields of an existing event. Omitted fields and all attached tickets are kept.

Emits `tickets.event.updated`, plus `tickets.event.cancelled` when the status changes to `"cancelled"` (unless `emit_events` is `false` or suppressed in Debug mode).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `id` | `string` | Yes | — | Event UUID. |
| `title` | `string` | No | Keep existing | Event title. |
| `category` | `string` | No | Keep existing | One of `"concert"`, `"festival"`, `"cinema"`, `"theater"`, `"sports"`, `"travel"`, `"conference"`, `"other"`. |
| `status` | `string` | No | Keep existing | `"upcoming"`, `"attended"`, or `"cancelled"`. |
| `event_date` | `string` | No | Keep existing | `YYYY-MM-DD`. |
| `start_time` | `string` | No | Keep existing | `HH:MM`, or `""` to clear. |
| `end_date` | `string` | No | Keep existing | `YYYY-MM-DD`, or `""` to clear. |
| `end_time` | `string` | No | Keep existing | `HH:MM`, or `""` to clear. |
| `location` | `string` | No | Keep existing | Venue or address, or `""` to clear. |
| `url` | `string` | No | Keep existing | `http(s)` event page, or `""` to clear. |
| `notes` | `string` | No | Keep existing | Notes, or `""` to clear. |
| `user_id` | `string` | No | Keep existing | Finance user UUID, or `""` for shared. |
| `invoice_id` | `string` | No | Keep existing | Invoice UUID, or `""` to unlink. |
| `emit_events` | `bool` | No | `true` | Emit the domain events. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Updated | Event updated | Full updated event object (`id`, `title`, `category`, `status`, `event_date`, `start_time`, `end_date`, `end_time`, `location`, `url`, `notes`, `user_id`, `invoice_id`, `tickets`, `created_at`, `updated_at`). |
| `not_found` | Not found | No event with that `id` exists | `{ "id": "<requested id>" }` |

## Examples

### 1. Move a postponed event found earlier

```json
{
  "id": "{{find_event.first.id}}",
  "event_date": "{{extract.parsed.new_date}}",
  "notes": "Postponed: {{$input.item.subject}}"
}
```

### 2. Cancel an event

```json
{
  "id": "{{$input.event_id}}",
  "status": "cancelled"
}
```

Active workflows subscribed to `tickets.event.cancelled` (for instance, a Telegram alert) run automatically.

## Tips

- To attach another ticket, use [`tickets_add_ticket`](tickets_add_ticket.md).
- The dates and times are checked together after the change: moving `event_date` past the existing `end_date` fails unless `end_date` is changed or cleared too.
