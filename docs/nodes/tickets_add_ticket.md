# Add ticket to event (`tickets_add_ticket`)

Attaches a ticket (a stored file, a QR code or a link) to an existing event, after the ones it already has. Emits `tickets.ticket.added` (unless `emit_events` is `false` or suppressed in Debug mode).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `event_id` | `string` | Yes | — | Event UUID. |
| `kind` | `string` | Yes | — | `"file"`, `"qr"`, or `"link"`. |
| `label` | `string` | No | — | Name shown for the ticket (e.g. `"VIP Pass"`, `"Main Gate"`). |
| `seat` | `string` | No | — | Seat, section or row. |
| `file_id` | `string` | For `file` | — | Stored file UUID, e.g. from [`backup`](backup.md). |
| `qr_content` | `string` | For `qr` | — | Text to encode in the QR code. |
| `url` | `string` | For `link` | — | Ticket address (must be `http://` or `https://`). |
| `emit_events` | `bool` | No | `true` | Emit `tickets.ticket.added`. |

Fields that belong to another kind are ignored.

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Added | Ticket saved | Full ticket object (`id`, `event_id`, `kind`, `label`, `seat`, `file_id`, `file_name`, `file_mime_type`, `qr_content`, `url`, `position`, `created_at`, `updated_at`). |
| `not_found` | Not found | No event with that `event_id` exists | `{ "event_id": "<requested id>" }` |

A missing required field or a `file_id` that does not exist fails the node.

## Examples

### 1. Attach a PDF saved earlier in the workflow

After `tickets_find_events` matched the event and `backup` stored the attachment:

```json
{
  "event_id": "{{find_event.first.id}}",
  "kind": "file",
  "label": "Ticket PDF",
  "file_id": "{{backup.file_ids.0}}"
}
```

### 2. Attach a QR code

```json
{
  "event_id": "{{$input.event_id}}",
  "kind": "qr",
  "label": "Entrance",
  "seat": "{{extract.parsed.seat}}",
  "qr_content": "{{extract.parsed.ticket_code}}"
}
```

## Tips

- When the event is created in the same workflow, pass its tickets to [`tickets_create_event`](tickets_create_event.md) directly.
- `qr_content` must be the exact text the venue's own code contains; a booking reference alone may not scan at the door.
