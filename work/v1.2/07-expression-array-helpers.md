# Task 07: Inline Array Helper Functions in Expression Engine

## Dependencies
None.

## Goal
Extend `crates/caviar-core/src/expr.rs` with pure, ergonomic array helper functions so simple array operations (filtering, mapping, plucking a field, joining, summing, getting first/last) work directly inside `transform` and `switch` expressions without needing a sub-workflow.

---

## Functions to Add (`crates/caviar-core/src/expr.rs`)

Add these variants to `Func` and `Func::parse` / `eval_func`:

| Function | Signature | Behavior |
|---|---|---|
| `first` | `first(array)` | Returns first element, or `RRValue::Null` if empty. Errors if argument is not an array. |
| `last` | `last(array)` | Returns last element, or `RRValue::Null` if empty. Errors if argument is not an array. |
| `pluck` | `pluck(array, path)` | For each element in `array`, resolves dot-separated `path` (e.g. `"amount"` or `"customer.name"`). Missing keys yield `RRValue::Null`. |
| `filter` | `filter(array, expr_str)` | Parses `expr_str` once via `parse_expr`, then evaluates it for each element with a child scope binding `$item` (current element) and `$index` (0-based `Int`) while preserving outer scope variables. Keeps elements where the result is truthy (`is_truthy`). |
| `map` | `map(array, expr_str)` | Parses `expr_str` once via `parse_expr`, evaluates for each element with `$item` and `$index` bound in child scope, returns `RRValue::Array` of results. |
| `find` | `find(array, expr_str)` | Same as `filter`, returning the first matching element or `RRValue::Null` if none match. |
| `join` | `join(array, sep)` | Converts each non-null element to string and joins with `sep` (string). |
| `flatten` | `flatten(array)` | Flattens one level of nested arrays (non-array elements are kept as-is). |
| `unique` | `unique(array)` | Deduplicates elements preserving first-seen order (by `RRValue` equality). |
| `sum` | `sum(array)` | Sums numeric elements (`Int` and `Float`). Returns `Int(0)` on empty array; returns `Int` if all elements are `Int`, `Float` if any element is `Float`. Errors on non-numeric elements. |

### Implementation Notes
- **Scope shadowing for `filter` / `map` / `find`**:
  - Check how `Scope` / `EvalScope` is structured in `crates/caviar-core/src/expr.rs` (and `crates/caviar-core/src/template.rs`).
  - Create a lightweight overlaid scope (or clone/insert `$item` and `$index` into a temporary binding map) so expressions like `filter($items, "$item.amount > 100 && $item.currency == $input.currency")` can access both `$item` / `$index` AND outer `$input` / ancestor variables!
- **Safety / Guardrails**:
  - Limit recursion depth (e.g. max nested `map`/`filter` depth of 8) so malicious/accidental recursive expression strings cannot overflow the stack.
- **Expression Docs**:
  - Update any expression reference docs (e.g. `docs/nodes/transform.md` or expression docs if present) to document the new array functions with examples.

---

## Files to Touch
- `crates/caviar-core/src/expr.rs`
- `docs/nodes/transform.md` (if present — check `docs/`)

## Tests & Verification
Add thorough unit tests in `crates/caviar-core/src/expr.rs`:
- `first([10, 20]) == 10`, `first([]) == null`
- `last([10, 20]) == 20`, `last([]) == null`
- `pluck([{a: {b: 1}}, {a: {b: 2}}], "a.b") == [1, 2]`
- `filter([1, 2, 3, 4], "$item > 2") == [3, 4]`
- `filter(items, "$item.status == $target")` (verifies outer scope access)
- `map([1, 2, 3], "$item * 10 + $index") == [10, 21, 32]`
- `find([{id: 1}, {id: 2}], "$item.id == 2") == {id: 2}`
- `join(["a", "b", "c"], ", ") == "a, b, c"`
- `flatten([[1, 2], [3], 4]) == [1, 2, 3, 4]`
- `unique([1, 2, 1, 3, 2]) == [1, 2, 3]`
- `sum([10, 20, 30]) == 60`, `sum([1.5, 2.5]) == 4.0`, `sum([]) == 0`
- Invalid arg types produce clean `ExprError`.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
