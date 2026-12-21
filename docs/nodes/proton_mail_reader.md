# Proton Mail reader (`proton_mail_reader`)

Searches recent messages in a Proton Mail mailbox folder through the Proton Mail Bridge HTTP sidecar. Returns message metadata, plain-text body, and attachment descriptors.

Configure the sidecar URL and token under **Settings → Proton Bridge** (`nodes.proton.sidecar_url`, `nodes.proton.sidecar_token`).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `folder` | `string` | No | `"INBOX"` | IMAP folder name. Common folders: `"INBOX"`, `"All Mail"`, `"Sent"`, `"Archive"`, `"Folders/<name>"`, `"Labels/<name>"`. |
| `lookback_hours` | `int` | No | `24` | How many hours back from now to search (must be positive). Workflow Studio also accepts whole-hour durations such as `12h`, `3d`, `1w` or `2d 12h`, stored as integer hours. |
| `sender_filter` | `string` | No | `""` | Case-insensitive substring match against the sender (`From`). |
| `subject_contains` | `string` | No | `""` | Case-insensitive substring match against the subject. |
| `require_pdf` | `bool` | No | `false` | When `true`, only returns messages that have at least one PDF attachment. |
| `skip_seen` | `bool` | No | `false` | When `true`, leaves out emails this workflow already got from a previous run. See [Skipping seen emails](#skipping-seen-emails). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Found | At least one message matched | `{ "folder": "INBOX", "uid_validity": 12345, "messages": [...], "count": 2, "skipped_count": 0 }` |
| `empty` | None | No message matched, or all were already seen | `{ "folder": "INBOX", "uid_validity": 12345, "messages": [], "count": 0, "skipped_count": 3 }` |

`folder` is the folder that was searched, for `proton_mail_download`. `skipped_count` is the number of matching emails left out by `skip_seen` (`0` when it is off).

Each element of `messages` has:

```json
{
  "uid": 412,
  "message_id": "<abc123@edp.pt>",
  "from": "EDP Comercial <faturas@edp.pt>",
  "subject": "A sua fatura de Maio",
  "date": "2026-05-02T09:15:00Z",
  "body_text": "Olá, segue em anexo a sua fatura...",
  "attachments": [
    {
      "index": 0,
      "filename": "fatura_maio.pdf",
      "content_type": "application/pdf",
      "size_bytes": 84120
    }
  ]
}
```

## Skipping seen emails

With `skip_seen: true` the node remembers the emails it returns and leaves them out of later runs of the same workflow, so a polling workflow needs no separate `deduplicate` node.

- **Per workflow**: each workflow has its own cache (scope `proton_reader:<workflow_id>`), shared by all of its reader nodes and deleted with the workflow.
- **Identity**: emails are recognized by `message_id`, or by `uid_validity` and `uid` when they have none.
- **Expiry**: an email is remembered for twice `lookback_hours`, and at least 30 days. Expired entries are removed on the next run.
- **Recorded when read**: an email counts as seen as soon as this node returns it, even if a later node fails. Retry the failed job, or clear the cache, to process it again.
- **Debug runs**: with **Bypass deduplicate** on (the default in Studio), every email is returned and nothing is remembered.
- **Clearing**: **Settings → Proton Bridge → Seen emails cache** shows and clears the cache of each workflow.

## Examples

### 1. Poll `All Mail` for new invoices with PDFs

```json
{
  "folder": "All Mail",
  "lookback_hours": 48,
  "require_pdf": true,
  "skip_seen": true
}
```

Recommended pipeline:
1. `proton_mail_reader` (`ok`) → `emit_event` with `events: "custom.email_pdf"`, `data: "{{$messages}}"`, `split_array: true`, `context: { "folder": "{{$folder}}" }`
2. A second workflow subscribed to `custom.email_pdf` handles one email at a time (`proton_mail_download` → `pdf_reader` → `openrouter`).

### 2. Fetch recent shipping emails from a specific carrier

```json
{
  "folder": "INBOX",
  "lookback_hours": 72,
  "sender_filter": "dhl",
  "subject_contains": "shipment",
  "require_pdf": false
}
```

### 3. Scan everything from the last 24 hours for LLM triage

```json
{
  "folder": "All Mail",
  "lookback_hours": 24
}
```

## Tips & Gotchas

- **Matching `folder` with `proton_mail_download`**: IMAP `uid` values are **folder-specific**. If you search `"All Mail"`, pass the same folder to `proton_mail_download`, e.g. `folder: "{{reader.folder}}"` (with the id of this node).
- **Overlap runs and skip seen emails**: Using `lookback_hours: 48` on a 15-minute cron gives overlap safety against brief outages; `skip_seen` ensures each email is processed only once. Use [`deduplicate`](deduplicate.md) on `message_id` instead when several workflows must share what was seen.
- **Auth errors**: If Proton Mail Bridge logs out (`401`), this node fails immediately (no retries) and emits `system.proton.auth_error`, which you can subscribe to for a Telegram alert.
- **Network retries**: Uses `default_network` retry policy (3 retries: 30s, 60s, 120s) for transient sidecar errors.
