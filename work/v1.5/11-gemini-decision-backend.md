# Task 11: `gemini_decision` Node Backend (Gemini Decisions API)

## Dependencies
- **Task 09** (`09-reusable-enum-types.md`) — uses `CustomTypeService::get_enum_options` to resolve `enum_type_id` on `choice` questions.

## Goal
Implement the **`gemini_decision`** workflow node backed by Google's **Gemini Decisions API** (`POST https://generativelanguage.googleapis.com/v1beta/decisions`, default model `gemini-decision-2`), reusing the existing `nodes.gemini.api_key` configuration:
1. Evaluates **1 to 1,000 typed questions** (`noul` yes/no, `choice` pick-from-list, `score` rubric rating) against a shared `input` in a single zero-output-token API call.
2. Supports **3 ways to supply `choice` criteria**:
   - Static map (`{ "billing": "Invoices and payments", ... }`)
   - Dynamic/static array of strings (`["Groceries", "Utilities"]` — e.g. from `{{cats.names}}` or `{{sql.values}}`) or array of objects (`[{ value/name, description? }]`)
   - Reusable Enum type (`enum_type_id` referencing a stored `CustomTypeKind::Enum`)
3. Supports **both single-item mode (`input`)** and **batch mode (`items` array)** — in batch mode, executes 1 Decisions API call per item with bounded concurrency (5 concurrent requests) and returns ordered `results` plus `low_confidence_count`.
4. Supports **single-question convenience outputs** (when `questions` has 1 entry, hoists `answer` / `choice` / `probability` / `score`, `confidence`, and `probabilities` to the top level alongside `answers.<key>`).
5. Supports optional **`min_confidence`** (`0.0..=1.0`), routing to a dedicated **`low_confidence`** branch (still carrying all answers!) whenever any question's confidence falls below the threshold.

---

## Part 1: Config Field (`crates/caviar-core/src/config.rs`)

Add `nodes.gemini.default_decision_model` right after `nodes.gemini.default_model` in the `"Gemini"` section of `crates/caviar-core/src/config.rs`:

```rust
ConfigFieldSchema::new(
    "Gemini",
    "nodes.gemini.default_decision_model",
    "Default decision model",
    "Gemini Decision model used by gemini_decision when model is left blank (e.g. gemini-decision-2).",
    T::String,
    "gemini-decision-2",
),
```

(No new API key needed — `gemini_decision` reuses `nodes.gemini.api_key`.)

---

## Part 2: `GeminiDecision` Node (`crates/caviar-nodes/src/gemini_decision.rs`)

Create `crates/caviar-nodes/src/gemini_decision.rs`, expose `pub mod gemini_decision;` in `crates/caviar-nodes/src/lib.rs`, and register `registry.register(Arc::new(gemini_decision::GeminiDecision::new(http.clone())))?;` in `register_io_external_nodes`.

### Struct & Constants
```rust
use crate::gemini::GEMINI_API;

const DEFAULT_DECISION_MODEL: &str = "gemini-decision-2";
const DECISION_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_QUESTIONS: usize = 1_000;
const MIN_OPTIONS: usize = 2;
const MAX_OPTIONS: usize = 255;
const BATCH_CONCURRENCY: usize = 5;

pub struct GeminiDecision {
    http: reqwest::Client,
    base_url: String,
}
```
Provide `GeminiDecision::new(http)` (using `GEMINI_API`) and `GeminiDecision::with_base_url(http, base_url)` (for mock server tests, matching `Gemini`).

