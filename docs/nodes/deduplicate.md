# Deduplicate (`deduplicate`)

Checks keys against Caviar's persistent `dedup_keys` table so the same email, webhook, or record is only processed once across runs. Keys are recorded immediately when this node executes.

`deduplicate` works in **two mutually exclusive modes**:
1. **Array mode** (`items` + `key_path`) — filters an array down to only unseen items. Ideal right after `proton_mail_reader` or `csv_reader`.
2. **Single-item mode** (`key`) — checks one key and branches to `new` or `duplicate`. Ideal inside an event-triggered or webhook workflow.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `scope` | `string` | No | Current workflow's UUID | Namespace for keys. Set an explicit name (e.g. `"proton_inbox"`) if multiple workflows should share the same seen-list, or to find keys easily in **Settings → Dedup**. |
| `key` | `string` | Single mode | — | Single-item mode: the unique key to check (string or number). |
| `items` | `array` | Array mode | — | Array mode: array of objects to filter (e.g. `{{$messages}}`). |
| `key_path` | `string` | Array mode | — | Array mode: field path inside each item to use as its key (e.g. `"message_id"` or `"uid"`). Plain path string, **not** wrapped in `{{ }}`. |
| `ttl_secs` | `int` | No | Forever (never expires) | Optional expiry in seconds (e.g. `604800` for 7 days, `2592000` for 30 days). Must be positive. |

> Provide **either** `key` (single mode) **or** `items` + `key_path` (array mode). If `key` is set, single mode takes precedence.

## Branches & Outputs

### Single-item mode (`key`)

| Branch | Label | When taken | Output |
|---|---|---|---|
| `new` | New | First time this key has been seen (or previous TTL expired) | `{ "key": "<checked key>" }` |
| `duplicate` | Duplicate | Key already exists in `dedup_keys` for this `scope` | `{ "key": "<checked key>" }` |

### Array mode (`items` + `key_path`)

| Branch | Label | When taken | Output |
|---|---|---|---|
| `has_new` | Has new | At least one item in `items` was unseen | `{ "items": [...], "count": 2, "skipped_count": 5 }` |
| `empty` | Nothing new | Every item was already seen (or `items` was empty) | `{ "items": [], "count": 0, "skipped_count": 7 }` |

## Examples

### 1. Filter new Proton Mail messages (Array mode — most common)

Wire `proton_mail_reader.ok` → `deduplicate`:

```json
{
  "scope": "proton_invoices",
  "items": "{{$messages}}",
  "key_path": "message_id",
  "ttl_secs": 2592000
}
```

- Wire `has_new` → `emit_event` (with `data: "{{$items}}"` and `split_array: true`) or directly to an LLM/processing step.
- Leave `empty` unconnected so quiet poll runs finish immediately.

Example output on `has_new`:

```json
{
  "count": 2,
  "skipped_count": 11,
  "items": [
    { "uid": 812, "message_id": "<inv-812@edp.pt>", "subject": "Fatura Maio" },
    { "uid": 813, "message_id": "<inv-813@meo.pt>", "subject": "Fatura MEO" }
  ]
}
```

### 2. Deduplicate nested array items

If each item in `items` looks like `{ "meta": { "id": "tx-99" }, "amount": 42 }`, use a dotted `key_path`:

```json
{
  "scope": "webhooks_orders",
  "items": "{{fetch_orders.body.orders}}",
  "key_path": "meta.id"
}
```

### 3. Guard a single-item workflow (Single mode)

Inside a workflow triggered per email or per webhook payload:

```json
{
  "scope": "email_triage",
  "key": "{{$input.item.message_id}}"
}
```

- Wire `new` → continue processing (`openrouter`, `finance_create_invoice`, …).
- Leave `duplicate` unconnected (or wire it to `end`).

### 4. Send a reminder at most once every 24 hours (Single mode + TTL)

```json
{
  "scope": "overdue_reminder",
  "key": "{{$id}}",
  "ttl_secs": 86400
}
```

After 24 hours (`86400` seconds), the key expires and the same invoice ID will route to `new` again.

## Tips & Gotchas

- **`key_path` is a plain path, not a template**: write `"message_id"`, **not** `"{{$message_id}}"`. Every element in `items` must have a non-empty string or number at `key_path`, or the step fails.
- **Debugging without polluting `dedup_keys`**: In Studio **Debug** runs, **Bypass deduplicate** is enabled by default—`deduplicate` still validates your `key`/`key_path`, passes every item through (`new` / `has_new`), and does **not** write anything to `dedup_keys`.
- **Resetting seen keys**: You can inspect, filter by scope, and delete stored keys anytime in **Settings → Dedup**.
- **Duplicate items within the same array**: Because each item is inserted as it is checked, if `items` contains two entries with the same key, only the first one is kept.
