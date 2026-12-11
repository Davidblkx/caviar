# Templates & Expressions

Most node inputs in Caviar accept `{{ ... }}` placeholders that are resolved right before the node executes.

## 1. Template Interpolation Rules

- **Whole-value placeholder** — When an entire string is a single `{{ expr }}`, the resolved **type is preserved** (arrays stay arrays, integers stay integers, maps stay maps).
  - Example: `items: "{{$messages}}"` passes the actual array of messages, not a string.
- **Mixed string** — When `{{ expr }}` appears inside surrounding text, each placeholder is converted to text and concatenated.
  - Example: `text: "Invoice from {{extract.parsed.provider}}: {{extract.parsed.total}} EUR"`
- **Nested maps and arrays** — Placeholders work inside JSON maps and arrays too (e.g. `headers`, `body`, `links`).

## 2. Reference Roots

| Reference | Meaning | Example |
|---|---|---|
| `$` / `$field` | Output of the node that ran **immediately before** this one | `{{$}}`, `{{$messages}}`, `{{$parsed.provider}}` |
| `$input` | The job's trigger payload (manual input, cron `scheduled_at`, or event payload) | `{{$input.files.0.rel_path}}`, `{{$input.item.subject}}` |
| `$job` | Current job metadata (`id`, `workflow_id`, `correlation_id`) | `{{$job.id}}` |
| `<node_id>` | Output of any earlier node in the workflow by its node ID | `{{fetch_mail.messages.0.uid}}`, `{{triage.parsed.vendor}}` |
| `<node_id>.$branch` | Name of the branch an earlier node took | `{{lookup.$branch == "matched"}}` |

### Path Syntax
- Dot-separated keys and zero-based array indices: `fetch.messages.0.attachments.0.filename`.
- Keys with spaces, dots, or special characters must be double-quoted: `csv.rows.0."Transaction Date"`.
- On `$` (previous node), plain identifier fields can omit the first dot: `$amount` is the same as `$.amount`. Array indices or quoted keys keep the dot: `$.0`, `$."Total EUR"`.

## 3. Operators

Ordered from highest to lowest precedence:

| Operator | Meaning | Example |
|---|---|---|
| `!`, `-` | Logical NOT, numeric negation | `!$is_duplicate`, `-100` |
| `==`, `!=`, `<`, `<=`, `>`, `>=` | Comparisons | `$amount_cents >= 10000` |
| `??` | Fallback when left side is missing or `null` | `extract.parsed.due_date ?? extract.parsed.invoice_date` |
| `&&` | Logical AND (short-circuiting) | `exists($parsed.total) && to_cents($parsed.total) > 0` |
| `\|\|` | Logical OR (short-circuiting) | `$kind == "invoice" \|\| $kind == "receipt"` |

> A reference to a missing path fails the step **unless** it is on the left side of `??`, inside `exists(...)`, or inside a `switch` case (where missing references evaluate to `false`).

## 4. Built-in Functions

| Function | Arity | Description | Example |
|---|---|---|---|
| `contains(haystack, needle)` | 2 | Substring check on strings, or membership check on arrays | `contains(lower($subject), "invoice")` |
| `starts_with(str, prefix)` | 2 | True if string starts with prefix | `starts_with($provider, "EDP")` |
| `ends_with(str, suffix)` | 2 | True if string ends with suffix | `ends_with(lower($filename), ".pdf")` |
| `is_empty(val)` | 1 | True for `null`, `""`, `[]`, or `{}` | `!is_empty($attachments)` |
| `exists(ref)` | 1 | True if a path exists and is not `null` (never errors on missing path) | `exists(triage.parsed.tracking_id)` |
| `len(val)` | 1 | Character count of a string, item count of an array, or key count of a map | `len($messages) > 0` |
| `lower(str)` / `upper(str)` | 1 | Lowercase / uppercase a string | `lower($currency) == "eur"` |
| `trim(str)` | 1 | Strip leading and trailing whitespace | `trim($merchant)` |
| `to_cents(val)` | 1 | Parses exact integer cents from numbers or formatted strings (`"12.34"`, `"1.234,56"`, `"€49,90"`, `"11.99€."`). Trailing punctuation is ignored; malformed groupings like `"11.99.5"` are errors. Integers are treated as whole units (`12` → `1200`), so never apply it to a value that is already in cents | `to_cents($total)` → `4990` |
| `regex_extract(str, pattern[, group])` | 2–3 | Extracts the first match (or capture group index, default `1` if a group exists else `0`), or `null` if no match | `regex_extract($subject, "Order #(\\d+)", 1)` |

## 5. Finding Available Fields with the Studio Debugger

Static node outputs are listed in each node's documentation and in the Studio's `+ Var` picker. For dynamic outputs (such as `openrouter`'s `parsed` JSON, `csv_reader`'s `rows`, or `request`'s `body`), set a **red breakpoint dot** on the node, run **Debug**, and:
- Click any key in the **Output** JSON tree to copy its exact `{{node_id.path}}` reference.
- Open the `+ Var` picker on any downstream node — observed fields from the active debug run appear automatically with a `live` badge.