### Node Metadata & Schema
- `key`: `"gemini_decision"`
- `name`: `"Gemini Decision"`
- `category`: `NodeCategory::IoExternal`
- `description`: `"Fast, zero-output-token classification and scoring via Google Gemini Decisions API (gemini-decision-2). Supports Yes/No (noul), Pick-from-list (choice), and Rubric rating (score)."`
- `default_retry_policy`: `RetryPolicy::default_network()`
- `inputs`:
  1. `NodeField::optional("input", T::Any, "Content to evaluate (text or JSON object; required unless `items` is set)")`
  2. `NodeField::optional("items", T::Array, "Batch mode: evaluate each item in its own Decisions call and return ordered `results`")`
  3. `NodeField::required("questions", T::Map, "Map of question_id -> { type: noul|choice|score, instructions, criteria?, enum_type_id?, threshold? }")`
  4. `NodeField::optional("min_confidence", T::Float, "Route to `low_confidence` if any answer's confidence is below this threshold (0.0–1.0)")`
  5. `NodeField::optional("model", T::String, "Decision model (default: nodes.gemini.default_decision_model)")`
  6. `NodeField::optional("max_input_chars", T::Int, "Truncate each input string to at most this many characters")`
- `branches(&self, _)`:
  1. `NodeBranch::new("ok", "Decided", "All questions evaluated (and above min_confidence if set)")`:
     - `NodeField::optional("answers", T::Map, "Map of question_id -> { type, answer/choice/score, probability?, probabilities?, confidence } (single-item mode)")`
     - `NodeField::optional("results", T::Array, "Per-item decision outputs in order (batch `items` mode)")`
     - `NodeField::optional("answer", T::Bool, "Shortcut when 1 noul question is configured")`
     - `NodeField::optional("choice", T::String, "Shortcut when 1 choice question is configured")`
     - `NodeField::optional("probability", T::Float, "Shortcut probability when 1 noul question is configured")`
     - `NodeField::optional("score", T::Float, "Shortcut expected score when 1 score question is configured")`
     - `NodeField::optional("confidence", T::Float, "Shortcut confidence when 1 question is configured")`
     - `NodeField::optional("probabilities", T::Map, "Shortcut per-option probabilities when 1 choice/score question is configured")`
     - `NodeField::required("lowest_confidence", T::Float, "Minimum confidence across all answered questions")`
     - `NodeField::required("min_confidence_met", T::Bool, "True when lowest_confidence >= min_confidence (or no threshold set)")`
     - `NodeField::required("model", T::String, "Decision model used")`
     - `NodeField::optional("usage", T::Map, "Token usage ({ input_tokens, output_tokens })")`
  2. `NodeBranch::new("low_confidence", "Low confidence", "Evaluated, but at least one answer was below min_confidence")`:
     - Same output fields as `ok` (so downstream can inspect answers or route to `await_validation`).

---

## Part 3: Question Resolution & Wire Request Building

### 1. Resolving `questions` Map (`ResolvedQuestion`)
Validate `questions` is a non-empty `RRValue::Map` with `1..=1000` entries. For each `(q_id, spec)` (validate `q_id` trimmed non-empty):
- `q_type = spec.get("type")` (string, required): `"noul"` | `"choice"` | `"score"`.
- `instructions = spec.get("instructions")` (string, required, trimmed non-empty).

1. **`noul`**:
   - Optional `threshold`: float in `0.0..=1.0` (default `0.5`).
   - Optional `criteria` map with `true_description` and/or `false_description` (also accept top-level `true_description` / `false_description` on `spec` as convenience!).
   - Wire JSON:
     ```json
     {
       "type": "noul",
       "instructions": "...",
       "criteria": { "true_description": "...", "false_description": "..." } // omitted if both empty
     }
     ```
