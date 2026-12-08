# Await validation (`await_validation`)

Pauses the job and creates a card in **Action Needed** asking a person to **Approve** or **Reject** (with an optional note). Also emits `system.job.waiting_user` so a notification workflow (e.g. Telegram) can alert you.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `title` | `string` | Yes | — | Short headline shown on the Action Needed card. |
| `message` | `string` | Yes | — | Explanation of what the person should review or confirm. |
| `links` | `array` | No | `[]` | Action buttons opening external URLs: `[{ "label": "View order", "url": "https://..." }]`. |
| `details` | `any` | No | — | Collapsible JSON payload shown on the card (e.g. extracted invoice fields or raw email metadata). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `approved` | Approved | Person clicked **Approve** | `{ "approved": true, "note": "<optional note>" }` |
| `rejected` | Rejected | Person clicked **Reject** | `{ "approved": false, "note": "<optional note>" }` |

## Examples

### 1. Confirm an LLM-extracted invoice before saving it

```json
{
  "title": "Confirm invoice from {{extract.parsed.provider}}",
  "message": "Amount: {{extract.parsed.total}} EUR\nDate: {{extract.parsed.invoice_date}}\nDue: {{extract.parsed.due_date}}\n\nApprove to record this invoice in Caviar.",
  "details": "{{extract.parsed}}"
}
```

- Wire `approved` → `finance_create_invoice`.
- Leave `rejected` unconnected (or wire to `end`).

### 2. Ask confirmation with a quick link to a carrier tracking page

```json
{
  "title": "Mark package delivered?",
  "message": "Carrier reported delivery for {{$description}} ({{$provider}}).",
  "links": [
    {
      "label": "Open tracking page",
      "url": "{{$url}}"
    }
  ]
}
```

## Tips

- In Studio **Debug** runs, `await_validation` does **not** clutter Action Needed or trigger `system.job.waiting_user` alerts—instead, the Approve/Reject form appears **inline inside the Debug panel** so you can test both branches safely.
- When resuming via API (`POST /api/v1/jobs/{id}/resume`), send `{ "approved": true, "note": "looks good" }`.
