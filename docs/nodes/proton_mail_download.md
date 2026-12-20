# Proton Mail download (`proton_mail_download`)

Downloads attachments of a single Proton Mail message (by IMAP `uid`) into the current job workspace so downstream nodes like `pdf_reader`, `csv_reader`, or `backup` can process them.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `folder` | `string` | No | `"INBOX"` | IMAP folder where the `uid` lives. **Must match** the `folder` used in `proton_mail_reader`, which outputs it: `{{reader.folder}}`. |
| `uid` | `int` | Yes | — | IMAP UID of the message (e.g. `{{$input.item.uid}}` or `{{fetch.messages.0.uid}}`). |
| `attachments` | `array` | Recommended | — | The message's `attachments` array from `proton_mail_reader` (e.g. `{{$input.item.attachments}}`). |
| `all` | `bool` | No | `true` | Download every attachment listed in `attachments` (filtered by `extensions` if set). |
| `attachment_indices` | `array` | Alternative | — | Explicit zero-based indices to download, e.g. `[0]` or `[0, 2]` (use if not passing `attachments`). |
| `extensions` | `array` | No | `[]` (all) | Only download files ending with these extensions (case-insensitive), e.g. `[".pdf"]` or `[".pdf", ".csv"]`. |

> Provide either `attachments` (with `all: true`) **or** `attachment_indices`.

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Downloaded | Attachments saved into workspace (even if `count` is `0` after extension filtering) | `{ "files": [{ "filename": "fatura.pdf", "rel_path": "fatura.pdf", "content_type": "application/pdf", "size_bytes": 84120 }], "count": 1 }` |

## Examples

### 1. Download only PDF attachments from an event-fanned email

Inside a workflow subscribed to `custom.email_pdf` (emitted with `split_array: true` and `context: { "folder": "All Mail" }`):

```json
{
  "folder": "{{$input.context.folder}}",
  "uid": "{{$input.item.uid}}",
  "attachments": "{{$input.item.attachments}}",
  "extensions": [".pdf"]
}
```

Wire `ok` → `pdf_reader` (which automatically reads every `.pdf` saved in the workspace).

### 2. Download all attachments of the first matching email in the same workflow

```json
{
  "folder": "{{fetch_mail.folder}}",
  "uid": "{{fetch_mail.messages.0.uid}}",
  "attachments": "{{fetch_mail.messages.0.attachments}}"
}
```

### 3. Download a specific attachment index directly

```json
{
  "folder": "All Mail",
  "uid": "{{$uid}}",
  "attachment_indices": [0]
}
```

## Tips & Gotchas

- **Folder mismatch**: If `proton_mail_reader` fetched from `"All Mail"` and you leave `folder` as `"INBOX"`, the sidecar will download the wrong email or return 404. Always pass the same folder: in the same workflow, `"folder": "{{reader.folder}}"` (with the id of your reader node) always matches.
- **Filename collisions**: Duplicate filenames in the same message are automatically deduplicated in the workspace as `invoice.pdf`, `invoice-2.pdf`, etc.
- **Permanent storage**: Downloaded files live only in the job's temporary workspace until you run a [`backup`](backup.md) node.
- **Auth & retries**: `401` emits `system.proton.auth_error` without retrying; network/5xx errors retry with `default_network` backoff.
