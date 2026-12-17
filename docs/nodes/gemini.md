# Gemini LLM (`gemini`)

Calls Google Gemini through its REST API (`generateContent`). Pick a **Complex Type** in `output_type_id` and Gemini's Structured Output enforces it: the type is compiled into a JSON Schema and sent as `responseJsonSchema`, so the reply always has the fields you declared, and `parsed` holds the decoded object. With `expect_json: true` (and no type) Gemini is asked for JSON without a schema. As with `openrouter`, code fences and surrounding prose are stripped before parsing.

Configure your API key and default model in **Settings → Gemini** (`nodes.gemini.api_key`, `nodes.gemini.default_model`). Create a key at [aistudio.google.com](https://aistudio.google.com). The key is sent in the `x-goog-api-key` header, never in the URL, so it does not appear in errors or logs.

> Text prompts only: file attachments (multimodal input) are not supported yet.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `prompt` | `string` | Yes | — | User prompt (supports `{{ ... }}` templates). |
| `system_prompt` | `string` | No | — | System instructions (`systemInstruction`). |
| `model` | `string` | No | `nodes.gemini.default_model` | Model id (e.g. `"gemini-3.5-flash-lite"`). |
| `output_type_id` | `string` | No | — | Complex Type (a struct) enforced as the reply's JSON Schema. Implies `expect_json`. Choose it from the dropdown in the Studio inspector. |
| `expect_json` | `bool` | No | `false` | Request `application/json` and parse the reply into `parsed`. Invalid JSON triggers an automatic retry. |
| `temperature` | `float` | No | Model default | Sampling temperature (use `0` for deterministic extraction). |
| `max_output_tokens` | `int` | No | Model default | Maximum tokens in the reply. |
| `max_input_chars` | `int` | No | Unlimited | Truncates `prompt` to at most this many characters (UTF-8 safe) before sending. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Reply | Gemini answered (and the JSON parsed, when requested) | `{ "text": "...", "parsed": { ... }, "model": "gemini-3.5-flash-lite", "usage": { "prompt_tokens": 310, "candidates_tokens": 52, "total_tokens": 362 } }` |

> `parsed` is present only with `output_type_id` or `expect_json: true`.

## Examples

### 1. Extract invoice fields enforced by a Complex Type

Create an `InvoiceData` type on the **Types** page (`provider: string*`, `total_eur: number*`, `invoice_date: string*`, `due_date: string`), then:

```json
{
  "system_prompt": "Extract the invoice fields. Dates as YYYY-MM-DD.",
  "prompt": "{{pdf_reader.full_text}}",
  "output_type_id": "<InvoiceData id, picked from the dropdown>",
  "temperature": 0,
  "max_input_chars": 15000
}
```

Downstream nodes get `{{extract.parsed.provider}}`, `{{extract.parsed.total_eur}}`, … directly in the `{ } Var` picker, no debug run needed.

### 2. Classify an email with free-form JSON

```json
{
  "system_prompt": "Return ONLY JSON: { \"category\": \"invoice\" | \"package\" | \"ignore\", \"confidence\": number }.",
  "prompt": "Subject: {{$input.item.subject}}\n\n{{$input.item.body_text}}",
  "expect_json": true,
  "temperature": 0
}
```

### 3. Plain text summary

```json
{
  "prompt": "Summarize in three lines for Telegram:\n{{find_overdue.invoices}}",
  "temperature": 0.3
}
```

Wire `ok` → `telegram` with `text: "{{$text}}"`.

## Tips & Gotchas

- **Errors that are not retried**: HTTP 400 (often an invalid schema), 401/403 (bad key) and 404 (unknown model) fail at once. 429, 5xx and timeouts use the `default_network` retry policy (3 retries: 30s, 60s, 120s).
- **Blocked replies**: when Gemini returns no text (e.g. `finishReason: "SAFETY"`, or a blocked prompt), the step fails and the trace keeps `finish_reason` / `block_reason` under **Failed output**.
- **Invalid JSON**: the reply is retried and the raw attempt (`text`, `model`, `usage`) is kept in the job trace, as for `openrouter`.
- **Deleted types**: if the chosen type no longer exists, the step fails with "output type … does not exist".
- **Timeout**: Each call has a 180-second timeout.
