# Transform (`transform`)

Builds a new JSON map from `fields`. Use it to reshape data, normalize amounts with `to_cents`, extract values with `regex_extract`, work with lists using the array helpers (`filter`, `map`, `pluck`, `sum`, …, see [Templates & Expressions](../templates-and-expressions.md#array-helpers)), set fallbacks with `??`, or prepare clean inputs for downstream nodes.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `fields` | `map` | Yes | — | Map of `output_key` → template, expression, or literal value. |
| `eval_expressions` | `bool` | No | `false` | When `false`, strings are resolved as `{{ ... }}` templates. When `true`, strings **without** `{{` are evaluated directly as [expressions](../templates-and-expressions.md) (strings containing `{{` still work as templates). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Next | Always | The newly constructed map with the keys from `fields`. |

## Examples

### 1. Convert LLM-extracted invoice fields into Caviar finance types (`eval_expressions: true`)

Suppose `openrouter` (`id: "extract"`) returned:
```json
{ "parsed": { "vendor": "  EDP Comercial ", "total": "49,90 €", "date": "2026-05-01", "due_date": null } }
```

Configure `transform`:

```json
{
  "eval_expressions": true,
  "fields": {
    "provider": "trim(extract.parsed.vendor)",
    "amount_cents": "to_cents(extract.parsed.total)",
    "invoice_date": "extract.parsed.date",
    "due_date": "extract.parsed.due_date ?? extract.parsed.date"
  }
}
```

Output:
```json
{
  "provider": "EDP Comercial",
  "amount_cents": 4990,
  "invoice_date": "2026-05-01",
  "due_date": "2026-05-01"
}
```

### 2. Build a formatted message and fingerprint using templates (`eval_expressions: false`)

```json
{
  "eval_expressions": false,
  "fields": {
    "fingerprint": "{{$input.item.Date}}|{{$input.item.Amount}}|{{$input.item.Description}}",
    "amount_cents": "{{to_cents($input.item.Amount)}}",
    "summary": "New expense: {{$input.item.Description}} ({{$input.item.Amount}})"
  }
}
```

### 3. Extract an order number from an email subject with regex

```json
{
  "eval_expressions": true,
  "fields": {
    "order_id": "regex_extract($subject, \"Order #([A-Z0-9-]+)\", 1) ?? \"unknown\"",
    "is_amazon": "contains(lower($from), \"amazon\")"
  }
}
```

### 4. Summarize invoice lines with array helpers

```json
{
  "eval_expressions": true,
  "fields": {
    "total_cents": "sum(map($lines, \"to_cents($item.price)\"))",
    "big_lines": "filter($lines, \"to_cents($item.price) > 10000\")",
    "labels": "join(unique(pluck($lines, \"label\")), \", \")",
    "first_vat": "find($lines, \"$item.vat_rate == $input.vat_rate\") ?? null"
  }
}
```

## Tips & Gotchas

- With `eval_expressions: true`, plain string literals must be quoted inside the expression (e.g. `"\"EUR\""`), OR use `eval_expressions: false` and put expressions inside `{{ ... }}` (e.g. `"{{to_cents($amount)}}"` while keeping `"EUR"` as a plain string).
- Remember `eval_expressions: false` is often simpler when mixing literal strings and a few `{{to_cents(...)}}` calls!
- During a **Debug** run, **Next Node Input** shows every evaluated field before you step into `transform`.