2. **`choice`**:
   - Must specify **either** `enum_type_id` (UUID string) **or** `criteria` (not neither):
     - If `enum_type_id` is non-empty:
       - Parse UUID and load options via `ctx.domain.types.get_enum_options(uuid).await` (fails cleanly if unknown or not an `enum`).
       - Build `BTreeMap<String, String>` mapping `opt.value -> if opt.description.is_empty() { opt.value } else { opt.description }`.
     - Else convert `criteria`:
       - `RRValue::Map(m)`: each `(k, v)` → `k.trim() -> v_as_str.trim()` (fallback to `k` if description empty).
       - `RRValue::Array(arr)`:
         - If elements are `RRValue::String(s)`: map `s.trim() -> s.trim()` (dedup preserving valid non-empty strings).
         - If elements are `RRValue::Map(obj)`: extract key from `value` or `name` or `id` (string), and description from `description` (fallback to key).
         - Otherwise fail with descriptive message.
   - Validate `criteria.len() >= 2 && criteria.len() <= 255` (`"choice question `{q_id}` requires between 2 and 255 options, got {n}"`).
   - Wire JSON:
     ```json
     {
       "type": "choice",
       "instructions": "...",
       "criteria": { "Groceries": "Supermarkets and food", "Utilities": "Electricity, water, gas" }
     }
     ```
3. **`score`**:
   - `criteria` must be an `RRValue::Array` of `2..=255` non-empty strings (ordered lowest to highest).
   - Wire JSON:
     ```json
     {
       "type": "score",
       "instructions": "...",
       "criteria": ["Not urgent", "Somewhat urgent", "Immediate action needed"]
     }
     ```

### 2. Formatting `input` to String
Helper `format_decision_input(val: &RRValue, max_chars: Option<usize>) -> Result<String, String>`:
- `RRValue::String(s)` → `s.clone()`
- `RRValue::None` → error `"input must not be null"`
- Any other `RRValue` (Map, Array, Int, Float, Bool) → `serde_json::to_string(&val)` (compact JSON).
- Reject empty/whitespace-only resulting string.
- Apply `truncate_chars(&text, max)` if `max_input_chars` is set.

### 3. Wire Request (`POST {base_url}/decisions`)
```json
{
  "model": "gemini-decision-2",
  "input": "<formatted text>",
  "questions": { ... }
}
```
Headers:
- `x-goog-api-key: <api_key>`
- `content-type: application/json`

Reuse `status_outcome` and `transport_error` from `crates/caviar-nodes/src/util.rs` so HTTP 429 / 5xx automatically return `NodeOutcome::Retry` and 4xx auth/schema errors return `NodeOutcome::Fail`!

---

## Part 4: Resilient Response Parsing & Output Construction

Write a pure, unit-testable function:
`pub fn parse_decision_response(json: &Value, questions: &BTreeMap<String, ResolvedQuestion>, model: &str, min_confidence: Option<f64>) -> Result<ParsedDecision, String>`

### Parsing Rules
1. Locate answers map at `json.get("answers").or_else(|| json.get("results"))` (must be JSON object).
2. For each `(q_id, q_spec)` in `questions`:
   - Look up `raw = answers_obj.get(q_id)` (error if missing).
   - Extract `confidence` (`raw["confidence"].as_f64()`, fallback computed if absent: `prob.max(1.0 - prob)` for `noul`, max value in `probabilities` for `choice`).
   - Track `lowest_confidence = lowest_confidence.min(confidence)`.
   - Decode per question type:
     - **`noul`**:
       - Read `probability` from `raw["noul"].as_f64().or_else(|| raw["probability"].as_f64())`.
       - Compute `answer: bool = probability >= q_spec.threshold` (default `0.5`).
       - Normalized answer map: `{ "type": "noul", "answer": answer, "probability": probability, "confidence": confidence }`.
     - **`choice`**:
       - Read `choice` from `raw["choice"].as_str().or_else(|| raw["selectedOption"].as_str())`.
       - Read `probabilities` map from `raw["probabilities"]` (default `{}`).
       - Normalized answer map: `{ "type": "choice", "choice": choice, "probabilities": probabilities, "confidence": confidence }`.
     - **`score`**:
       - Read `score` from `raw["score"].as_f64()`.
       - Read `probabilities` map from `raw["probabilities"]` (default `{}`).
       - Normalized answer map: `{ "type": "score", "score": score, "probabilities": probabilities, "confidence": confidence }`.
