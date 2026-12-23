# Task 02: `concat(...)` Built-in Expression Function (#28)

## Dependencies
- None.

## Goal
Add a variadic `concat(a, b, ...)` built-in function to the Caviar expression language so users can cleanly concatenate strings and scalar values inside expressions (`transform`, `switch`, `map`, `filter`, `if`, etc.) without resorting to `join([...], "")`.

---

## Detailed Changes

### 1. Expression Language (`crates/caviar-core/src/expr.rs`)

1. **Add `Func::Concat`** to `pub enum Func`.
2. **Document `Func::Concat` in `CATALOG`** (under category `"string"`):
   ```rust
   ExprFunctionMeta {
       func: Func::Concat,
       name: "concat",
       category: "string",
       signature: "concat(a, b, ...)",
       description: "Concatenates one or more values into a single string. Numbers and booleans are formatted as text; `null` is treated as empty.",
       example: "concat(\"INV-\", $reference)",
   },
   ```
   (Because `GET /api/v1/expressions/functions` serves `Func::catalog()`, `concat` will automatically appear in the Studio full expression editor under **Text**.)
3. **Variadic arity support in `Func::arity` and `Parser::primary`**:
   - In `Func::arity(self) -> (usize, usize)`:
     ```rust
     Self::Concat => (1, usize::MAX),
     ```
   - In `Parser::primary` when formatting the arity error message (currently checks `if min == max { ... } else { format!("{min} to {max}") }`):
     ```rust
     let expected = if min == max {
         min.to_string()
     } else if max == usize::MAX {
         format!("at least {min}")
     } else {
         format!("{min} to {max}")
     };
     ```
     So `concat()` fails with `` `concat` takes at least 1 argument(s), got 0 `` instead of printing `usize::MAX`.
4. **Evaluate `Func::Concat` in `call()`**:
   - Reuse `crate::interpolate::render` (already imported in `expr.rs`) so string conversion matches `{{ ... }}` mixed template interpolation and `join(...)`:
     ```rust
     Func::Concat => {
         let mut out = String::new();
         for v in &values {
             out.push_str(&render(v));
         }
         RRValue::from(out)
     }
     ```
   - Semantics:
     - Strings are appended as-is.
     - `null` (`RRValue::None`) renders as `""` (empty string, never errors).
     - Integers, floats, booleans render via `Display` (`"INV-"`, `42` → `"INV-42"`).
     - Arrays and maps render as JSON (via `render`), matching template interpolation.
     - Works inside `map`, `filter`, `find`, `if`, `transform`, `switch`, and `{{ ... }}` placeholders.

### 2. Tests (`crates/caviar-core/src/expr.rs`)

1. Update `catalog_documents_every_function` (`assert_eq!(catalog.len(), 27)` → `28`).
2. Add unit tests covering:
   - Basic string concatenation: `concat("a", "b")`, `concat("INV-", $ref, "-", $year)`.
   - Single argument conversion: `concat(42)` → `"42"`, `concat(null)` → `""`.
   - Mixed types: strings + ints + floats + bools + `null` (e.g., `concat("Order #", 12, " (", null, true, ")")` → `"Order #12 (true)"`).
   - Arrays / maps rendered as JSON (consistent with `render`).
   - Nested inside `map(...)`: e.g. `map($files, "concat(\"file_\", $item.id)")`.
   - Arity error: `concat()` fails at parse time with `"at least 1 argument(s)"`.

### 3. Documentation (`docs/templates-and-expressions.md`)

1. Add `concat(a, b, ...)` to Section 4 (**Built-in Functions**) table:
   - Arity: `1+`
   - Description: `Concatenates values into a single string (numbers/booleans as text, null as empty)`
   - Example: `concat("INV-", $reference)` or `map($files, "concat(\"file_\", $item.id)")`

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
