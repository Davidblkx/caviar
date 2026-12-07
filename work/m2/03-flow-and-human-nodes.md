# M2.3 — Built-in Flow & Human-in-the-Loop Nodes

## Goal
Implement the 7 **Flow** nodes (`start`, `end`, `switch`, `emit_event`, `deduplicate`, `delay`, `transform`) and 3 **Human** nodes (`await_validation`, `await_input`, `file_upload`) in `caviar-nodes`, with thorough unit and engine tests.

## Prerequisites
- M1.6

## Files to Create / Modify
- **Modify**: `crates/caviar-nodes/Cargo.toml`, `crates/caviar-nodes/src/lib.rs`
- **Create**:
  - `crates/caviar-nodes/src/flow.rs`
  - `crates/caviar-nodes/src/human.rs`
  - `crates/caviar-nodes/tests/flow_and_human_nodes.rs`

## Detailed Specification

1. **Flow Nodes (`crates/caviar-nodes/src/flow.rs`)**:
   - **`start`**:
     - Inputs: optional `passthrough` (none required).
     - Branches: `ok`.
     - Behavior: emits `Next { branch: "ok", value: ctx.job_input.clone(), events: [] }`.
   - **`end`**:
     - Inputs: optional `output` (`Any`, defaults to previous node output or empty map), optional `events` (`Array` of `{ name, data }`).
     - Branches: `[]` (terminal).
     - Behavior: returns `NodeOutcome::Complete { value, events }`.
   - **`switch`**:
     - Inputs: `cases` (`Array` of `{ key: String, label?: String, expr: String }`, required).
     - Dynamic `branches(&self, configured_input)`: reads `cases` array and emits one `NodeBranch` per `case.key` plus `"default"`.
     - Behavior: evaluates `case.expr` in order using `caviar_core::expr::eval_bool` against the current `InterpolationScope`; first truthy match returns `Next { branch: case.key, value: prev_output_or_empty, events: [] }`; if none match, routes to `"default"`.
     - *(Note: `Switch` needs raw expression strings in `cases` NOT pre-interpolated as templates, OR pass `InterpolationScope` on `NodeContext` so `Switch` evaluates `case.expr` directly! Keep `Switch` expressions clean and unmangled.)*
   - **`emit_event`**:
     - Inputs:
       - `events`: `Any` (required — accepts either `RRValue::String` or `RRValue::Array` of strings)
       - `data`: `Any` (optional, defaults to `{}`)
       - `split_array`: `Bool` (optional, default `false`)
       - `context`: `Map` (optional, attached to split payloads)
     - Branches: `ok` (`{ emitted_count: Int }`), `empty` (`{ emitted_count: 0 }`).
     - Behavior:
       - If `split_array == false`: emits 1 `EmittedEvent { name, data }` per event name → branch `"ok"`.
       - If `split_array == true`: requires `data` to be `RRValue::Array(items)` (fails if not an array). If `items.is_empty()` → branch `"empty"` with 0 events. Otherwise emits Cartesian product `events × items`, where each payload is `{ item, index, total, context }` → branch `"ok"`.
   - **`deduplicate`**:
     - Inputs:
       - `scope`: `String` (optional, defaults to `ctx.workflow_id.to_string()`)
       - `key`: `String` (single-item mode)
       - `items`: `Array` + `key_path`: `String` (array-filter mode)
       - `ttl_secs`: `Int` (optional expiration)
     - Branches:
       - Single mode: `new` (`{ key }`), `duplicate` (`{ key }`)
       - Array mode: `has_new` (`{ items: Array, count: Int, skipped_count: Int }`), `empty` (`{ items: [], count: 0, skipped_count: Int }`)
     - Behavior: uses `DedupRepo::check_and_insert`; fails if neither `key` nor `(items, key_path)` is provided.
   - **`delay`**:
     - Inputs: `duration_secs` (`Int`, optional) OR `until` (`String` ISO-8601 UTC timestamp, optional).
     - Branches: `ok`.
     - Behavior: computes `wake_at` (fails if neither provided or `duration_secs < 0`), returns `NodeOutcome::WaitUntil { wake_at, branch: "ok", value: prev_output_or_empty }`.
   - **`transform`**:
     - Inputs: `fields` (`Map` of `output_key -> expression_or_value`, required) and `eval_expressions: Bool` (optional, default `false` — when `true`, evaluates string values with `caviar_core::expr::eval_expr`; when `false`, uses already-interpolated `RRValue` values directly!).
     - Branches: `ok`.
     - Behavior: returns `Next { branch: "ok", value: RRValue::Map(result), events: [] }`.

