# Task 04: Expressions Function Catalog & Live Validation API

## Dependencies
None. (Can be implemented before or after Task 03.)

## Goal
Expose Caviar's expression engine metadata and single-source-of-truth syntax validation over REST so the Studio Modal Editor (Task 05) never drifts from Rust's parser:
1. `GET /api/v1/expressions/functions` — returns all 21 built-in expression functions with name, category, signature, description, and example directly from `caviar-core/src/expr.rs`.
2. `POST /api/v1/expressions/validate` — validates a bare expression, `{{ ... }}` template, or JSON string (with optional array/map root constraint and nested `{{ ... }}` template checks) using `parse_expr` / `validate_template` / `serde_json`, returning structured `{ valid, error, pos }`.
3. Regenerate `web/openapi.json` and `web/src/api/schema.d.ts`, and expose TypeScript types + `useExpressionFunctions()` hook.

---

## Part 1: Function Metadata in `caviar-core` (`crates/caviar-core/src/expr.rs`)

Add a static metadata struct and `Func::catalog()` method in `crates/caviar-core/src/expr.rs` covering **every** variant of `Func` (keep an exhaustive match or test so adding a new `Func` variant without updating metadata fails a unit test):

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExprFunctionMeta {
    pub name: &'static str,
    /// One of: "string", "collection", "check", "number"
    pub category: &'static str,
    /// Human-readable signature, e.g. `contains(haystack, needle)`
    pub signature: &'static str,
    pub description: &'static str,
    pub example: &'static str,
}
```

Include all 21 functions currently in `Func`:
- **check**:
  - `exists(value)` — Returns `true` if the value exists and is not `null`.
  - `is_empty(value)` — Returns `true` for `null`, `""`, `[]`, or `{}`.
- **string**:
  - `contains(haystack, needle)` — Checks whether a string contains a substring, an array contains an element, or a map contains a key.
  - `starts_with(text, prefix)` — Returns `true` if `text` starts with `prefix`.
  - `ends_with(text, suffix)` — Returns `true` if `text` ends with `suffix`.
  - `lower(text)` — Converts a string to lowercase.
  - `upper(text)` — Converts a string to uppercase.
  - `trim(text)` — Strips leading and trailing whitespace.
  - `regex_extract(text, pattern, group?)` — Extracts a regex match (first capture group by default, or `group` index); returns `null` if unmatched.
- **number**:
  - `to_cents(value)` — Parses a number or formatted currency string (e.g. `"12,50 €"`) into integer cents.
  - `sum(array)` — Sums an array of numbers (returns integer if all elements are integers, else float).
- **collection**:
  - `len(value)` — Returns the character count of a string or element count of an array or map.
  - `first(array)` — Returns the first element of an array, or `null` if empty.
  - `last(array)` — Returns the last element of an array, or `null` if empty.
  - `pluck(array, path)` — Extracts a dot-path field from each element of an array (missing paths become `null`).
  - `map(array, expr)` — Evaluates `expr` for each element (`$item`, `$index`) and returns a new array.
  - `filter(array, expr)` — Keeps elements where `expr` (`$item`, `$index`) is truthy.
  - `find(array, expr)` — Returns the first element where `expr` (`$item`, `$index`) is truthy, or `null`.
  - `join(array, separator)` — Joins non-null elements into a string separated by `separator`.
  - `flatten(array)` — Flattens one level of nested arrays.
  - `unique(array)` — Removes duplicate elements while preserving order.

Add a unit test in `expr.rs` verifying that `Func::catalog()` has an entry for every `Func::parse(meta.name)` and that there are no duplicates.

---

## Part 2: Protocol DTOs (`crates/caviar-protocol/src/workflows.rs`)

Add the following DTOs in `crates/caviar-protocol/src/workflows.rs` (and re-export as needed):

```rust
/// Built-in expression function metadata returned by `GET /api/v1/expressions/functions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ExprFunctionDto {
    pub name: String,
    pub category: String,
    pub signature: String,
    pub description: String,
    pub example: String,
}

/// Mode used by `POST /api/v1/expressions/validate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionModeDto {
    /// Bare expression without `{{ }}`, e.g. `$amount > 100`.
    Expression,
    /// String that may contain `{{ ... }}` placeholders.
    Template,
    /// JSON document whose string values may contain `{{ ... }}` placeholders.
    Json,
}

/// Optional root JSON shape constraint when `mode == Json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExpectedJsonKindDto {
    Any,
    Array,
    Map,
}

/// Request body for `POST /api/v1/expressions/validate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ValidateExpressionRequest {
    pub source: String,
    pub mode: ExpressionModeDto,
    #[serde(default)]
    pub expected_json_kind: Option<ExpectedJsonKindDto>,
}