3. Extract `usage` if present from `json.get("usage").or_else(|| json.get("usageMetadata"))`:
   - `input_tokens`: `u["input_tokens"].or(u["inputTokenCount"])`
   - `output_tokens`: `u["output_tokens"].or(u["outputTokenCount"]).unwrap_or(0)`
4. Build single-item output `RRValue::Map`:
   - `answers`: map of `q_id -> normalized_answer`
   - If `questions.len() == 1`, ALSO insert the single answer's fields (`answer` / `choice` / `probability` / `score`, `confidence`, `probabilities`) directly at the top level!
   - `lowest_confidence`, `min_confidence_met: min_confidence.is_none_or(|t| lowest_confidence >= t)`, `model`, and optional `usage`.

### Batch Mode (`items` Array)
When `items` is provided (and `input` is absent/null):
- If `items` is empty: return `NodeOutcome::next("ok", { results: [], total: 0, low_confidence_count: 0, lowest_confidence: 1.0, min_confidence_met: true, model })`.
- Otherwise run 1 Decisions API request per item using bounded concurrency (`tokio::sync::Semaphore::new(BATCH_CONCURRENCY)` + `tokio::task::JoinSet` or `futures`), preserving original item order!
- If any item hits a retryable error (`Retry`), return `NodeOutcome::Retry`; if any item fails permanently, return `NodeOutcome::Fail` with item index & reason.
- Aggregate:
  - `results`: array of each item's single-item output map (also including `index: i64`!).
  - `total`: `results.len() as i64`
  - `low_confidence_count`: count of items where `!item.min_confidence_met`
  - `lowest_confidence`: min across all items
  - `min_confidence_met`: `low_confidence_count == 0`
  - `usage`: summed `{ input_tokens, output_tokens }` across items (when usage present)
  - Route to `"low_confidence"` if `!min_confidence_met`, else `"ok"`.

---

## Tests to Write

In `crates/caviar-nodes/src/gemini_decision.rs` (unit tests + mock HTTP tests using `axum` / `tokio::net::TcpListener`, matching `crates/caviar-nodes/src/gemini.rs` tests!):
1. **Single-question `noul` (`true`/`false`)**: verifies request body (`POST /decisions`, `x-goog-api-key`, `model: "gemini-decision-2"`), top-level shortcut `answer: true, probability: 0.94, confidence: 0.94`, and `answers.has_invoice`.
2. **Multi-question (`noul` + `choice` + `score`)**: verifies all 3 question types serialize accurately (`choice` criteria map, `score` criteria array) and parse cleanly into `answers.<key>` without top-level collision.
3. **Dynamic `choice` criteria formats**:
   - String array `["Groceries", "Utilities"]` → converted to `{"Groceries": "Groceries", "Utilities": "Utilities"}`.
   - Object array `[{"name": "Utilities", "description": "Power & water"}, {"name": "Rent"}]` → converted properly.
   - `enum_type_id` pointing to a stored `CustomTypeKind::Enum` → loads values + descriptions from `ctx.domain.types`.
   - Validation error when `< 2` or `> 255` options.
4. **`min_confidence` routing**:
   - Confidence `0.62` with `min_confidence: 0.8` → takes `"low_confidence"` branch with `min_confidence_met: false` and full `answers` still attached.
   - Confidence `0.95` with `min_confidence: 0.8` → takes `"ok"` branch with `min_confidence_met: true`.
5. **Batch `items` mode**:
   - 3 items evaluated via mock server → returns ordered `results` of length 3, summed `usage`, and routes to `"low_confidence"` when 1 item falls below `min_confidence`.
6. **Error handling**:
   - Missing API key → `Fail`.
   - HTTP 429 / 503 → `Retry`; HTTP 400 → `Fail`.
   - Both `input` and `items` omitted → `Fail`.

---

## Files to Touch
- `crates/caviar-core/src/config.rs`
- `crates/caviar-nodes/src/gemini_decision.rs` (new)
- `crates/caviar-nodes/src/lib.rs`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
