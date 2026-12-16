# Task 03: Missing Values Default to `null` (and Fail Only on Required Fields)

## Dependencies
None.

## Goal
When evaluating expressions or `{{ ... }}` templates in a workflow node (such as `transform`, `switch`, or any node's input fields), referencing a property, array index, or unexecuted node that does not exist must resolve to `null` (`RRValue::None`) instead of throwing a `MissingReference` error.

Specifically:
1. Missing properties (`$opt`, `step.opt`, `$input.opt`, `$item.opt`), out-of-bounds indices (`items.99`), unexecuted node references (`untaken_branch.foo`), and missing `prev_output` (`$` on the first node) all resolve to `Ok(RRValue::None)`.
2. Mixed text templates (e.g. `"Tracking: {{$tracking}}"`) render `null` as `""` (empty string), matching how explicit `null` already renders.
3. Operators and built-in functions keep strict typing on `null` (so `==`, `!=`, `??`, `exists()`, `is_empty()` accept `null`, while ordering `< >`, boolean `! && ||`, and string/array functions like `lower()`/`contains()`/`len()` return a type error on `null`), **except `switch` cases**, which remain null-safe: if a `switch` case evaluates to `null` or fails with a null-operand type error, the case evaluates to `false` (matching existing behavior where missing fields didn't match a case, while genuine non-null type errors like `contains(42, "x")` still fail the node).
4. Required node input fields (declared `required: true` with `default: None` in `Node::inputs()`) fail cleanly at runtime if they are missing or resolve to `null`.

---

## Part 1: Resolve Missing Paths to `RRValue::None` (`crates/caviar-core/src/interpolate.rs`)

Update `InterpolationScope::resolve` in `crates/caviar-core/src/interpolate.rs`:

1. Instead of returning `Err(ExprError::MissingReference { .. })`:
   - When `binding` (`$item` / `$index`) has a nested `rest` path that is not found via `base.get_path(...)`, return `Ok(RRValue::None)`.
   - When `RefRoot::Prev` has `self.prev_output == None`, return `Ok(RRValue::None)`.
   - When `RefRoot::Node(id)` is not in `self.node_results`, return `Ok(RRValue::None)` (including `unexecuted_node.$branch` → `Ok(RRValue::None)`).
   - When `base.get_path(&path)` returns `None`, return `Ok(RRValue::None)`.
2. Update doc comments in `interpolate.rs` and `expr.rs` to reflect the new semantics (missing paths resolve to `null`).
3. Check `ExprError::MissingReference` and `InterpError::MissingReference`:
   - If nothing constructs them anymore, remove the dead variants (or keep if any external public contract requires it—check all workspace crates; `caviar-core` is an internal workspace crate, so removing dead variants keeps `match` arms clean and avoids dead code).

---

## Part 2: Null-Safe `switch` Cases vs Strict Expressions (`crates/caviar-core/src/expr.rs`, `crates/caviar-nodes/src/flow.rs`, `crates/caviar-core/src/engine.rs`)

### Why this matters
Previously, `Switch::run` and `preview_switch_input` caught `Err(ExprError::MissingReference { .. })` and treated that case as `false`. For example, a workflow with a `switch` case:
- `$amount > 10000`
- `contains(lower($vendor), "edp")`
- `$is_urgent`

previously evaluated to `false` when `$amount`, `$vendor`, or `$is_urgent` was absent. Now that missing paths resolve to `RRValue::None`, those expressions hit `compare(...)`, `as_str(...)`, or `as_bool(...)` with `RRValue::None`.

### How to handle it cleanly
1. In `crates/caviar-core/src/expr.rs`, distinguish a type error caused by `null` from a type error caused by a wrong non-null type:
   - Add `#[error("type error: {0}")] NullType(String)` (or a helper `fn type_err_for(v: &RRValue, msg: impl Into<String>) -> ExprError` that returns `ExprError::NullType(...)` when `v.is_none()` and `ExprError::Type(...)` otherwise).
   - Use `type_err_for` wherever a value's type is checked:
     - `as_bool(v, ctx)`
     - `Expr::Neg`
     - `compare(op, a, b)` (if `a.is_none() || b.is_none()`, return `ExprError::NullType(...)`)
     - `as_str(v, func)`
     - `as_array(v, func)`
     - `Func::Contains`, `Func::Len`, `to_cents`, `regex_extract` group arg, `sum` element check
   - Add a small helper method on `ExprError`:
     ```rust
     pub fn is_null_type(&self) -> bool {
         matches!(self, Self::NullType(_))
     }
     ```
   - Also check `eval_bool`: if `eval_expr` returns `Ok(RRValue::None)`, `as_bool` produces `Err(ExprError::NullType(...))`.
   - **Important**: Outside `switch` (e.g., in `transform` with `eval_expressions: true`, or inside `{{ lower($missing) }}`), `ExprError::NullType` is still an error with the exact same human-readable message (`type error: lower expects a string, found null`).
   - Verify `Expr::Coalesce` (`??`) and `Func::Exists`: both already handle `Ok(RRValue::None)` (return right-hand side / `false`). Note: `($missing > 10) ?? false` or `lower($missing) ?? ""` — keep `??` catching `Ok(RRValue::None)` (and optionally `Err(ExprError::NullType(_))`? No, keep `??` simple on `Ok(RRValue::None)` as before: `lower($missing ?? "")`).
   - Verify `Expr::And` and `Expr::Or`: short-circuiting still works (`exists($vendor) && contains($vendor, "edp")` never evaluates the RHS when `$vendor` is missing/null).
2. In `crates/caviar-nodes/src/flow.rs` (`Switch::run`) and `crates/caviar-core/src/engine.rs` (`preview_switch_input`):
   - Match:
     ```rust
     match eval_bool(&expr, &scope) {
         Ok(true) => ...,
         Ok(false) => {},
         Err(e) if e.is_null_type() => {},
         Err(e) => return NodeOutcome::fail(format!("case `{}`: {e}", case.key)),
     }
     ```
   - This guarantees:
     - `$missing == "paid"` → `false` (doesn't match)
     - `$missing != "paid"` → `true` (null is not `"paid"`, wait: note this is standard null equality!)
     - `$missing > 100` → `NullType` → treated as `false` in `switch`
     - `contains(lower($missing), "edp")` → `NullType` → treated as `false` in `switch`
     - `$missing_flag` → `NullType` → treated as `false` in `switch`
     - `contains(42, "edp")` → `ExprError::Type` → **fails** the switch node loudly!

---

## Part 3: Central Runtime Required-Field Check (`crates/caviar-core/src/engine.rs`)

In `crates/caviar-core/src/engine.rs` (around lines 899–915, right after `resolve_value(&step.input, &ctx.scope())` succeeds when `!node.skips_auto_interpolation()`):

Add a helper `check_required_inputs(fields: &[NodeField], input: &RRValue) -> Result<(), String>`:
- For each `field` in `node.inputs()` where `field.required && field.default.is_none()`:
  - Check `input.get(&field.name)`:
  - If it is `None` or `Some(RRValue::None)`:
    - Return `Err(format!("required input `{}` is missing or null", field.name))`.
- If `check_required_inputs` returns `Err(msg)`, return `NodeOutcome::fail(msg)`.
- Note: Do **not** run this check on nodes where `node.skips_auto_interpolation()` is `true` (`switch`, `transform`), because they handle their own raw inputs (and `transform` may legitimately output fields whose values are `null`).
- Verify every existing test across `crates/caviar-core`, `crates/caviar-nodes`, and `crates/caviar-server` passes with this check! (Check if any node marks a field `required` while expecting `null` or providing a custom error message tested by an existing test—if an existing test asserts a specific node-level error message, either keep the check aligned or note it in `index.md`.)

---

## Tests to Write & Update

1. **`crates/caviar-core/src/interpolate.rs`**:
   - Update tests that previously asserted `Err(InterpError::MissingReference)` so they now assert `Ok(RRValue::None)` (for standalone placeholders like `"{{$missing}}"`, `"{{step1.items.5.name}}"`, `"{{$}}"` when `prev_output: None`, `"{{unknown_node.field}}"`, `"{{unknown_node.$branch}}"`) and `Ok(RRValue::from("Hello "))` (for mixed strings like `"Hello {{parse_pdf.full_text}}"`).
   - Verify `??` fallback (`"{{$missing ?? \"fallback\"}}"`, `"{{$missing ?? 0}}"`) still works identically.
2. **`crates/caviar-core/src/expr.rs`**:
   - Update tests previously asserting `MissingReference` to assert `Ok(RRValue::None)`.
   - Add tests verifying:
     - `$missing == null` is `true`, `$missing == "x"` is `false`, `$missing != "x"` is `true`.
     - `exists($missing)` is `false`, `is_empty($missing)` is `true`.
     - `$missing > 10`, `lower($missing)`, `contains($missing, "a")`, `!$missing` return `Err(ExprError::NullType(_))`.
     - `contains(42, "a")` returns `Err(ExprError::Type(_))` (not `NullType`).
     - `map($items, "$item.optional")` produces `[val, null, ...]` without failing.
3. **`crates/caviar-nodes/tests/flow_and_human_nodes.rs`** & **`crates/caviar-core/tests/engine_integration.rs`**:
   - `Transform` with `eval_expressions: true` and `false` referencing missing optional fields produces `null` values in the output map without needing `?? null`.
   - `Switch` with `$missing > 10` or `contains($missing, "x")` falls through to `default` (returns `false`, does not fail), while `contains(42, "x")` fails the node.
   - Normal node with an optional field mapped to `"{{$missing_prop}}"` succeeds (treats field as unset), while a required field mapped to `"{{$missing_prop}}"` fails cleanly.
   - `preview_switch_input` and `preview_transform_input` in debug mode (`crates/caviar-nodes/tests/debug_mode.rs`) match runtime behavior.

---

## Files to Touch
- `crates/caviar-core/src/interpolate.rs`
- `crates/caviar-core/src/expr.rs`
- `crates/caviar-core/src/engine.rs`
- `crates/caviar-nodes/src/flow.rs`
- Existing tests referencing `MissingReference` (check via `grep -rn MissingReference crates/`)

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
