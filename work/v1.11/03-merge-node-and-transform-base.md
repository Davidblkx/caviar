# Task 03: `merge` Flow Node & Optional `base` Pass-Through on `transform` (#29)

## Dependencies
- None.

## Goal
Eliminate boilerplate field-by-field mapping when multiple workflow branches converge:
1. Add a dedicated **`merge`** flow node (`NodeCategory::Flow`) that converges paths into one stable node ID and passes through `value` (defaulting to `{{$}}`, or explicit expressions like `{{$parsed ?? $}}`), with full `output_type_id` support in Workflow Studio.
2. Add an optional **`base`** input to **`transform`** (making `fields` optional when `base` is provided) so users can pass through a base map (or non-map value when `fields` is omitted) and selectively override or add keys on top.

---

## Detailed Changes

### 1. Backend: `Merge` Node & `Transform.base` (`crates/caviar-nodes/src/flow.rs` & `lib.rs`)

1. **Add `pub struct Merge;` in `crates/caviar-nodes/src/flow.rs`**:
   - `key`: `"merge"`
   - `name`: `"Merge"`
   - `category`: `NodeCategory::Flow`
   - `description`: `"Converges multiple workflow branches into one stable node id. Passes through `value` (default `{{$}}`, e.g. `{{$parsed ?? $}}`) unchanged."`
   - `inputs()`:
     ```rust
     vec![NodeField::optional(
         "value",
         T::Any,
         "Value to emit (default: previous node output `{{$}}`; e.g. `{{$parsed ?? $}}`)",
     )]
     ```
   - `branches(&self, _: &RRValue)`:
     ```rust
     vec![NodeBranch::new("ok", "Next", "Always")]
     ```
   - `skips_auto_interpolation(&self) -> bool { true }`
     (So omitted/blank `value` can be distinguished cleanly from an explicit expression that resolves to `null`.)
   - `run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome`:
     - Check `input.get("value")`:
       - If `None`, `Some(RRValue::None)`, or `Some(RRValue::String(s))` where `s.trim().is_empty()`:
         return `NodeOutcome::next("ok", ctx.prev_output.clone().unwrap_or(RRValue::None))`.
       - Otherwise:
         resolve with `resolve_value(raw, &ctx.scope())` (failing with `field \`value\`: {e}` on error) and return `NodeOutcome::next("ok", resolved)`.
2. **Register `flow::Merge` in `crates/caviar-nodes/src/lib.rs`**:
   - In `register_flow_and_human_nodes`, add `registry.register(Arc::new(flow::Merge))?;` (alongside `Transform`), and update the doc comment list.
3. **Extend `Transform` in `crates/caviar-nodes/src/flow.rs`**:
   - Update `description()` to mention optional `base` pass-through and `fields` overrides.
   - Update `inputs()`:
     ```rust
     vec![
         NodeField::optional(
             "base",
             T::Any,
             "Starting value or map to pass through (e.g. `{{$}}` or `{{$parsed ?? $}}`); `fields` override or add keys on top",
         ),
         NodeField::optional(
             "fields",
             T::Map,
             "output key → template, expression or value (overrides `base` when set)",
         ),
         NodeField::optional(
             "eval_expressions",
             T::Bool,
             "Treat string values as expressions",
         )
         .with_default(false),
     ]
     ```
   - Extract a shared helper for evaluating one `transform` value (`eval_transform_val(raw: &RRValue, eval: bool, scope: &InterpolationScope<'_>) -> Result<RRValue, String>`):
     - `RRValue::String(s) if eval && !s.contains("{{")` → `parse_expr(s).and_then(|e| eval_expr(&e, scope))`
     - `RRValue::String(s)` → `resolve_str(s, scope)`
     - `other` → `resolve_value(other, scope)`
   - Update `Transform::run`:
     - Parse `eval` as today.
     - Determine optional `raw_base`: `opt(&input, "base")` filtered to ignore blank strings (`!matches!(v, RRValue::String(s) if s.trim().is_empty())`).
     - Determine optional `fields`:
       - `match opt(&input, "fields")`:
         - `None` → `None`
         - `Some(RRValue::Map(m))` → `Some(m)`
         - `Some(_)` → return `NodeOutcome::fail("`fields` must be a map")`
     - If `raw_base.is_none() && fields.is_none()`:
       return `NodeOutcome::fail("`transform` requires `base` or `fields`")`.
     - Evaluate `base_val` if `raw_base` is `Some(raw)` (error prefixed with ``base: ``).
     - Combine:
       - If `fields` is `None` or `Some(m)` with `m.is_empty()`:
         - If `let Some(val) = base_val`: return `NodeOutcome::next("ok", val)` (allows non-map pass-through such as arrays or scalars when no field overrides are set).
         - Else (no `base`, empty `fields: {}`): return `NodeOutcome::next("ok", RRValue::empty_map())` (preserves existing behavior).
       - If `fields` is `Some(m)` (non-empty):
         - Starting map:
           - If `Some(RRValue::Map(mut base_map)) = base_val`: use `base_map`.
           - If `Some(other) = base_val`: return `NodeOutcome::fail(format!("`base` must resolve to a map when `fields` are set, got {}", other.type_name()))`.
           - If `None`: `BTreeMap::new()`.
         - For each `(key, raw)` in `m`: evaluate via `eval_transform_val` (error prefixed with ``field `{key}`: ``) and `result_map.insert(key.clone(), val)`.
         - Return `NodeOutcome::next("ok", RRValue::Map(result_map))`.

