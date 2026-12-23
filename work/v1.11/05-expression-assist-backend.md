# Task 05: Expression Assistant — Backend Config, Model Registry & Assist API (#31)

## Dependencies
- Recommended after **Task 02** (so `concat(...)` is already in `Func::catalog()` and `docs/templates-and-expressions.md`).

## Goal
Add the server-side configuration, model resolution, and LLM-backed expression assistant endpoints (`GET /api/v1/expressions/assist/models` and `POST /api/v1/expressions/assist`) so Workflow Studio's full input editor can ask an LLM to generate or refine Caviar expressions, templates, or JSON using the current workflow, variables/live debug previews, and Caviar's expression docs — with secret redaction, real parser validation, and automatic single-retry self-repair.

---

## Detailed Changes

### 1. Configuration (`crates/caviar-core/src/config.rs`)

1. Add a new setting under a `"Studio"` section in `default_schema()`:
   ```rust
   // Studio
   ConfigFieldSchema::new(
       "Studio",
       "studio.assistant.models",
       "Expression assistant models",
       "One model per line (or comma-separated) prefixed with provider: `gemini/<model>` or `openrouter/<model>`. Reuses the configured Gemini / OpenRouter API keys. Leave empty to use each provider's default model.",
       T::String,
       "",
   ),
   ```
2. Add a small unit test in `crates/caviar-core/src/config.rs` confirming `studio.assistant.models` is in `default_schema()` with default `""` and is not marked secret.

### 2. Protocol DTOs (`crates/caviar-protocol/src/workflows.rs`)

