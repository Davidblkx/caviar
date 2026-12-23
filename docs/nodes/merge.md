# Merge (`merge`)

Brings several workflow branches back together under **one stable node ID**. Whichever path ran, later nodes read the result as `{{merge.…}}` instead of guessing which branch produced it.

Any node can already have several incoming edges. `merge` adds a single place to name, reshape and type the value they carry.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `value` | `any` | No | `{{$}}` | Value to emit. Missing, `null` or blank means the previous node's output, unchanged. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Next | Always | `value`: a map, array, text, number, boolean or `null`. |

## Examples

### 1. Continue after a `switch`, whichever path ran

Each path ends in a node that outputs `{ "provider": "...", "amount_cents": 4990 }`. Wire both to a `merge` (`id: "invoice"`) with no input:

```json
{}
```

Later nodes use `{{invoice.provider}}` and `{{invoice.amount_cents}}`.

### 2. Accept an LLM result, or a person's correction

`gemini` outputs its reply under `parsed`, while `await_input` outputs the form fields directly:

- `gemini` (confident) → `merge`
- `gemini` (not confident) → `await_input` → `merge`

```json
{
  "value": "{{$parsed ?? $}}"
}
```

`$parsed` is `null` when the previous node was `await_input`, so its whole output is used. Both paths give the same shape: `{{merge.vendor}}`, `{{merge.total}}`, …

Set the **Output type** of `merge` in the inspector to the Complex Type `gemini` uses, and the `+ Var` picker offers its fields in every later node.

### 3. Pick the result of whichever node ran

A node that did not run is `null`:

```json
{
  "value": "{{parse_pdf.text ?? parse_csv.rows ?? $input}}"
}
```

## Tips

- `merge` does not wait for several branches: a job follows one path at a time, and `merge` runs when that path reaches it.
- An explicit `value` that resolves to `null` outputs `null`; it does not fall back to `{{$}}`. Add the fallback yourself with `??`.
- To also change or add keys, use [`transform`](transform.md) with `base` instead.
