# Task 02: LLM JSON Extraction Fallback & Failed Step Output in UI

## Dependencies
None.

## Goal
1. Make LLM JSON parsing resilient to weaker models that wrap JSON in extra commentary or Markdown fences by falling back to extracting the substring between the first `{` and last `}` (and if that fails, first `[` and last `]`).
2. Record raw/partial output on failed or retried node steps so that when JSON parsing (or any node) still fails, the user can inspect the raw LLM output in both the **Job Detail** page and the **Studio Debug Panel**.

---

## Part 1: Shared JSON Extraction Helper (`crates/caviar-nodes`)

Create a reusable helper `extract_json_value(raw: &str) -> Result<serde_json::Value, serde_json::Error>` in `crates/caviar-nodes/src/util.rs` (so both `OpenRouter` and the upcoming `Gemini` node in Task 06 can share it):

1. Trim `raw`, strip outer Markdown code fences (reuse/move `strip_code_fence` from `crates/caviar-nodes/src/external.rs:28-38`).
2. Try `serde_json::from_str::<serde_json::Value>(stripped)`. If `Ok(v)`, return `Ok(v)`.
3. Fallback 1 (object): find first `'{'` and last `'}'` in `raw`. If `start < end`, try `serde_json::from_str::<serde_json::Value>(&raw[start..=end])`. If `Ok(v)`, return `Ok(v)`.
4. Fallback 2 (array): find first `'['` and last `']'` in `raw`. If `start < end`, try `serde_json::from_str::<serde_json::Value>(&raw[start..=end])`. If `Ok(v)`, return `Ok(v)`.
5. Otherwise, return the original `Err` from step 2.

### Unit Tests for `extract_json_value`
- Pure JSON object: `{"a": 1}` → `Ok`
- Fenced JSON: ```` ```json\n{"a": 1}\n``` ```` → `Ok`
- Prose before and after JSON: `Here is the result:\n{"a": 1}\nHope this helps!` → `Ok`
- Prose around fenced JSON: `Sure!\n```json\n{"a": 1}\n```\nLet me know.` → `Ok`
- Prose around JSON array: `Items: [1, 2, 3] done.` → `Ok`
- Unparseable garbage: `Sorry, I cannot help with that.` → `Err`

---

## Part 2: Carrying Failed/Partial Output Through `NodeOutcome` & `NodeTraceEntry`

### Important Engine Invariant
Do **not** blindly insert failed outputs into `results_json`, because `Engine::execute_single_step` (`crates/caviar-core/src/engine.rs:809-818`) checks `results.contains_key(&step.id)` to detect already-completed `WaitUntil` steps, and retries / DLQ `RetryMode::Step` re-run `current_node_id`. Instead, attach the optional output directly to `NodeTraceEntry` (stored in `trace_json`), which records every attempt cleanly!

### Required Backend Changes
1. **`crates/caviar-core/src/node.rs`**:
   - Add `output: Option<RRValue>` to `NodeOutcome::Retry` and `NodeOutcome::Fail`:
     ```rust
     Retry {
         reason: String,
         after: Option<Duration>,
         output: Option<RRValue>,
     },
     Fail {
         reason: String,
         events: Vec<EmittedEvent>,
         output: Option<RRValue>,
     },
     ```
   - Keep existing constructors (`NodeOutcome::retry(reason)`, `NodeOutcome::retry_after(reason, after)`, `NodeOutcome::fail(reason)`, `NodeOutcome::fail_with_events(...)`) setting `output: None` so existing call sites stay unchanged.
   - Add a fluent builder method:
     ```rust
     pub fn with_output(mut self, value: RRValue) -> Self
     ```
     that sets `output = Some(value)` on `Retry` and `Fail`.
2. **`crates/caviar-core/src/engine.rs`**:
   - Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub output: Option<RRValue>` to `NodeTraceEntry` (around line 60).
   - Ensure backwards compatibility: existing `trace_json` rows in SQLite without `"output"` deserialize cleanly via `#[serde(default)]`.
   - In `execute_single_step` (lines 849-869, 1020-1065), when handling `NodeOutcome::Retry { reason, after, output }` and `NodeOutcome::Fail { reason, events, output }`, pass `output` into the `NodeTraceEntry` pushed to `trace`.
3. **`crates/caviar-protocol/src/jobs.rs`** (and wherever `NodeTraceEntryDto` is mapped in `crates/caviar-server/src/jobs_api.rs`):
   - Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub output: Option<serde_json::Value>` to `NodeTraceEntryDto`.
   - Map `entry.output` to `serde_json::Value` when converting `NodeTraceEntry` → `NodeTraceEntryDto`.
4. **`crates/caviar-nodes/src/external.rs` (`OpenRouter::run`)**:
   - Replace `strip_code_fence` + `serde_json::from_str` (lines 199-209) with `extract_json_value(&reply)`.
   - On `Err(e)`, return:
     ```rust
     NodeOutcome::retry(format!("the reply is not valid JSON: {e}"))
         .with_output(RRValue::Map(out))
     ```
     where `out` already contains `text` (raw reply), `model`, and `usage`!
   - Add unit test in `crates/caviar-nodes/src/external.rs` (or `engine.rs`) verifying that a failed JSON parse populates `trace_entry.output` with `{ text, model, ... }`.

---

## Part 3: Displaying Failed Output in the Web UI

1. Regenerate OpenAPI and TS types:
   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   cd web && npm run gen:api
   ```
2. **`web/src/features/jobs/JobDetailPage.tsx`** (`StepPanel`, lines 218-286):
   - Inside each trace attempt card (lines 258-269), if `s.output !== undefined && s.output !== null`, render a collapsible or inline "Failed output" block:
     - If `s.output` is an object containing a string `text` field, render `text` prominently in a scrollable `<pre className="max-h-64 overflow-auto whitespace-pre-wrap [overflow-wrap:anywhere] ...">` (plus the full JSON below or toggleable), otherwise render formatted JSON (`JSON.stringify(s.output, null, 2)`).
   - Also in the `Output` section (lines 272-275): if `view.results[selected]` is absent, check the latest trace entry for `selected` that has `output` and show it labeled as **"Output (failed attempt)"** instead of `"No output recorded."`.
3. **`web/src/features/workflows/components/DebugPanel.tsx`**:
   - In the `Output` tab (around lines 78-87 and 362-417), include nodes that appear in `debugJob.trace` with `output != null` even if they are not in `results` (marking them with a red/amber `failed` badge).
   - When selected, display their failed `output` (highlighting `.text` if present, plus `JsonTreeViewer` for the full payload).

---

## Files to Touch
- `crates/caviar-core/src/node.rs`
- `crates/caviar-core/src/engine.rs`
- `crates/caviar-nodes/src/util.rs`
- `crates/caviar-nodes/src/external.rs`
- `crates/caviar-protocol/src/jobs.rs`
- `crates/caviar-server/src/jobs_api.rs`
- `web/openapi.json` & `web/src/api/schema.d.ts` (generated)
- `web/src/features/jobs/JobDetailPage.tsx`
- `web/src/features/workflows/components/DebugPanel.tsx`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api && npm run build
```
