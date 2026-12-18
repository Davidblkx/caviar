# Create event (`tickets_create_event`)

Adds a real-world event (concert, trip, film, …) to Caviar Events, optionally with its tickets. Emits `tickets.event.created` (plus `tickets.event.cancelled` when created as cancelled) unless `emit_events` is `false` or suppressed in Debug mode.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `title` | `string` | Yes | — | Event title. |
| `event_date` | `string` | Yes | — | Date, or first day (`YYYY-MM-DD`). |
| `category` | `string` | No | `"other"` | One of `"concert"`, `"festival"`, `"cinema"`, `"theater"`, `"sports"`, `"travel"`, `"conference"`, `"other"`. |
| `status` | `string` | No | `"upcoming"` | `"upcoming"`, `"attended"`, or `"cancelled"`. |
| `start_time` | `string` | No | — | Local start time, strict 24-hour `HH:MM` (`"09:30"`, not `"9:30"`). |
| `end_date` | `string` | No | — | Last day of an event spanning several days; not before `event_date`. |
| `end_time` | `string` | No | — | Local end time (`HH:MM`). For a show ending after midnight, also set `end_date`. |
| `location` | `string` | No | — | Venue or address. |
| `url` | `string` | No | — | Event page (must be `http://` or `https://`). |
| `notes` | `string` | No | — | Free-text notes. |
| `user_id` | `string` | No | `null` (shared) | Finance user UUID. |
| `invoice_id` | `string` | No | — | Linked invoice UUID. |
| `tickets` | `array` | No | `[]` | Tickets to attach, see below. |
| `emit_events` | `bool` | No | `true` | Emit the domain events. |

Each item of `tickets` is a map with a `kind`, an optional `label` and `seat`, and the field its kind needs:

| `kind` | Needs | Shown as |
|---|---|---|
| `"file"` | `file_id`: a stored file, e.g. from [`backup`](backup.md) | Inline PDF or image |
| `"qr"` | `qr_content`: the text to encode | Scannable QR code |
| `"link"` | `url`: an `http(s)` address | Button opening the link |

Empty and `null` fields are ignored. An invalid item fails the node with its index, e.g. `tickets[1]: …`.

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Created | Event saved | Full event object (`id`, `title`, `category`, `status`, `event_date`, `start_time`, `end_date`, `end_time`, `location`, `url`, `notes`, `user_id`, `invoice_id`, `tickets`, `created_at`, `updated_at`). |

## Examples

### 1. Save a concert ticket from a confirmation email

`proton_mail_download` → `backup` → `gemini` (extracts the details) → `tickets_create_event`:

```json
{
  "title": "{{extract.parsed.title}}",
  "category": "concert",
  "event_date": "{{extract.parsed.date}}",
  "start_time": "{{extract.parsed.start_time}}",
  "location": "{{extract.parsed.venue}}",
  "tickets": [
    { "kind": "file", "label": "Ticket PDF", "seat": "{{extract.parsed.seat}}", "file_id": "{{backup.file_ids.0}}" }
  ]
}
```

### 2. A trip with a booking code and a check-in link

```json
{
  "title": "Flight to Porto",
  "category": "travel",
  "event_date": "{{$input.departure_date}}",
  "start_time": "{{$input.departure_time}}",
  "tickets": [
    { "kind": "qr", "label": "Boarding pass", "qr_content": "{{$input.barcode}}" },
    { "kind": "link", "label": "Check-in", "url": "{{$input.checkin_url}}" }
  ]
}
```

## Tips

- Run [`tickets_find_events`](tickets_find_events.md) first when emails may repeat: on `found`, add the ticket with [`tickets_add_ticket`](tickets_add_ticket.md); on `empty`, create the event.
- These are calendar-style events, unrelated to the workflow events sent by [`emit_event`](emit_event.md).
