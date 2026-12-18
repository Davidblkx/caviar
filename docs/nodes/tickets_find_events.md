# Find events (`tickets_find_events`)

Queries events by text, status, category, dates, finance user or linked invoice. Filters combine: an event must match all of them.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `search` | `string` | No | Any | Case-insensitive text in the title, location or notes. |
| `status` | `string` | No | Any | `"upcoming"`, `"attended"`, or `"cancelled"`. |
| `category` | `string` | No | Any | `"concert"`, `"festival"`, `"cinema"`, `"theater"`, `"sports"`, `"travel"`, `"conference"`, `"other"`. |
| `upcoming_only` | `bool` | No | `false` | Only `upcoming` events that are not over (today in your configured timezone), soonest first. |
| `from_date` | `string` | No | Any | Events still running on or after this date (`YYYY-MM-DD`). |
| `to_date` | `string` | No | Any | Events starting on or before this date (`YYYY-MM-DD`). |
| `user_id` | `string` | No | Any | Finance user UUID. |
| `invoice_id` | `string` | No | Any | Linked invoice UUID. |
| `limit` | `int` | No | `20` | Maximum number of events, 1 to 1000. |

Without `upcoming_only`, the latest date comes first.

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `found` | Found | At least one event matched | `{ "events": [...], "first": { ... }, "count": 2 }` |
| `empty` | Empty | No event matched | `{ "events": [], "count": 0 }` |

`count` is the number of events returned, so it never exceeds `limit`.

## Examples

### 1. Avoid duplicates: add to the event if it exists, create it otherwise

```json
{
  "search": "{{extract.parsed.title}}",
  "from_date": "{{extract.parsed.date}}",
  "to_date": "{{extract.parsed.date}}"
}
```

- Wire `found` → [`tickets_add_ticket`](tickets_add_ticket.md) using `event_id: "{{$first.id}}"`.
- Wire `empty` → [`tickets_create_event`](tickets_create_event.md).

### 2. Remind me of what is coming up

In a workflow running every Monday:

```json
{
  "upcoming_only": true,
  "limit": 5
}
```

Wire `found` → `telegram` with a message such as `"Next: {{$first.title}} on {{$first.event_date}}"`.