/// Response body for `POST /api/v1/expressions/validate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ValidateExpressionResponse {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Optional 0-based character offset of a syntax error inside `source` (best-effort).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<usize>,
}
```

---

## Part 3: Server Endpoints (`crates/caviar-server/src/catalog_api.rs`)

Add two routes to `catalog_api::routes()` (under tag `"catalog"`, requiring `RequireRead`):

1. **`GET /expressions/functions`** → `Json<Vec<ExprFunctionDto>>`
   - Maps `caviar_core::expr::Func::catalog()` into `Vec<ExprFunctionDto>`.

2. **`POST /expressions/validate`** → `Json<ValidateExpressionResponse>`
   - Validation rules by `req.mode`:
     - **`Expression`**:
       - Empty/whitespace-only string: if `req.source.trim().is_empty()`, return `{ valid: false, error: Some("empty expression"), pos: Some(0) }` (same as `parse_expr`).
       - Call `parse_expr(switch_case_expression(&req.source))`? Wait: for `Expression` mode, call `parse_expr(&req.source)` directly (note: if a user wraps a switch case in `{{ ... }}`, `switch_case_expression` strips outer `{{ }}`, whereas bare expressions should be parsed directly with `parse_expr`). Actually, if `req.source.trim().starts_with("{{") && req.source.trim().ends_with("}}")`, wait: in `Transform` with `eval_expressions: true`, a string containing `{{` is treated as a template! So:
         - In `Expression` mode: call `parse_expr(&req.source)`. On `Err(ExprError::Syntax { pos, message })`, return `{ valid: false, error: Some(message), pos: Some(pos) }`; on other `ExprError`, return `{ valid: false, error: Some(e.to_string()), pos: None }`.
     - **`Template`**:
       - Call `validate_template(&RRValue::from(req.source.as_str()))`.
       - Note: plain text with no `{{` is valid!
       - On `Err(InterpError::Syntax { message, .. })`, return `{ valid: false, error: Some(message), pos: None }`.
     - **`Json`**:
       - If `req.source.trim().is_empty()`, return `{ valid: true, error: None, pos: None }` (empty JSON field means unset in `JsonEditor`).
       - Parse with `serde_json::from_str::<serde_json::Value>(&req.source)`. If invalid JSON, return `{ valid: false, error: Some(e.to_string()), pos: None }` (optionally compute char offset from `e.line()` / `e.column()` for accurate cursor/marker highlighting!).
       - Check `req.expected_json_kind`:
         - `Some(ExpectedJsonKindDto::Array)` and `!val.is_array()` → `{ valid: false, error: Some("Expected a JSON array".into()), pos: Some(0) }`.
         - `Some(ExpectedJsonKindDto::Map)` and `!val.is_object()` → `{ valid: false, error: Some("Expected a JSON object".into()), pos: Some(0) }`.
       - Convert `val` to `RRValue` via `serde_json::from_value::<RRValue>(val)` and run `validate_template(&rr)` so `{{ ... }}` templates embedded inside JSON string values are ALSO syntax-checked!

Note: Always return HTTP `200 OK` with `{ valid: false, error: ... }` for syntax errors (matching `POST /workflows/validate` convention — validation failures are data, not 4xx transport errors).

---

## Part 4: OpenAPI & Frontend Hook

1. Regenerate OpenAPI and TypeScript client types:
   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   cd web && npm run gen:api
   ```
2. Export TS aliases in `web/src/api/types.ts`:
   - `ExprFunction`, `ExpressionMode`, `ExpectedJsonKind`, `ValidateExpressionRequest`, `ValidateExpressionResponse`.
3. Add `useExpressionFunctions()` in `web/src/api/queries.ts` (with `staleTime: Infinity` since built-in functions are static per server build).

---

## Tests to Write

In `crates/caviar-server/tests/catalog_api_test.rs`:
1. `GET /api/v1/expressions/functions` returns 200 with all 21 functions, non-empty signatures and descriptions.
2. `POST /api/v1/expressions/validate`:
   - `expression`: valid `$amount > 100 && contains(lower($vendor), "edp")` → `valid: true`; invalid `nope(1)` or `$x ==` → `valid: false` with `error` and `pos`.
   - `template`: plain text → `valid: true`; `"Total: {{ to_cents($amount) }}"` → `valid: true`; `"Unclosed {{$x"` → `valid: false`.
   - `json`: valid `{"a": "{{$x}}"}` with `map` → `valid: true`; array `[1]` with `map` → `valid: false` (`Expected a JSON object`); valid JSON with broken template `{"a": "{{ nope(1) }}"}` → `valid: false`; malformed JSON `{bad}` → `valid: false`.

---

## Files to Touch
- `crates/caviar-core/src/expr.rs`
- `crates/caviar-protocol/src/workflows.rs`
- `crates/caviar-server/src/catalog_api.rs`
- `crates/caviar-server/tests/catalog_api_test.rs`
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)
- `web/src/api/types.ts`
- `web/src/api/queries.ts`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api && npm run typecheck && npm run lint && npm run build
```
