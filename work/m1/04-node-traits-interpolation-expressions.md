# M1.4 — Node Trait, Registry, `RRValue` Interpolation & Expression Engine

## Goal
Define the core workflow engine abstractions (`Node`, `NodeContext`, `NodeOutcome`, `NodeField`, `NodeBranch`, `RetryPolicy`, `NodeRegistry`) plus the typed `RRValue` interpolation resolver and pure-Rust `Switch`/`Transform` expression evaluator.

## Prerequisites
- M1.3

## Files to Create / Modify
- **Modify**: `crates/caviar-core/Cargo.toml`, `crates/caviar-core/src/lib.rs`
- **Create**:
  - `crates/caviar-core/src/node.rs`
  - `crates/caviar-core/src/interpolate.rs`
  - `crates/caviar-core/src/expr.rs`

## Detailed Specification

1. **Core Node Abstractions (`crates/caviar-core/src/node.rs`)**:
   - `NodeCategory`: `Flow`, `Human`, `IoExternal`, `Finance`, `Packages` (Serialize/Deserialize snake_case).
   - `NodeFieldType`: `Int`, `Float`, `String`, `Bool`, `Array`, `Map`, `Any`.
   - `NodeField`: `{ name: String, value_type: NodeFieldType, description: String, required: bool, default: Option<RRValue> }`.
   - `NodeBranch`: `{ key: String, label: String, description: String, output: Vec<NodeField> }`.
   - `RetryPolicy`: `{ max_attempts: u32, base_delay_secs: u64, backoff_multiplier: f64, max_delay_secs: u64 }` with `RetryPolicy::none()`, `RetryPolicy::default_network()`, and `delay_for_attempt(attempt: u32) -> Duration`.
   - `EmittedEvent`: `{ name: String, data: RRValue }`.
   - `UserPromptSpec`: `{ kind: UserPromptKind (Validation | Input | FileUpload), title: String, message: String, links: Vec<PromptLink>, fields: Vec<PromptInputField>, accepted_extensions: Vec<String>, allow_multiple_files: bool, details: Option<RRValue> }`.
   - `NodeOutcome`:
     - `Next { branch: String, value: RRValue, events: Vec<EmittedEvent> }`
     - `Complete { value: RRValue, events: Vec<EmittedEvent> }`
     - `WaitUser { prompt: UserPromptSpec }`
     - `WaitUntil { wake_at: DateTime<Utc>, branch: String, value: RRValue }`
     - `Retry { reason: String, after: Option<Duration> }`
     - `Fail { reason: String }`
   - `#[async_trait] pub trait Node: Send + Sync`:
     - `fn key(&self) -> &'static str`
     - `fn name(&self) -> &'static str`
     - `fn category(&self) -> NodeCategory`
     - `fn description(&self) -> &'static str`
     - `fn config_schema(&self) -> Vec<ConfigFieldSchema> { Vec::new() }`
     - `fn inputs(&self) -> Vec<NodeField>`
     - `fn branches(&self, configured_input: &RRValue) -> Vec<NodeBranch>`
     - `fn default_retry_policy(&self) -> RetryPolicy { RetryPolicy::none() }`
     - `async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome`
   - `NodeRegistry`:
     - Holds `HashMap<String, Arc<dyn Node>>`.
     - `register(&mut self, node: Arc<dyn Node>)` (panics or returns Err on duplicate key).
     - `get(&self, key: &str) -> Option<Arc<dyn Node>>`.
     - `all_metadata(&self) -> Vec<NodeCatalogEntry>` (sorted by category + key, used by `GET /api/v1/nodes/catalog`).
     - `collect_config_schemas(&self) -> Vec<ConfigFieldSchema>`.

