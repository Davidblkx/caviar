# Task 01: Conditional Expression Function `if(cond, then_val, else_val)`

## Dependencies
None.

## Goal
Add a short-circuiting conditional expression function `if(condition, then_value, else_value)` to Caviar's expression engine so workflows can branch inline inside `{{ ... }}` templates, `transform` expressions, `switch` conditions, and `map`/`filter`/`find` item expressions without needing a separate `switch` node:
1. Add `Func::If` to `crates/caviar-core/src/expr.rs` with arity `(3, 3)` and catalog metadata under category `"check"`.
2. Short-circuit evaluation: evaluate `condition` first (strict boolean via `as_bool`, matching `!`, `&&`, `||`, and `switch`), then evaluate and return **only** `then_value` (when `true`) or `else_value` (when `false`).
3. Update catalog tests in `caviar-core` and `caviar-server`, and document `if(...)` in `docs/templates-and-expressions.md`.

No lexer, protocol DTO, or frontend changes are required:
- `if` is not a reserved keyword in the lexer, so `if(...)` already lexes as `Tok::Func("if")`, while bare identifiers (`if`, `a.if`, `{ if: 1 }`) keep working untouched.
- `GET /api/v1/expressions/functions` dynamically reads `Func::catalog()`, and `ExpressionEditorModal.tsx` displays `"check"` functions under the **Checks** section and highlights `if(` as a function via `caviarLanguage.ts`.

---

## Part 1: Expression Engine (`crates/caviar-core/src/expr.rs`)

### 1. Add `Func::If`
In `pub enum Func`:
```rust
pub enum Func {
    If,
    Contains,
    // ... existing variants unchanged
}
```

### 2. Add `CATALOG` Entry
In `const CATALOG: &[ExprFunctionMeta]`, add under the `check` entries:
```rust
    ExprFunctionMeta {
        func: Func::If,
        name: "if",
        category: "check",
        signature: "if(condition, then_value, else_value)",
        description: "Returns `then_value` when `condition` is `true`, otherwise `else_value`. Only the chosen branch is evaluated.",
        example: "if($amount > 100, \"high\", \"low\")",
    },
```

Verify that:
- `meta.signature` starts with `"if("`
- `meta.example` contains `"if("` and parses cleanly with `parse_expr`
- `meta.category` is `"check"` (one of `["string", "collection", "check", "number"]`, matching both `expr.rs` tests and `web/src/features/workflows/components/ExpressionEditorModal.tsx`)

### 3. Update `Func::arity`
In `impl Func { fn arity(self) -> (usize, usize) }`:
```rust
    fn arity(self) -> (usize, usize) {
        match self {
            Self::If => (3, 3),
            Self::Contains
            | Self::StartsWith
            | Self::EndsWith
            | Self::Get
            | Self::Pluck
            | Self::Filter
            | Self::Map
            | Self::Find
            | Self::Join => (2, 2),
            Self::RegexExtract => (2, 3),
            _ => (1, 1),
        }
    }
```

### 4. Short-Circuit Evaluation in `call()`
`call()` currently eagerly evaluates every argument in `args` before matching on `func`. Handle `Func::If` **before** that eager `.map(|a| eval_expr(a, scope))` loop:

```rust
fn call(func: Func, args: &[Expr], scope: &InterpolationScope<'_>) -> Result<RRValue, ExprError> {
    if func == Func::If {
        let cond = as_bool(&eval_expr(&args[0], scope)?, "if")?;
        return eval_expr(if cond { &args[1] } else { &args[2] }, scope);
    }
    let values = args
        .iter()
        .map(|a| eval_expr(a, scope))
        .collect::<Result<Vec<_>, _>>()?;
    let arg = |i: usize| &values[i];
    Ok(match func {
        Func::If => unreachable!("handled above"),
        Func::Contains => // ... existing arms unchanged
```

**Why `as_bool` (strict boolean)**:
- Consistent with `!`, `&&`, `||`, and `eval_bool`.
- `if($missing, "a", "b")` returns `ExprError::NullType(...)` (so `switch` treats it consistently and missing-field mistakes are surfaced rather than silently taking the `else` branch).
- `if(exists($x), lower($x), "")` evaluates `exists($x)` to `false` when `$x` is missing/null and never evaluates `lower($x)`, cleanly returning `""`.

