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

> **Missing values are `null`.** A field that does not exist, an array index out of bounds, or a node that did not run all resolve to `null`, which renders as empty text inside a longer string (`"Tracking: {{$tracking}}"`).
>
> `null` works with `==`, `!=`, `??`, `exists(...)` and `is_empty(...)`. Ordering (`<`, `>`), boolean operators and the other functions fail with a type error on `null`, so give them a fallback first: `lower($vendor ?? "")`. In a `switch` case that error just makes the case `false`.
>
> A **required** node input that resolves to `null` fails the step with ``required input `name` is missing or null``.

## 4. Built-in Functions

| Function | Arity | Description | Example |
|---|---|---|---|
| `contains(haystack, needle)` | 2 | Substring check on strings, or membership check on arrays | `contains(lower($subject), "invoice")` |
| `starts_with(str, prefix)` | 2 | True if string starts with prefix | `starts_with($provider, "EDP")` |
| `ends_with(str, suffix)` | 2 | True if string ends with suffix | `ends_with(lower($filename), ".pdf")` |
| `is_empty(val)` | 1 | True for `null`, `""`, `[]`, or `{}` | `!is_empty($attachments)` |
| `exists(ref)` | 1 | True if a path exists and is not `null` (never errors on missing path) | `exists(triage.parsed.tracking_id)` |
| `if(condition, then_value, else_value)` | 3 | `then_value` when `condition` is `true`, else `else_value`; either can be any type, including another `if(...)` | `if(exists($vendor), lower($vendor), "unknown")` |
| `len(val)` | 1 | Character count of a string, item count of an array, or key count of a map | `len($messages) > 0` |
| `lower(str)` / `upper(str)` | 1 | Lowercase / uppercase a string | `lower($currency) == "eur"` |
| `trim(str)` | 1 | Strip leading and trailing whitespace | `trim($merchant)` |
| `to_cents(val)` | 1 | Parses exact integer cents from numbers or formatted strings (`"12.34"`, `"1.234,56"`, `"€49,90"`, `"11.99€."`). Trailing punctuation is ignored; malformed groupings like `"11.99.5"` are errors. Integers are treated as whole units (`12` → `1200`), so never apply it to a value that is already in cents | `to_cents($total)` → `4990` |
| `get(collection, key)` | 2 | Looks up a dynamic key in a map, or a 0-based index in an array; `null` when missing (or when either side is `null`) | `get(cats.by_name, classify.choice)` |
| `concat(a, b, ...)` | 1+ | Concatenates values into a single string (numbers/booleans as text, arrays/maps as JSON, `null` as empty) | `concat("INV-", $reference)`, `map($files, "concat(\"file_\", $item.id)")` |
| `regex_extract(str, pattern[, group])` | 2–3 | Extracts the first match (or capture group index, default `1` if a group exists else `0`), or `null` if no match | `regex_extract($subject, "Order #(\\d+)", 1)` |

`if(...)` evaluates only the branch it returns, so `if(exists($vendor), lower($vendor), "unknown")` is safe when `$vendor` is `null`. The condition must be `true` or `false`: anything else, including `null`, is a type error, so use a comparison, `exists(...)` or `is_empty(...)` for values that may be missing. Chain conditions by nesting: `if($amount > 100, "high", if($amount > 50, "mid", "low"))`.

### Time & dates

All four use the timezone in `general.timezone` (UTC when it is not set), so "today" changes at local midnight.

| Function | Arity | Description | Example |
|---|---|---|---|
| `now()` | 0 | Current date and time as an RFC 3339 string with whole seconds and offset | `now()` → `"2026-06-16T00:30:00+01:00"` |
| `today()` | 0 | Current date as `YYYY-MM-DD` | `$due_date <= today()` |
| `is_after_today(date)` | 1 | True if `date` is strictly after today | `if(is_after_today($due_date), "unpaid", "undefined")` |
| `is_before_today(date)` | 1 | True if `date` is strictly before today | `filter($invoices, "is_before_today($item.due_date)")` |