2. **Interpolation Engine (`crates/caviar-core/src/interpolate.rs`)**:
   - `InterpolationScope`:
     - `prev_output: Option<&RRValue>` (output of immediately preceding executed node)
     - `job_input: &RRValue`
     - `job_meta: JobMetaRef` (`id`, `workflow_id`, `correlation_id`)
     - `node_results: &HashMap<String, StoredNodeResult>` (`{ branch: String, value: RRValue }`)
   - `pub fn resolve_value(template: &RRValue, scope: &InterpolationScope) -> Result<RRValue, InterpError>`:
     - Recursively resolves `RRValue::Map` and `RRValue::Array`.
     - Non-string scalars pass through unchanged.
     - For `RRValue::String(s)`:
       - **Single whole-expression** (`s.trim()` starts with `{{`, ends with `}}`, and has exactly one balanced `{{ ... }}` spanning the whole string):
         - Evaluates expression and returns the **raw typed `RRValue`** (preserving `Array`, `Map`, `Int`, `Float`, `Bool`, `None`).
       - **Mixed or multiple placeholders** (e.g. `"Paid {{$amount}}€ to {{$vendor}}"`):
         - Replaces each `{{ ... }}` with its string rendering and returns `RRValue::String`.
   - Path syntax inside `{{ ... }}`:
     - `$` → entire `prev_output`
     - `$foo.bar.0` → `prev_output.get_path("foo.bar.0")`
     - `$input` or `$input.foo.bar` → `job_input` / `job_input.get_path("foo.bar")`
     - `$job.id`, `$job.workflow_id`, `$job.correlation_id`
     - `<node_id>.$branch` → `RRValue::String(result.branch)`
     - `<node_id>.<path>` → `result.value.get_path("<path>")` (supports `rr-value` quoted segments and array indices!)
   - Fallback operator `??`:
     - `{{ expr ?? literal_or_expr }}` — if left side is missing or `RRValue::None`, evaluates right side (supporting string `"..."`, int, float, bool, `null`, `[]`, `{}` or another path).
     - Missing path with NO `??` returns `Err(InterpError::MissingReference { path })` (fail-fast!).
   - Provide `pub fn validate_template(value: &RRValue) -> Result<(), InterpError>` for static workflow validation (checks balanced `{{ }}` and valid syntax without needing runtime values).

3. **Pure-Rust Expression Evaluator (`crates/caviar-core/src/expr.rs`)**:
   - Used by `Switch` (expects `bool`) and `Transform` (any `RRValue`).
   - Lexer + recursive-descent parser + AST evaluator over `RRValue` and `InterpolationScope`:
     - Literals: strings (`"..."` with `\"` / `\\` escapes), integers, floats, `true`, `false`, `null`.
     - Variable references: exact same path syntax as interpolation (`$action`, `$input.amount`, `triage.is_invoice`, `triage.$branch`).
     - Operators (standard precedence):
       1. Unary: `!`, `-`
       2. Comparisons: `==`, `!=`, `<`, `<=`, `>`, `>=` (numeric int/float interop cleanly via `rr-value` or f64/i64 comparison)
       3. Null coalescing: `??`
       4. Logical AND: `&&` (short-circuiting)
       5. Logical OR: `||` (short-circuiting)
       6. Grouping: `(...)`
     - Built-in functions:
       - `contains(haystack, needle)` (string substring or array membership)
       - `starts_with(s, prefix)`, `ends_with(s, suffix)`
       - `is_empty(val)` (true for `None`, `""`, `[]`, `{}`)
       - `exists(path)` (true if path resolves to non-`None`)
       - `len(val)` (string chars, array len, map len)
       - `lower(s)`, `upper(s)`, `trim(s)`
       - `to_cents(val)` (parses `"12.45"`, `"12,45"`, `12.45`, or `12` → `RRValue::Int(1245)` cleanly without float drift using decimal string parsing!)
       - `regex_extract(text, pattern, group_idx?)` (returns matched capture string or `None`)
   - Provide `parse_expr(src: &str) -> Result<Expr, ExprError>` (used during static DAG validation!) and `eval_expr(&Expr, &InterpolationScope) -> Result<RRValue, ExprError>` and `eval_bool(...) -> Result<bool, ExprError>`.

## Edge Cases & Gotchas
- `to_cents("19.99")` MUST parse decimal digits using string/integer arithmetic—NOT `(19.99_f64 * 100.0) as i64`—so `"19.99"` always becomes `1999`, `"12,5"` becomes `1250`, `"42"` becomes `4200`.
- `exists(parse_pdf.full_text)` must NOT error when `parse_pdf` didn't run — it returns `false`.
- Avoid `regex` compilation panics on invalid user regexes in `regex_extract`; return `Err(ExprError::InvalidRegex(...))`.

## Tests Required
- `interpolate.rs` unit tests:
  1. Single placeholder `"{{$items}}"` preserves `RRValue::Array`.
  2. Single placeholder `"{{$count}}"` preserves `RRValue::Int`.
  3. Mixed string `"Total: {{$amount}}€ from {{triage.vendor}}"` returns `RRValue::String`.
  4. Missing path errors; missing path with `?? "fallback"` returns `"fallback"`; `None` with `?? 0` returns `0`.
  5. `{{$input.x}}`, `{{$job.id}}`, `{{step1.$branch}}`, `{{step1.items.0.name}}` all resolve accurately.
  6. Unclosed `{{` fails `validate_template`.
- `expr.rs` unit tests:
  1. Precedence: `a == 1 || b == 2 && c == 3`, parentheses override, unary `!`.
  2. Comparisons across int/float/string/bool.
  3. Built-in helpers: `contains`, `starts_with`, `is_empty`, `exists`, `len`, `lower`, `to_cents("19.99") == 1999`, `to_cents("12,50") == 1250`, `regex_extract`.
  4. Short-circuiting: `exists(missing.x) && missing.x == 1` evaluates to `false` without error!

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M1.4** in `work/index.md`.