---

## Part 2: Documentation (`docs/templates-and-expressions.md`)

In `docs/templates-and-expressions.md`, add `if(condition, then_value, else_value)` to the built-in functions table (next to `exists` / `is_empty`), noting:
- `condition` must evaluate to a boolean (`true` or `false`); use `exists(...)`, `is_empty(...)`, or comparisons for nullable values.
- Only the chosen branch is evaluated (short-circuiting), so expressions like `if(exists($vendor), lower($vendor), "unknown")` are safe when `$vendor` is `null`.
- Can return any value type (string, number, boolean, null, array, or map) and can be nested (`if($a, 1, if($b, 2, 3))`).

---

## Part 3: Tests

### 1. Unit tests (`crates/caviar-core/src/expr.rs`)
- Update `catalog_is_complete_and_valid`: `assert_eq!(catalog.len(), 23);` (was `22`).
- Add comprehensive `if` unit tests covering:
  1. **Basic branching & arbitrary return types**:
     - `if(true, "yes", "no")` → `"yes"`
     - `if(false, "yes", "no")` → `"no"`
     - Returning int, float, bool, `null`, arrays (`[1, 2]`), and maps (`{ a: 1 }`).
  2. **Short-circuiting (untaken branch is NOT evaluated)**:
     - `if(true, "ok", lower(123))` → `Ok("ok")` (does not fail with type error from `lower(123)`).
     - `if(false, lower(123), "ok")` → `Ok("ok")`.
     - `if(exists($missing), lower($missing), "fallback")` → `Ok("fallback")` (does not fail with `NullType`).
     - `if(!is_empty($empty), first($empty), "none")` → `Ok("none")`.
  3. **Strict boolean condition**:
     - `if($missing, 1, 2)` → `Err(ExprError::NullType(_))`.
     - `if(null, 1, 2)` → `Err(ExprError::NullType(_))`.
     - `if(1, "a", "b")` → `Err(ExprError::Type(_))`.
     - `if("true", "a", "b")` → `Err(ExprError::Type(_))`.
  4. **Nesting & composition**:
     - Nested: `if($amount > 100, "high", if($amount > 50, "mid", "low"))`.
     - Inside `map`: `map($nums, "if($item > 0, $item, 0)")`.
     - Combined with `??`: `if(true, $missing, "b") ?? "fallback"` → `"fallback"`.
     - Passed to another function: `upper(if(true, "edp", "galp"))` → `"EDP"`.
  5. **Arity & parse-time validation**:
     - `parse_expr("if(true, 1)")` → `Err(ExprError::Syntax { .. })`
     - `parse_expr("if(true, 1, 2, 3)")` → `Err(ExprError::Syntax { .. })`
     - Parse-time check still validates untaken branch: `parse_expr(r#"if(true, "ok", regex_extract("x", "(unclosed"))"#)` → `Err(ExprError::InvalidRegex(_))`.
  6. **Identifier non-regression**:
     - Node/field/map key named `if` still parses and evaluates: `{ if: 42 }` and `if.status` (when a node named `if` exists in scope).
- Add a template interpolation test in `crates/caviar-core/src/interpolate.rs` verifying `{{ if($paid, 100, 0) }}` preserves integer type as a whole-value template and `Status: {{ if($paid, "paid", "due") }}` formats inside a string template.

### 2. Server catalog tests (`crates/caviar-server/tests/catalog_api_test.rs`)
- Update `expression_functions_are_listed`:
  - `assert_eq!(functions.len(), 23);` (was `22`).
  - Assert `functions.iter().any(|f| f["name"] == "if" && f["category"] == "check")`.
- Add cases to `expressions_are_validated`:
  - Valid expression: `if($amount > 100, "high", "low")` → `None` (valid).
  - Wrong arity: `if(true, 1)` → `Some(...)` (syntax error).

---

## Files to Touch
- `crates/caviar-core/src/expr.rs`
- `crates/caviar-core/src/interpolate.rs` (test)
- `crates/caviar-server/tests/catalog_api_test.rs`
- `docs/templates-and-expressions.md`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
