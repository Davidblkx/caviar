# Transform (`transform`)

Builds a new JSON map from `fields`, optionally on top of a `base` map whose other keys pass through. Use it to reshape data, normalize amounts with `to_cents`, extract values with `regex_extract`, work with lists using the array helpers (`filter`, `map`, `pluck`, `sum`, …, see [Templates & Expressions](../templates-and-expressions.md#array-helpers)), set fallbacks with `??`, or prepare clean inputs for downstream nodes.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `base` | `any` | No* | — | Value to start from, e.g. `{{$}}`. Its keys are kept, and `fields` override or add keys on top. Without `fields` it can be any value, passed through unchanged. |
| `fields` | `map` | No* | — | Map of `output_key` → template, expression, or literal value. |
| `eval_expressions` | `bool` | No | `false` | When `false`, strings are resolved as `{{ ... }}` templates. When `true`, strings **without** `{{` are evaluated directly as [expressions](../templates-and-expressions.md) (strings containing `{{` still work as templates). Applies to `base` and `fields`. |

\* At least one of `base` and `fields` is required. With non-empty `fields`, `base` must resolve to a map.

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Next | Always | The keys of `base` with those of `fields` on top, or `base` itself when there are no `fields`. |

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

### 5. Keep everything and change a few keys with `base`

After a `gemini` or `await_input` node, keep every field, normalize the amount and add a source:

```json
{
  "eval_expressions": true,
  "base": "$parsed ?? $",
  "fields": {
    "amount_cents": "to_cents($parsed.total ?? $total)",
    "source": "\"email\""
  }
}
```

With `{ "parsed": { "vendor": "EDP", "total": "49,90" } }` as the previous output, the result is:

```json
{ "vendor": "EDP", "total": "49,90", "amount_cents": 4990, "source": "email" }
```

## Tips & Gotchas

- `fields` are evaluated against the previous output, not against `base`: write `$parsed.total`, not `$total`, for a key that `base` unwraps. Overrides replace whole top-level keys; nested maps are not merged.
- To pass a value on from converging branches without changing it, use [`merge`](merge.md).
- With `eval_expressions: true`, plain string literals must be quoted inside the expression (e.g. `"\"EUR\""`), OR use `eval_expressions: false` and put expressions inside `{{ ... }}` (e.g. `"{{to_cents($amount)}}"` while keeping `"EUR"` as a plain string).
- Remember `eval_expressions: false` is often simpler when mixing literal strings and a few `{{to_cents(...)}}` calls!
- During a **Debug** run, **Next Node Input** shows every evaluated field before you step into `transform`.
