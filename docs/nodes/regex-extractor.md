# `regex_extractor` (Node)

Generic stateless extraction node that runs named regular expressions against a templated input string and emits a structured JSON object into `steps/<step_id>.json`.

## Inputs

Configured via step `config`:

| Key | Type | Required | Templates | Description |
| :--- | :--- | :---: | :---: | :--- |
| `input_text` | `multiline` | Yes | Yes | Text to match against (e.g. `{{ trigger.body_text }}` or `{{ steps.parse_pdf.full_text }}`) |
| `fields` | `json` | Yes | No | Map of output field name to either a shorthand regex string or `{ regex, required, normalize_decimal, default }` |

### Field Specification

```json
{
  "input_text": "{{ trigger.body_text }}",
  "fields": {
    "amount": {
      "regex": "(?i)total[^\\d]*(\\d+[.,]\\d{2})",
      "required": true,
      "normalize_decimal": true
    },
    "kwh": {
      "regex": "(?i)(\\d+[.,]\\d{1,3})\\s*kWh",
      "required": false,
      "normalize_decimal": true
    },
    "date": "(\\d{4}-\\d{2}-\\d{2}|\\d{2}[/-]\\d{2}[/-]\\d{4})"
  }
}
```

- When a regex contains capture group 1, group 1 is extracted; otherwise the full match (group 0) is extracted.
- Setting `"normalize_decimal": true` replaces `,` with `.` (useful for European decimal formats like `9,39`).
- Optional fields that do not match emit their configured `"default"` value or `null` (which works with `{{ steps.<id>.<field> | default("N/A") }}`).

## Outputs

Writes `steps/<step_id>.json` with one top-level key per entry in `fields`.

## Retry & Failure Behavior

- **`FailPermanent` (`dead_letter`)**: Invalid config schema, empty `fields`, invalid regex syntax, or a `required: true` field failing to match `input_text`.
- Workspace files are preserved on `dead_letter` so you can adjust the regex in the workflow editor and retry immediately.
