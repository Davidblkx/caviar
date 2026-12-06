# `ai_prompt` (Node)

Calls OpenRouter (or any OpenAI-compatible `/chat/completions` API) with a templated prompt and optional structured JSON parsing.

## Configuration

- Runtime env var: `CAVIAR_AI_API_KEY` (or `OPENROUTER_API_KEY`), optional `CAVIAR_AI_BASE_URL` (defaults to `https://openrouter.ai/api/v1`), optional `CAVIAR_AI_DEFAULT_MODEL` (defaults to `google/gemini-3.1-flash-lite`).
- Step config keys: `model`, `system_prompt`, `prompt`, `expect_json` (default `true`), `json_schema` (optional), `max_input_chars` (default `12000`), `temperature`, `max_tokens`.

## Outputs

When `expect_json: true` and the model returns a JSON object, every top-level key is exposed directly on `steps.<id>.<key>` (plus `text`, `_model`, and `_usage`).

## Retry & Failure Behavior

- **`Retry`**: Network/timeout errors, HTTP `429` (honors `Retry-After`), and HTTP `5xx`.
- **`FailPermanent` (`dead_letter`)**: Missing API key, HTTP `401`/`402`/`400`, or invalid JSON when `expect_json: true`.