### 2. Backend: Workflow Validation & Debug Preview (`crates/caviar-core`)

1. **Workflow validation (`crates/caviar-core/src/workflow.rs`)**:
   - In `validate_workflow`, when `node.node_key == "transform"`:
     - Check that at least one of `base` (non-null and not blank string) or `fields` (non-null) is present; if neither is set, push `ValidationIssue::node(key, Some("input"), "`transform` requires `base` or `fields`")`.
     - If `fields` is present and not null and not a map, push `ValidationIssue::node(key, Some("input.fields"), "`fields` must be a map")`.
2. **Debug input preview (`crates/caviar-core/src/engine.rs`)**:
   - In `resolve_preview_input`:
     - Add `"merge" => preview_merge_input(&step.input, scope),`
       - When `value` is missing/null/blank string, return `{ "value": <prev_output or null> }`.
       - Otherwise resolve `value` with `resolve_value` and return `{ "value": <resolved> }`.
     - Update `preview_transform_input` to mirror `Transform::run`:
       - Support optional `base` (evaluated with the same `eval_expressions` rule) and optional `fields`.
       - Fail if neither is set or if `fields` is not a map or if `fields` is non-empty and `base` is not a map.
       - Return JSON containing `eval_expressions`, plus `base` (when set) and `fields` (when set), so the Debug Panel accurately previews both `base` and overridden `fields`.

### 3. Frontend: Workflow Studio Support

1. **`web/src/features/workflows/components/TransformFieldsEditor.tsx`**:
   - Add optional prop `hasBase?: boolean`.
   - When `hasBase` is `true`:
     - Use placeholder `"Inherited from base (override optional)"` for typed fields instead of `"Required: {{…}} or expression"`.
     - Do not show the amber warning `"Some required fields of ... have no value"` (since `base` supplies them at runtime); optionally show a muted hint `"Unset fields are inherited from base."` when a type is selected.
2. **`web/src/features/workflows/components/NodeInspector.tsx`**:
   - Pass `hasBase={typeof node.data.input.base === "string" ? node.data.input.base.trim() !== "" : node.data.input.base !== undefined && node.data.input.base !== null}` to `TransformFieldsEditor`.
   - For `entry.key === "transform" && field.name === "base"`: render `ExpressionInput` with `placeholder="{{$}} or {{$parsed ?? $}}"` and `mode={node.data.input.eval_expressions === true && !(typeof raw === "string" && raw.includes("{{")) ? "expression" : "template"}` (matching `TransformFieldsEditor`).
   - For `entry.key === "merge" && field.name === "value"`: render `ExpressionInput` with `placeholder="{{$}} (default) or {{$parsed ?? $}}"`.
   - Note: `NodeInspector.tsx` already shows `OutputTypeField` for every node except `gemini`, and `typedBranchesFor` in `web/src/features/workflows/graphUtils.ts` already attaches `output_type_id` fields onto the `"ok"` branch — verify `merge` gets full `output_type_id` + `+ Var` support automatically!
3. **`web/src/features/workflows/graphUtils.ts`**:
   - In `branchesFor`: for `transform`, if `input.fields` is an object, keep emitting its keys as output fields (and `typedBranchesFor` overlays `output_type_id` fields on top, which already works cleanly when `fields` is omitted and `base` + `output_type_id` are set).

### 4. Tests & Documentation

1. **Node & workflow integration tests (`crates/caviar-nodes/tests/flow_and_human_nodes.rs`)**:
   - `merge` tests:
     - Default (no `value` input) passes through `$` (`prev_output`) verbatim across converging branches (e.g., `switch` → Path A / Path B → `merge` → downstream node referencing `{{merge.provider}}`).
     - Explicit `value: "{{$parsed ?? $}}"` unifies a branch producing `{ parsed: { a: 1 } }` and a branch producing `{ a: 2 }` into a single shape at `{{merge.a}}`.
     - Explicit `value` resolving to `null` emits `null` (does not fall back to `$`).
     - Non-map pass-through (array / scalar) works cleanly.
   - `transform` + `base` tests:
     - `base: "{{$}}"` with `fields` overrides one key, adds a new key, and preserves all remaining keys from `base`.
     - `base: "{{$parsed ?? $}}"` with `eval_expressions: true` (e.g., `base: "$parsed ?? $"`) works cleanly.
     - `base` without `fields` passes through maps, arrays, and scalars unchanged.
     - `base` resolving to a non-map (e.g. array/string) WITH non-empty `fields` fails with a clear error.
     - Neither `base` nor `fields` fails validation and runtime execution.
2. **Debug preview test (`crates/caviar-nodes/tests/debug_mode.rs`)**:
   - Verify Debug step preview works for `merge` and for `transform` with `base` + optional `fields`.
3. **Documentation**:
   - Create `docs/nodes/merge.md` documenting inputs, branches/outputs, converging-branch examples (including `gemini` + `await_input` with `value: "{{$parsed ?? $}}"` and setting an Output Type), and tips.
   - Update `docs/nodes/transform.md` to document optional `base` and optional `fields`, with a pass-through + override example.
   - Update `docs/nodes/README.md` to add `merge` under Flow nodes and update `transform`'s summary.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
