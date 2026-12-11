# OpenRouter LLM (`openrouter`)

Calls any chat-completion model via OpenRouter (or any OpenAI-compatible API). When `expect_json: true`, automatically strips Markdown code fences (` ```json ... ``` `) and parses the reply into `parsed` so downstream nodes can reference structured fields directly. If the model wraps the JSON in prose (`Here is the result: {...} Hope this helps!`), the span from the first `{` to the last `}` (or `[` to `]`) is parsed instead.

Configure your API key, base URL, and default model in **Settings → OpenRouter** (`nodes.openrouter.api_key`, `nodes.openrouter.base_url`, `nodes.openrouter.default_model`).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `prompt` | `string` | Yes | — | User prompt (supports `{{ ... }}` templates). |
| `system_prompt` | `string` | No | — | System instructions prepended to the conversation. |
| `model` | `string` | No | `nodes.openrouter.default_model` | Override model slug (e.g. `"openai/gpt-4o-mini"`, `"anthropic/claude-3.5-sonnet"`). |
| `expect_json` | `bool` | No | `false` | Parse the model reply as JSON into `parsed`. Invalid JSON triggers an automatic retry. |
| `temperature` | `float` | No | Provider default | Sampling temperature (use `0` or `0.1` for deterministic extraction/classification). |
| `max_input_chars` | `int` | No | Unlimited | Truncates `prompt` to at most this many characters (UTF-8 safe) before sending. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Reply | Model answered (and JSON parsed if `expect_json: true`) | `{ "text": "...", "parsed": { ... }, "model": "openai/gpt-4o-mini", "usage": { "prompt_tokens": 310, "completion_tokens": 52, "total_tokens": 362 } }` |

> `parsed` is present only when `expect_json: true`.

## Examples

### 1. Classify an incoming email (triage)

```json
{
  "system_prompt": "You classify personal emails. Return ONLY valid JSON with keys: category (\"invoice\" | \"package\" | \"ignore\"), confidence (0..1), summary (short string).",
  "prompt": "From: {{$input.item.from}}\nSubject: {{$input.item.subject}}\n\nBody:\n{{$input.item.body_text}}",
  "expect_json": true,
  "temperature": 0,
  "max_input_chars": 8000
}
```

Wire `ok` → `switch` using expressions like `$parsed.category == "invoice" && $parsed.confidence >= 0.7`.

### 2. Extract structured invoice fields from `pdf_reader` output

```json
{
  "system_prompt": "Extract invoice fields as JSON: { \"provider\": string, \"reference\": string|null, \"total_eur\": number, \"invoice_date\": \"YYYY-MM-DD\", \"due_date\": \"YYYY-MM-DD\"|null, \"description\": string }. Return ONLY JSON.",
  "prompt": "{{pdf_reader.full_text}}",
  "expect_json": true,
  "temperature": 0,
  "max_input_chars": 15000
}
```

Then reference `{{extract.parsed.provider}}`, `{{to_cents(extract.parsed.total_eur)}}`, and `{{extract.parsed.due_date ?? extract.parsed.invoice_date}}` in `finance_create_invoice`.

### 3. Summarize a list of overdue invoices as plain text for Telegram

```json
{
  "prompt": "Write a concise 3-line Telegram summary of these overdue invoices:\n{{find_overdue.invoices}}",
  "expect_json": false,
  "temperature": 0.3
}
```

Wire `ok` → `telegram` with `text: "{{$text}}"`.

## Tips & Gotchas

- **Discovering `parsed` fields in Studio**: Because `parsed` is dynamic JSON, set a **breakpoint** on your `openrouter` node and run **Debug**—then click any key in the **Output** tree to copy `{{triage.parsed.category}}`, or open the `+ Var` picker on downstream nodes to see all observed fields marked `live`.
- **Retries**: Uses `default_network` retry policy (3 retries: 30s, 60s, 120s). Invalid JSON under `expect_json: true` and 429/5xx responses are automatically retried. When a reply cannot be parsed, the attempt's raw output (`text`, `model`, `usage`) is kept in the job trace: open the node in **Job Detail** ("Failed output") or in the Studio debug panel's **Output** tab to see what the model actually answered.
- **Timeout**: Each call has a 180-second timeout.