2. **Human Nodes (`crates/caviar-nodes/src/human.rs`)**:
   All three follow the same pause/resume pattern:
   - On first run (`ctx.resume_payload.is_none()`): build `UserPromptSpec` and return `NodeOutcome::WaitUser { prompt }`.
   - On resume (`ctx.resume_payload.is_some()`): validate the payload and return `NodeOutcome::Next`.
   - **`await_validation`**:
     - Inputs: `title` (`String`, required), `message` (`String`, required), `links` (`Array` of `{ label, url }`, optional), `details` (`Any`, optional).
     - Branches: `approved` (`{ approved: Bool, note: String }`), `rejected` (`{ approved: Bool, note: String }`).
   - **`await_input`**:
     - Inputs: `title` (`String`, required), `message` (`String`, required), `fields` (`Array` of `{ name, label, field_type: "text"|"number"|"bool"|"select", required, options? }`, required), `links` (optional).
     - Branches: `submitted` (output map of submitted field values), `cancelled`.
   - **`file_upload`**:
     - Inputs: `title` (`String`, required), `message` (`String`, required), `accepted_extensions` (`Array` of strings like `[".pdf", ".csv"]`, optional), `allow_multiple` (`Bool`, default `false`), `links` (optional).
     - Branches: `uploaded` (`{ files: Array<{ filename, rel_path, size_bytes }> }`), `cancelled`.
     - Resume payload contains the workspace-relative file paths already saved to `workspace/<job_id>/` by the `/api/v1/jobs/{id}/resume` multipart handler.

3. **Registration Helper (`crates/caviar-nodes/src/lib.rs`)**:
   - Export `pub fn register_flow_and_human_nodes(registry: &mut NodeRegistry)` (will be combined into `register_all_nodes` in M2.5).

## Edge Cases & Gotchas
- **Important for `Switch` and `Transform`**: Make sure `caviar-core`'s engine does NOT prematurely interpolate raw `Switch` `cases[].expr` strings or `Transform` `fields` when `eval_expressions == true`! Either expose a `fn skips_auto_interpolation(&self) -> bool` hook on `Node` (default `false`, `true` for `Switch` and `Transform`) and expose `ctx.scope` on `NodeContext` so they evaluate expressions cleanly.
- If `deduplicate` is called in array mode and an element is missing `key_path`, return `NodeOutcome::Fail` with a clear message identifying the element index.

## Tests Required
- `flow_and_human_nodes.rs`:
  1. `Switch` routes to matching case, falls through to `default`, and dynamically declares handles from `cases`.
  2. `EmitEvent` with `split_array = false` (single & multi event), `split_array = true` (Cartesian product with `context`), and empty array (`empty` branch).
  3. `Deduplicate` in both single-key (`new` then `duplicate`) and array mode (`has_new` filtering seen items, then `empty`).
  4. `Delay` pauses in `WaitingTime` and resumes cleanly.
  5. `Transform` with `eval_expressions = true` converts `"19.99"` via `to_cents` to `1999`.
  6. `AwaitValidation` (`approved` and `rejected`), `AwaitInput` (`submitted` with typed fields), and `FileUpload` (`uploaded` with workspace file list).

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M2.3** in `work/index.md`.
