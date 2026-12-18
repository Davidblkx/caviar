# Emit event (`emit_event`)

Emits one or more `custom.*` events inside the same SQLite transaction as the step. Every **active** workflow subscribed to that event starts a new job.

With `split_array: true`, `emit_event` fans out an array into **one event per item**—this is the standard way in Caviar to loop over a list (such as emails returned by `proton_mail_reader` or rows returned by `csv_reader`).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `events` | `string` or `array` | Yes | — | Single event name (`"custom.email_new"`) or array of names (`["custom.a", "custom.b"]`). Must start with `custom.`. |
| `data` | `any` | No | `{}` | Event payload. Must be an **array** when `split_array` is `true`. |
| `split_array` | `bool` | No | `false` | When `true`, emits one event per element of `data` with payload `{ item, index, total, context }`. |
| `context` | `map` | No | `{}` | Extra shared metadata attached to every split payload under `context` (only used when `split_array` is `true`). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Emitted | At least one event was emitted | `{ "emitted_count": 3 }` |
| `empty` | Empty | `split_array: true` and `data` was `[]` | `{ "emitted_count": 0 }` |

## Examples

### 1. Fan out new emails to a per-email worker workflow (most common pattern)

In your **poller workflow** (`proton_mail_reader` → `deduplicate` → `emit_event`):

```json
{
  "events": "custom.email_to_triage",
  "data": "{{$items}}",
  "split_array": true,
  "context": {
    "folder": "All Mail"
  }
}
```

If `deduplicate` found 3 unseen emails, Caviar spawns 3 independent jobs of every active workflow subscribed to `custom.email_to_triage`. Each spawned job receives this `$input`:

```json
{
  "item": {
    "uid": 412,
    "message_id": "<abc@provider.com>",
    "from": "billing@edp.pt",
    "subject": "Your May invoice",
    "date": "2026-05-02T09:15:00Z",
    "body_text": "...",
    "attachments": [{ "index": 0, "filename": "fatura.pdf", "content_type": "application/pdf" }]
  },
  "index": 0,
  "total": 3,
  "context": {
    "folder": "All Mail"
  }
}
```

In the subscriber workflow, reference `{{$input.item.uid}}`, `{{$input.item.subject}}`, and `{{$input.context.folder}}`.

### 2. Fan out CSV bank rows to an importer workflow

After `csv_reader`:

```json
{
  "events": "custom.bank_row",
  "data": "{{$rows}}",
  "split_array": true,
  "context": {
    "account_id": "01960000-0000-7000-8000-000000000001",
    "source_file": "{{$file}}"
  }
}
```

### 3. Emit a single notification event to multiple subscribers

```json
{
  "events": ["custom.monthly_audit_done", "custom.notify_summary"],
  "data": {
    "checked_invoices": "{{find_overdue.count}}",
    "run_id": "{{$job.id}}"
  }
}
```

## Tips & Gotchas

- **Loop protection**: Caviar tracks the event chain lineage and `engine.max_event_depth` (default `5`). A workflow can never trigger itself directly or in a cycle (`A → B → A`), while sibling fan-out (`1 → 50` items) works freely.
- **Event names**: Only `custom.*` names are allowed. `system.*`, `finance.*`, `packages.*`, and `tickets.*` are reserved for Caviar itself.
- **Debug runs**: When **Suppress emitted events** is checked (default), `emit_event` does **not** spawn downstream workflows; instead, every payload it would have emitted appears in the **Suppressed Events** tab of the Studio Debug panel.