`date` is a `YYYY-MM-DD` date or an RFC 3339 datetime (`"2026-06-15T23:30:00Z"`), which is converted to the configured timezone first. Today itself is neither before nor after. Any other value is a type error, so guard dates that may be missing: `exists($due_date) && is_before_today($due_date)`.

Comparing with `today()` directly (`$due_date < today()`) compares text, so use it only for `YYYY-MM-DD` values.

### Array helpers

Pure functions over arrays, for simple list work inside `transform` fields and `switch` cases without a sub-workflow. Each one fails with a type error when its first argument is not an array.

| Function | Args | Description | Example |
|---|---|---|---|
| `first(arr)` / `last(arr)` | 1 | First / last element, or `null` when empty. A call result has no `.field` access: pluck first | `first(pluck($items, "name"))` |
| `pluck(arr, path)` | 2 | The value at a dot path (`"amount"`, `"customer.name"`, `"lines.0"`) of every element; missing keys give `null` | `pluck($items, "amount_cents")` |
| `filter(arr, "expr")` | 2 | Keeps the elements for which `expr` is truthy | `filter($items, "$item.amount > 100 && $item.currency == $input.currency")` |
| `map(arr, "expr")` | 2 | The value of `expr` for every element | `map($items, "{ name: $item.label, cents: to_cents($item.price) }")` |
| `find(arr, "expr")` | 2 | The first element for which `expr` is truthy, or `null` | `find($invoices, "$item.reference == $input.ref")` |
| `join(arr, sep)` | 2 | Joins the non-null elements as text (arrays/maps as JSON) | `join(pluck($items, "name"), ", ")` |
| `flatten(arr)` | 1 | Flattens one level of nested arrays | `flatten(pluck($orders, "lines"))` |
| `unique(arr)` | 1 | Removes duplicates, keeping the first occurrence | `unique(pluck($items, "vendor"))` |
| `sum(arr)` | 1 | Sum of numbers: an integer when every element is one, otherwise a float; `0` when empty; other values are an error | `sum(pluck($lines, "cents"))` |

Inside the expression string of `filter`, `map` and `find`:

- `$item` is the current element and `$index` its 0-based position. They shadow fields named `item` / `index` of the previous node's output (use `prev_node_id.item` for those).
- Everything else still resolves: `$input`, `$job`, earlier nodes (`triage.parsed`), other fields of `$`.
- Truthy means anything except `false`, `null`, `0`, `""`, `[]` and `{}`.
- A literal expression string is checked when the workflow is validated. Quotes inside it are escaped: `filter($items, "$item.status == \"open\"")`.
- Helpers can be nested (the inner `$item` wins), up to 8 levels.
- There are no arithmetic operators: combine `map` with `sum`, or build maps, rather than computing `$item * 2`.

## 5. Finding Available Fields with the Studio Debugger

Static node outputs are listed in each node's documentation and in the Studio's `+ Var` picker. For dynamic outputs (such as `openrouter`'s `parsed` JSON, `csv_reader`'s `rows`, or `request`'s `body`), set a **red breakpoint dot** on the node, run **Debug**, and:
- Click any key in the **Output** JSON tree to copy its exact `{{node_id.path}}` reference.
- Open the `+ Var` picker on any downstream node — observed fields from the active debug run appear automatically with a `live` badge.

## 6. Writing Expressions with AI

The full editor (the expand button next to an input) has an **AI** tab. Describe the value you need, then refine it with follow-up messages. Each proposal is checked with Caviar's own parser before you **Replace** the text or **Insert** it at the cursor; nothing changes until you do.

- It needs a Gemini or OpenRouter API key in **Settings**. Gemini's default model is used first, then OpenRouter's.
- To choose between more models, list them in **Settings → Studio → Expression assistant models**, one per line: `gemini/<model>` or `openrouter/<model>`.
- The model receives the workflow you are editing, the current text and the available variables, including previews of live debug values. Values that look like secrets are replaced with `[REDACTED]` first.
