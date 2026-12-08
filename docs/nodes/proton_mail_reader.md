# Proton Mail reader (`proton_mail_reader`)

Searches recent messages in a Proton Mail mailbox folder through the Proton Mail Bridge HTTP sidecar. Returns message metadata, plain-text body, and attachment descriptors.

Configure the sidecar URL and token under **Settings → Proton Bridge** (`nodes.proton.sidecar_url`, `nodes.proton.sidecar_token`).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `folder` | `string` | No | `"INBOX"` | IMAP folder name. Common folders: `"INBOX"`, `"All Mail"`, `"Sent"`, `"Archive"`, `"Folders/<name>"`, `"Labels/<name>"`. |
| `lookback_hours` | `int` | No | `24` | How many hours back from now to search (must be positive). |
| `sender_filter` | `string` | No | `""` | Case-insensitive substring match against the sender (`From`). |
| `subject_contains` | `string` | No | `""` | Case-insensitive substring match against the subject. |
| `require_pdf` | `bool` | No | `false` | When `true`, only returns messages that have at least one PDF attachment. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Found | At least one message matched | `{ "uid_validity": 12345, "messages": [...], "count": 2 }` |
| `empty` | None | No message matched | `{ "uid_validity": 12345, "messages": [], "count": 0 }` |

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

## Examples

### 1. Poll `All Mail` for invoices with PDFs (paired with `deduplicate` + `emit_event`)

```json
{
  "folder": "All Mail",
  "lookback_hours": 48,
  "require_pdf": true
}
```

Recommended pipeline:
1. `proton_mail_reader` (`ok`) → `deduplicate` with `items: "{{$messages}}"` and `key_path: "message_id"`
2. `deduplicate` (`has_new`) → `emit_event` with `events: "custom.email_pdf"`, `data: "{{$items}}"`, `split_array: true`, `context: { "folder": "All Mail" }`
3. A second workflow subscribed to `custom.email_pdf` handles one email at a time (`proton_mail_download` → `pdf_reader` → `openrouter`).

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

- **Matching `folder` with `proton_mail_download`**: IMAP `uid` values are **folder-specific**. If you search `"All Mail"`, pass `folder: "All Mail"` to `proton_mail_download` as well.
- **Always pair with `deduplicate`**: Using `lookback_hours: 48` on a 15-minute cron gives overlap safety against brief outages—`deduplicate` on `message_id` ensures each email is processed only once.
- **Auth errors**: If Proton Mail Bridge logs out (`401`), this node fails immediately (no retries) and emits `system.proton.auth_error`, which you can subscribe to for a Telegram alert.
- **Network retries**: Uses `default_network` retry policy (3 retries: 30s, 60s, 120s) for transient sidecar errors.
