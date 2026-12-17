# Gemini Decision (`gemini_decision`)

Asks typed questions about a text or JSON value and gets **probabilities** back instead of prose, through Google's [Decisions API](https://ai.google.dev/gemini-api/docs/decisions). Use it to classify, filter and route: the answers are always one of the options you listed, they come with a confidence, and no output tokens are billed. To *extract* values, use [`gemini`](gemini.md) with a Complex Type.

It uses the same API key as `gemini` (**Settings → Gemini**, `nodes.gemini.api_key`). The default model is `nodes.gemini.default_decision_model` (`gemini-decision-2`).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `input` | `any` | Unless `items` is set | — | What the questions are about: text, or any JSON value. |
| `items` | `array` | No | — | Batch mode: each item is evaluated in its own call (5 at a time). Cannot be combined with `input`. |
| `questions` | `map` | Yes | — | 1–1000 questions by id. Ids are up to 64 letters, digits, `_` or `-`. |
| `min_confidence` | `float` | No | — | `0.0`–`1.0`. When any answer is less certain, the node takes `low_confidence`. |
| `model` | `string` | No | `nodes.gemini.default_decision_model` | Decision model id. |
| `max_input_chars` | `int` | No | Unlimited | Truncates each input to at most this many characters. |

### Question types

Every question has a `type` and `instructions`. The model never sees the question id, so write the whole question in `instructions`.

| `type` | Asks | Other settings | Answer |
|---|---|---|---|
| `noul` | Yes or no | Optional `criteria: { true_description, false_description }`; `threshold` (default `0.5`): probability from which the answer is yes | `answer` (bool), `probability` (of yes), `confidence` |
| `choice` | Pick one of 2–255 options | `criteria` **or** `enum_type_id` | `choice`, `probabilities` (per option), `confidence` |
| `score` | Rate on a scale of 2–255 levels | `criteria`: level descriptions, lowest first | `score` (average level, from `0`), `probabilities` (per level), `confidence` |

The options of a `choice` can be given as:

- a map of option to description: `{ "billing": "Invoices and payments", "other": "Anything else" }`
- a list of names: `["Groceries", "Rent"]`, or an expression that gives one, such as `"{{cats.names}}"` or `"{{sql.values}}"`
- a list of objects with `value`, `name` or `id`, and an optional `description`
- `enum_type_id`: a reusable Enum from the **Types** page

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Decided | All questions answered, above `min_confidence` if set | See below |
| `low_confidence` | Low confidence | Answered, but at least one answer was below `min_confidence` | Same shape |

With `input`:

```json
{
  "answers": {
    "category": { "type": "choice", "choice": "Rent", "probabilities": { "Groceries": 0.03, "Rent": 0.97 }, "confidence": 0.97 }
  },
  "choice": "Rent",
  "probabilities": { "Groceries": 0.03, "Rent": 0.97 },
  "confidence": 0.97,
  "lowest_confidence": 0.97,
  "min_confidence_met": true,
  "model": "gemini-decision-2",
  "usage": { "input_tokens": 120, "output_tokens": 0 }
}
```

With a **single question**, its answer is also at the top level (`choice` above), so `{{decision.choice}}` works. With more, use `{{decision.answers.<id>.choice}}`.

With `items`: `{ "results": [...], "total": 3, "low_confidence_count": 1, "lowest_confidence": 0.6, "min_confidence_met": false, "model": "...", "usage": { ... } }`. Each result has the shape above plus its `index`.

## Examples

### 1. Is this email an invoice?

```json
{
  "input": "{{$input.subject}}\n{{$input.body_text}}",
  "questions": {
    "is_invoice": { "type": "noul", "instructions": "Is this email an invoice or a payment request?" }
  }
}
```

Follow it with a `switch` on `$answer`.

### 2. Choose a finance category

`finance_list_categories` (id `cats`) → `gemini_decision` (id `classify`):

```json
{
  "input": "{{$input.provider}}: {{$input.description}}",
  "questions": {
    "category": {
      "type": "choice",
      "instructions": "Which category does this expense belong to?",
      "criteria": "{{cats.names}}"
    }
  },
  "min_confidence": 0.7
}
```

Then use `"category_id": "{{get(cats.by_name, classify.choice)}}"` in `finance_create_invoice`, and wire `low_confidence` to `await_validation` so a person decides the doubtful ones.

### 3. Several questions in one call

```json
{
  "input": "{{$input.message}}",
  "questions": {
    "queue": { "type": "choice", "instructions": "Which team should handle it?", "enum_type_id": "<Enum type id>" },
    "urgency": { "type": "score", "instructions": "How urgent is it?", "criteria": ["Can wait", "This week", "Today"] }
  }
}
```

## Tips & Gotchas

- **Wire `low_confidence` when you set `min_confidence`.** An unwired branch ends the job.
- A `choice` always picks something, even when nothing fits. Add an `other` option with a description, or a separate yes/no question.
- Confidences differ between model versions: recheck `min_confidence` and `threshold` when you change `model`.
- **`items` or `for_each`?** Use `items` to classify a list in one step. If any item fails, the whole step fails (or is retried). Use [`for_each`](for_each.md) when each item needs its own steps or error handling.