Add OpenAPI-annotated DTOs for the assistant endpoints:

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssistProviderDto {
    Gemini,
    Openrouter,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistModelOptionDto {
    /// Canonical provider-prefixed id, e.g. `gemini/gemini-2.5-flash` or `openrouter/anthropic/claude-sonnet-4`.
    pub id: String,
    pub provider: AssistProviderDto,
    /// Model name passed to the upstream provider API.
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistModelsResponse {
    /// Available models (filtered to providers with a configured API key).
    pub models: Vec<AssistModelOptionDto>,
    /// Default model id (prefers Gemini default/configured model, falls back to OpenRouter).
    pub default_model: Option<String>,
    pub gemini_configured: bool,
    pub openrouter_configured: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssistChatRoleDto {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistChatMessageDto {
    pub role: AssistChatRoleDto,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistVariableDto {
    pub expr: String,
    pub value_type: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistVariableGroupDto {
    pub title: String,
    pub vars: Vec<AssistVariableDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistExpressionRequest {
    /// Optional `gemini/<model>` or `openrouter/<model>`. Uses the resolved default when omitted.
    #[serde(default)]
    pub model: Option<String>,
    pub mode: ExpressionModeDto,
    #[serde(default)]
    pub expected_json_kind: ExpectedJsonKindDto,
    pub node_id: String,
    #[serde(default)]
    pub node_key: Option<String>,
    pub field_name: String,
    #[serde(default)]
    pub field_description: Option<String>,
    /// Current text in the editor (may be empty).
    #[serde(default)]
    pub current_value: String,
    /// Conversation history ending with the latest user instruction (at least 1 message).
    pub messages: Vec<AssistChatMessageDto>,
    /// Available variable groups computed by Studio (including live debug previews).
    #[serde(default)]
    pub variables: Vec<AssistVariableGroupDto>,
    /// Current unsaved workflow graph (`{ nodes, edges }`), redacted server-side before prompting.
    #[serde(default)]
    pub workflow: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistExpressionResponse {
    pub expression: String,
    pub explanation: String,
    /// Resolved `provider/model` id that answered.
    pub model: String,
    pub valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub validation_error: Option<String>,
    /// True when the first model reply had a syntax error and automatic self-repair succeeded.
    pub repaired: bool,
}
```

### 3. Shared Validation Helper & `AppState` (`crates/caviar-server`)

1. **`crates/caviar-server/src/lib.rs`**:
   - Add `pub gemini_api_base: String` to `AppState` (initialized to `caviar_nodes::gemini::GEMINI_API.to_owned()`, or `"https://generativelanguage.googleapis.com/v1beta".to_owned()` if `caviar-nodes` is not a direct dep — check `crates/caviar-server/Cargo.toml` first!), mirroring `github_api_base` so integration tests can point Gemini requests at a local mock HTTP server.
2. **`crates/caviar-server/src/catalog_api.rs`**:
   - Make a `pub(crate) fn validate_source(source: &str, mode: ExpressionModeDto, expected_json_kind: ExpectedJsonKindDto) -> Result<(), (String, Option<usize>)>` helper shared by `validate_expression` and the new assistant module.
   - Wire the new assistant routes into `catalog_api::routes()` (or mount `expression_assist::routes()` alongside `catalog_api::routes()` in `crates/caviar-server/src/lib.rs`).

### 4. Expression Assistant Module (`crates/caviar-server/src/expression_assist.rs`)

Create `crates/caviar-server/src/expression_assist.rs` implementing:

1. **Model parsing & resolution**:
   - Parse `studio.assistant.models` by splitting on `\n` and `,`, trimming whitespace, skipping blanks.
   - Accept `<provider>/<model>` where `<provider>` is case-insensitively `"gemini"` or `"openrouter"` and `<model>` is non-empty (normalize canonical ID to lowercase prefix: `gemini/<model>` or `openrouter/<model>`). Ignore malformed lines cleanly.
   - Read `nodes.gemini.api_key`, `nodes.gemini.default_model`, `nodes.openrouter.api_key`, `nodes.openrouter.base_url`, `nodes.openrouter.default_model`.
   - Build deduplicated `models: Vec<AssistModelOptionDto>` (only including providers whose API key is non-empty):
     - Add configured `studio.assistant.models` entries whose provider has a key.
     - Ensure `gemini/<nodes.gemini.default_model>` (when Gemini key + default model are non-empty) and `openrouter/<nodes.openrouter.default_model>` (when OpenRouter key + default model are non-empty) are present in the list if not already listed.
   - **Default model rule**:
     - If Gemini is configured: prefer `gemini/<nodes.gemini.default_model>` (if non-empty), else the first `gemini/...` entry in `models`.
     - Else if OpenRouter is configured: prefer `openrouter/<nodes.openrouter.default_model>` (if non-empty), else the first `openrouter/...` entry in `models`.
     - Else: `None`.
   - When `POST /api/v1/expressions/assist` specifies `model`:
     - Parse `<provider>/<model>` (accepting either one from `models` or any valid `gemini/<m>` / `openrouter/<m>` as long as that provider's API key is configured).
     - Return `ApiError::bad_request` if no provider is configured, if the requested provider has no API key, or if `messages` is empty / last message is blank.

2. **Context assembly & secret redaction**:
   - Embed Caviar's live expression docs at compile time:
     ```rust
     const EXPR_DOCS: &str = include_str!("../../../docs/templates-and-expressions.md");
     ```
     Also append a compact list of `Func::catalog()` signatures so any newly added function is guaranteed visible.
   - Redact secrets from **both**:
     - `req.workflow` (clone, run `crate::run_export::redact_secrets(&mut wf)`, serialize compactly, and truncate cleanly if > 24,000 chars with a `"... (truncated)"` note).
     - `req.variables` descriptions (run `redact_secrets` over a JSON representation of `variables` or redact string descriptions so live debug previews containing tokens/secrets never leave the server!).
   - Look up `state.registry.get(node_key)` (if `node_key` is provided) to include that node's official description and the target field's type/description.
   - Build a clear system prompt containing:
     - Role: Caviar workflow expression assistant.
     - Strict output contract: return ONLY a JSON object `{ "expression": "<string>", "explanation": "<short 1-2 sentence explanation>" }`.
     - Exact mode rules:
       - `expression`: bare Caviar expression with NO outer `{{ }}` (e.g. `map($files, "{ key: \"file\", file_id: $item.id }")`).
       - `template`: string containing `{{ ... }}` placeholders (whole-value `"{{ ... }}"` preserves non-string types like arrays/maps/ints).
       - `json`: valid JSON matching `expected_json_kind` (`any` / `array` / `map`), with optional `{{ ... }}` inside string values.
     - `EXPR_DOCS` + `Func::catalog()` summary.
     - Active node (`node_id`, `node_key`), field (`field_name`, description), current editor draft, available variable groups (highlighting `$` previous node vs node IDs vs `$input` and `live` values), and redacted workflow JSON.

3. **LLM provider calls** (timeout: `60s`, temperature: `0.1`):
   - **Gemini** (`POST {gemini_api_base}/models/{model}:generateContent` with `x-goog-api-key` header):
     - `systemInstruction`: system prompt.
     - `contents`: map `req.messages` (`user` → `"user"`, `assistant` → `"model"`).
     - `generationConfig`: `temperature: 0.1`, `responseMimeType: "application/json"`, `responseJsonSchema` enforcing `{ type: "object", properties: { expression: { type: "string" }, explanation: { type: "string" } }, required: ["expression", "explanation"] }`.
     - Exclude `{ "thought": true }` parts when extracting candidate text (same as `crates/caviar-nodes/src/gemini.rs`).
   - **OpenRouter** (`POST {base_url}/chat/completions` with `Bearer` auth):
     - `messages`: `[{ role: "system", content: system }, ...mapped conversation]`.
     - `temperature: 0.1`, `response_format: { "type": "json_object" }`.
     - Extract `choices[0].message.content`, parse JSON (stripping optional markdown ```` ```json ```` fences if present).
   - Parse `{ expression: String, explanation: String }`.

4. **Real parser validation & 1-shot self-repair**:
   - Call `validate_source(&reply.expression, req.mode, req.expected_json_kind)`.
   - If `Ok(())` → return `AssistExpressionResponse { ..., valid: true, validation_error: None, repaired: false }`.
   - If `Err((err_msg, pos))`:
     - Append the model's assistant turn (raw JSON) + a user repair turn:
       `"That output failed Caviar's syntax validator: {err_msg}{pos_suffix}. Fix the expression so it is valid for mode `{mode}` and return only the JSON object {\"expression\": ..., \"explanation\": ...}."`
     - Call the same provider/model **once** more.
     - Validate the repaired reply:
       - If `Ok(())` → return `valid: true, validation_error: None, repaired: true`.
       - If still `Err((err2, _))` (or retry call fails) → return the latest candidate with `valid: false, validation_error: Some(err2), repaired: false`.

5. **Routes & auth**:
   - `GET /api/v1/expressions/assist/models` (`_auth: RequireRead`) → `AssistModelsResponse`
   - `POST /api/v1/expressions/assist` (`_auth: RequireWrite`) → `AssistExpressionResponse`

### 5. Regenerate OpenAPI & TypeScript Schema

```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

### 6. Integration Tests (`crates/caviar-server/tests/expression_assist_api_test.rs`)

Add integration tests using a local mock HTTP server (`axum::serve` on `127.0.0.1:0`, pointing `state.gemini_api_base` and `nodes.openrouter.base_url` to it):
1. `GET /api/v1/expressions/assist/models`:
   - Neither key configured → empty `models`, `default_model: None`.
   - Gemini + OpenRouter configured with custom `studio.assistant.models` (mixed case `Gemini/...`, `OpenRouter/...`, plus invalid line ignored) → returns deduplicated list, defaults to Gemini default model.
   - Only OpenRouter configured → filters out `gemini/...` entries, falls back to OpenRouter default model.
2. `POST /api/v1/expressions/assist` (Gemini & OpenRouter):
   - Valid first-try response returns `valid: true, repaired: false` and resolved `model`.
   - Verifies secret values in `workflow` and `variables` are redacted (`[REDACTED]`) in the outbound HTTP request payload sent to the mock LLM!
   - Invalid first-try expression (e.g. `unknown_fn($x)` or unclosed `{{`) triggers exactly one repair request containing the validator error message, and returns `valid: true, repaired: true` when fixed.
   - Missing API key returns HTTP 400 with an actionable message.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
