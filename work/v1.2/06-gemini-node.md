# Task 06: Gemini REST API Node with Structured Output

## Dependencies
- **Task 02** (`02-llm-json-fallback-and-failed-output.md`) — reuses `extract_json_value` and `NodeOutcome::retry(...).with_output(...)`.
- **Task 04** (`04-complex-types-backend-and-api.md`) — uses `compile_type_to_json_schema` and `CustomTypeRepo` / `DomainServices`.

## Goal
Add a dedicated **`gemini`** workflow node calling the Google Gemini REST API (`generativelanguage.googleapis.com`) using an AI Studio API key, with first-class **Structured Output** integration (`responseMimeType: "application/json"` + `responseJsonSchema`) powered by the global Complex Types system. *(Text prompts + structured output only; multimodal file attachments are out of scope for v1.2.)*

---

## Part 1: Runtime Configuration (`crates/caviar-core/src/config.rs`)

In `core_config_schema()` (`crates/caviar-core/src/config.rs`, right next to the `"OpenRouter"` section):
Add a new `"Gemini"` section with two fields:
1. `nodes.gemini.api_key` — Label: `"API key"`, Description: `"Google AI Studio API key (aistudio.google.com)."`, `T::String`, default `""`, marked `.secret()`.
2. `nodes.gemini.default_model` — Label: `"Default model"`, Description: `"Gemini model used when the node leaves model blank (e.g. gemini-2.5-flash)."`, `T::String`, default `"gemini-2.5-flash"`.

*(Note: `SettingsPage.tsx` dynamically generates tabs from `config.schema` grouped by `section`, so adding these two fields automatically creates a **"Gemini"** tab in Settings with masked secret input!)*

---

## Part 2: Gemini Node Implementation (`crates/caviar-nodes/src/gemini.rs`)

Create `crates/caviar-nodes/src/gemini.rs`, export and register `Gemini` in `crates/caviar-nodes/src/lib.rs` (`register_io_external_nodes`).

### Metadata
- `key`: `"gemini"`
- `name`: `"Gemini LLM"`
- `category`: `NodeCategory::IoExternal`
- `description`: `"Calls Google Gemini REST API (generateContent). Supports structured JSON output enforced by a Complex Type schema."`
- `default_retry_policy`: `RetryPolicy::default_network()`

### Inputs
- `prompt` (required `T::String`): User prompt
- `system_prompt` (optional `T::String`): System instructions (`systemInstruction`)
- `model` (optional `T::String`): Model ID override (falls back to `nodes.gemini.default_model`, e.g. `gemini-2.5-flash`)
- `output_type_id` (optional `T::String`): UUID of a Complex Type to enforce as `responseJsonSchema` (implies JSON output)
- `expect_json` (optional `T::Bool`, default `false`): Request `application/json` and parse reply into `parsed` (automatically treated as `true` when `output_type_id` is set)
- `temperature` (optional `T::Float`): Sampling temperature
- `max_output_tokens` (optional `T::Int`): Maximum output tokens
- `max_input_chars` (optional `T::Int`): Truncation guard (matching `OpenRouter`'s behavior)

### Branches
Single branch `"ok"`:
- `text` (`T::String`, required): Raw text from `candidates[0].content.parts[*].text`
- `parsed` (`T::Any`, optional): Parsed JSON value when `expect_json` or `output_type_id` is set
- `model` (`T::String`, required): Model ID used
- `usage` (`T::Map`, optional): `{ prompt_tokens, candidates_tokens, total_tokens }` mapped from `usageMetadata`

### HTTP Request Format
- Endpoint:
  `POST https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent`
  *(Use `x-goog-api-key: <api_key>` HTTP header — **never** pass the API key in the URL query string so it cannot leak into logs or error messages!)*
- Timeout: 180s (same as `OpenRouter`).
- Request JSON body:
  ```json
  {
    "systemInstruction": {
      "parts": [{ "text": "<system_prompt>" }]
    },
    "contents": [
      {
        "role": "user",
        "parts": [{ "text": "<prompt>" }]
      }
    ],
    "generationConfig": {
      "temperature": 0.2,
      "maxOutputTokens": 4096,
      "responseMimeType": "application/json",
      "responseJsonSchema": { "...compiled JSON schema..." }
    }
  }
  ```
  - Omit `systemInstruction` if `system_prompt` is empty/unset.
  - Omit `temperature` / `maxOutputTokens` if unset.
  - When `output_type_id` is provided:
    1. Parse UUID; if invalid → `NodeOutcome::fail(...)`.
    2. Load types via `ctx.domain.custom_types` and compile schema via `compile_type_to_json_schema`. If type not found → `NodeOutcome::fail(...)`.
    3. Set `generationConfig.responseMimeType = "application/json"` and `generationConfig.responseJsonSchema = schema`.
  - When `expect_json` is `true` without `output_type_id`:
    - Set `generationConfig.responseMimeType = "application/json"`.

### Error Handling & Response Parsing
- Missing `nodes.gemini.api_key` → `NodeOutcome::fail("Gemini API key is not configured (Settings → Gemini)")`.
- HTTP status:
  - `401` / `403` / `400` / `404` → `NodeOutcome::fail(...)` with API error message (do not waste retries on bad key, bad schema, or unknown model).
  - `429` / `5xx` / network timeout → `NodeOutcome::retry(...)`.
- Extract text by concatenating all `text` parts from `candidates[0].content.parts`. If no candidates or blocked (`finishReason` is `"SAFETY"` etc.) → return `NodeOutcome::fail(...)` with `.with_output(...)` containing the raw response metadata.
- When `expect_json` or `output_type_id` is set:
  - Parse via `extract_json_value(&text)` from Task 02.
  - On parse error → `NodeOutcome::retry(format!("the reply is not valid JSON: {e}")).with_output(RRValue::Map(out))`.

---

## Part 3: Studio UI & Documentation

1. **`web/src/features/workflows/components/NodeInspector.tsx`**:
   - When `entry.key === "gemini" && field.name === "output_type_id"`, render a `<select>` dropdown of global Complex Types (`None` + all types from `useCustomTypes()`).
   - When the user picks a type in `output_type_id`, also keep `node.output_type_id` in sync (or have `VariablePickerPopover` read `node.input.output_type_id || node.output_type_id`) so downstream nodes immediately get `parsed.<field>` hints in the `{ } Var` picker!
2. **Documentation**:
   - Create `docs/nodes/gemini.md` following the exact format of `docs/nodes/openrouter.md`.

---

## Files to Touch
- `crates/caviar-core/src/config.rs`
- `crates/caviar-nodes/src/gemini.rs` (new)
- `crates/caviar-nodes/src/lib.rs`
- `web/src/features/workflows/components/NodeInspector.tsx`
- `web/src/features/workflows/components/VariablePickerPopover.tsx`
- `docs/nodes/gemini.md` (new)

## Tests & Verification
Add unit tests in `crates/caviar-nodes/src/gemini.rs`:
- Request body builder test: verifies `systemInstruction`, `contents`, `responseMimeType`, and `responseJsonSchema` are constructed accurately from a `CustomTypeDto`.
- Response parser test: verifies text extraction, `usageMetadata` mapping, `extract_json_value` fallback, and `.with_output(...)` on malformed JSON.
- Config test: verifies `nodes.gemini.api_key` is marked secret and redacted as `**HIDDEN**`.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd web && npm run build
```
