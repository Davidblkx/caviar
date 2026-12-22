# Await input (`await_input`)

Pauses the job and displays a typed form in **Action Needed** (`text`, `number`, `bool`, `select`, `date`, or `datetime` fields). Emits `system.job.waiting_user`. When submitted, outputs the typed field values directly by field name.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `title` | `string` | Yes | — | Headline of the prompt card. |
| `message` | `string` | Yes | — | Instructions for the person filling out the form. |
| `links` | `array` | No | `[]` | Helpful external links: `[{ "label": "...", "url": "https://..." }]`. |
| `fields` | `array` | Yes | — | Non-empty list of form fields (see schema below). |

### Field Schema (`fields[]`)

| Property | Type | Required | Description |
|---|---|---|---|
| `name` | `string` | Yes | Unique key in the node's output (e.g. `"provider"`). |
| `label` | `string` | Yes | Human-readable label shown in the UI. |
| `field_type` | `string` | Yes | One of `"text"`, `"number"`, `"bool"`, `"select"`, `"date"`, `"datetime"`. |
| `required` | `bool` | No (`false`) | Whether submission is blocked until filled. |
| `options` | `array` | For `select` | Allowed string choices when `field_type` is `"select"`. |
| `default` | `any` | No | Pre-filled default value (supports `{{ ... }}` templates!). |

### Date & Datetime Fields

Both show the browser's native picker and output a `string`. Times are in the configured `general.timezone`, not the browser's time zone.

| `field_type` | Accepts | Output |
|---|---|---|
| `date` | `YYYY-MM-DD`, or RFC 3339 (converted to its calendar day in `general.timezone`) | `YYYY-MM-DD`, like `today()` |
| `datetime` | `YYYY-MM-DDTHH:MM[:SS]` (read as local time in `general.timezone`), or RFC 3339 in any offset | RFC 3339 in `general.timezone` with whole seconds, like `now()` (e.g. `"2026-06-15T14:30:00+01:00"`) |

A `default` in any accepted format is converted before the form is shown. The `datetime` picker works in whole minutes, so submitting a pre-filled value drops its seconds.

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `submitted` | Submitted | Person submitted valid values | Map keyed by each field's `name` with coerced types (`string` for text, select, date and datetime, `int`/`float`, `bool`, or `null` for blank optional fields). |
| `cancelled` | Cancelled | Person cancelled the prompt | `{}` |

## Examples

### 1. Ask a person to review and correct extracted invoice fields

Pre-fill defaults from an upstream `openrouter` node (`extract`):

```json
{
  "title": "Review invoice details",
  "message": "Please verify or adjust the extracted fields before creating the invoice.",
  "fields": [
    {
      "name": "provider",
      "label": "Provider",
      "field_type": "text",
      "required": true,
      "default": "{{extract.parsed.provider}}"
    },
    {
      "name": "amount",
      "label": "Total amount (EUR)",
      "field_type": "number",
      "required": true,
      "default": "{{extract.parsed.total}}"
    },
    {
      "name": "currency",
      "label": "Currency",
      "field_type": "select",
      "required": true,
      "options": ["EUR", "USD", "GBP"],
      "default": "EUR"
    },
    {
      "name": "paid",
      "label": "Already paid?",
      "field_type": "bool",
      "default": false
    }
  ]
}
```

Downstream nodes can reference `{{$provider}}`, `{{to_cents($amount)}}`, `{{$currency}}`, and `{{$paid}}`—and every configured field automatically appears in the Studio's `+ Var` picker!

### 2. Ask for a missing category when `finance_lookup_category` is `unmatched`

```json
{
  "title": "Unknown merchant: {{$provider}}",
  "message": "Pick a category to assign to this expense.",
  "fields": [
    {
      "name": "category",
      "label": "Category",
      "field_type": "select",
      "required": true,
      "options": ["Groceries", "Utilities", "Dining", "Subscriptions", "Other"]
    }
  ]
}
```

### 3. Ask when something was paid and when to be reminded

```json
{
  "title": "Payment details",
  "message": "When was this paid, and when should I remind you?",
  "fields": [
    {
      "name": "paid_on",
      "label": "Paid on",
      "field_type": "date",
      "required": true,
      "default": "{{today()}}"
    },
    {
      "name": "remind_at",
      "label": "Remind me at",
      "field_type": "datetime",
      "default": "{{now()}}"
    }
  ]
}
```

Outputs e.g. `{ "paid_on": "2026-12-22", "remind_at": "2026-12-22T14:30:00+00:00" }`, which work directly in `is_after_today($paid_on)` or as the `until` of a `delay` node.

## Tips

- If a submitted API payload fails validation (missing required field or invalid number/option/date), the job stays in `waiting_user` and shows the validation error directly on the card.
- In Studio **Debug** runs, the form renders inline inside the Debug panel and does not touch Action Needed.
