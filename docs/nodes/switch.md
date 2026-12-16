# Switch (`switch`)

Evaluates an ordered list of boolean expressions and routes execution to the **first matching case**, or to `default` if none match. The previous node's output (`$`) is passed through unchanged.

See [Templates & Expressions](../templates-and-expressions.md) for all supported operators and helper functions.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `cases` | `array` | Yes | — | Ordered list of `{ "key": "...", "label"?: "...", "expr": "..." }`. Each case becomes an outgoing branch on the canvas. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `<case.key>` | `case.label` (or `case.key`) | First case whose `expr` evaluates to `true` | Previous node's output (`$`) unchanged. |
| `default` | Default | No case matched | Previous node's output (`$`) unchanged. |

## Examples

### 1. Route emails classified by an LLM (`openrouter`)

Suppose an upstream `openrouter` node (`id: "triage"`) with `expect_json: true` returned `{ "parsed": { "category": "invoice", "confidence": 0.92 } }`.

Configure `cases` in the Studio's Switch editor:

```json
{
  "cases": [
    {
      "key": "invoice",
      "label": "Invoice",
      "expr": "$parsed.category == \"invoice\" && $parsed.confidence >= 0.7"
    },
    {
      "key": "package",
      "label": "Package tracking",
      "expr": "$parsed.category == \"package\""
    },
    {
      "key": "needs_review",
      "label": "Low confidence",
      "expr": "$parsed.category == \"invoice\""
    }
  ]
}
```

- High-confidence invoices follow `invoice` → download PDF & create invoice.
- Low-confidence invoices fall through to `needs_review` → `await_validation`.
- Package emails follow `package` → `package_create`.
- Everything else follows `default` (unconnected, so the job ends cleanly).

### 2. Branch on whether a budget alert fired

Right after `finance_budget_status`:

```json
{
  "cases": [
    {
      "key": "alert",
      "label": "Over threshold",
      "expr": "$has_alerts == true"
    }
  ]
}
```

Wire `alert` → `telegram`, leave `default` unconnected.

### 3. Check optional fields safely

```json
{
  "cases": [
    {
      "key": "has_pdf",
      "label": "Has PDF attachment",
      "expr": "exists($attachments.0.filename) && ends_with(lower($attachments.0.filename), \".pdf\")"
    },
    {
      "key": "big_amount",
      "label": "Over 100 EUR",
      "expr": "to_cents($total) > 10000"
    }
  ]
}
```

## Tips

- **Order matters**: cases are tested top to bottom and the first `true` wins.
- **Missing fields don't crash `switch`**: a path that doesn't exist is `null`, so `$parsed.tracking_id == "123"` is `false` when `tracking_id` is absent. A case that cannot use `null` (e.g. `$amount > 100` or `contains($vendor, "edp")`) is `false` too, and the next case is tried. Note that `$parsed.tracking_id != "123"` is `true` when the field is absent; add `exists(...) &&` if it must be there.
- You can write expressions either plain (`$count > 0`) or wrapped in braces (`{{$count > 0}}`)—both work identically.
- During a **Debug** run, the **Next Node Input** preview evaluates every case live and shows `matched_branch` before you click **Step**.
