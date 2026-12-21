# Task 02: Time Built-in Expression Functions (#22)

## Dependencies
- None.

## Goal
Add deterministic, timezone-aware time built-in functions to Caviar's expression language (`crates/caviar-core/src/expr.rs`) and surface them in Workflow Studio's Expression Editor:
- `now()` — current datetime in configured `general.timezone` (RFC 3339, whole seconds with offset, e.g. `"2026-12-21T12:34:56+00:00"`).
- `today()` — current date in configured `general.timezone` (`"YYYY-MM-DD"`).
- `is_after_today(date)` — `true` if `date` is strictly after `today()`.
- `is_before_today(date)` — `true` if `date` is strictly before `today()`.

---

## Detailed Changes

### 1. Pass timezone & current time into `InterpolationScope`

`eval_expr` and `NodeContext::scope()` are synchronous, while `ConfigService::timezone()` is async. Resolve the timezone once per step in `engine.rs` and carry `now: chrono::DateTime<chrono_tz::Tz>` on `InterpolationScope`:

1. **`crates/caviar-core/src/interpolate.rs`**:
   - Add field to `InterpolationScope<'a>`:
     ```rust
     /// Current wall-clock time in the configured `general.timezone` (used by `now()` / `today()`).
     pub now: chrono::DateTime<chrono_tz::Tz>,
     ```
   - Update all `InterpolationScope { ... }` literals in `interpolate.rs` tests (e.g. using `chrono::Utc::now().with_timezone(&chrono_tz::Tz::UTC)` or a fixed test timestamp).
2. **`crates/caviar-core/src/node.rs`**:
   - Add field to `NodeContext`:
     ```rust
     /// Configured `general.timezone`, resolved when the step starts.
     pub timezone: chrono_tz::Tz,
     ```
   - In `NodeContext::scope(&self)`, populate:
     ```rust
     now: caviar_storage::time::now().with_timezone(&self.timezone),
     ```
   - Update any `NodeContext { ... }` test constructors across the workspace (search with `git grep "NodeContext {"`).
3. **`crates/caviar-core/src/engine.rs`**:
   - In the method that constructs `NodeContext` (around line 1552), resolve `timezone: self.config.timezone().await`.
   - In `debug_preview` (around line 608), resolve `let tz = self.config.timezone().await;` and set `now: caviar_storage::time::now().with_timezone(&tz)` on `InterpolationScope`.
   - Search for any other `InterpolationScope {` sites across `crates/` (e.g. `crates/caviar-core/src/expr.rs` `eval_item_expr` and test fixtures) and propagate `now: scope.now` (in `eval_item_expr`) or a fixed `DateTime<Tz>` (in tests).

---

### 2. Implement the 4 built-in functions in `crates/caviar-core/src/expr.rs`

1. **`Func` enum**:
   - Add variants `Now`, `Today`, `IsAfterToday`, `IsBeforeToday`.
2. **`CATALOG` entries** (with `category: "time"` — update the doc comment on `ExprFunctionMeta.category` to include `time`):
   - `now`:
     - `signature`: `"now()"`
     - `description`: `"Returns the current date and time in the configured timezone as an RFC 3339 string."`
     - `example`: `"now()"`
   - `today`:
     - `signature`: `"today()"`
     - `description`: `"Returns today's date in the configured timezone as YYYY-MM-DD."`
     - `example`: `"today()"`
   - `is_after_today`:
     - `signature`: `"is_after_today(date)"`
     - `description`: `"Returns `true` if `date` (`YYYY-MM-DD` or RFC 3339) is after today in the configured timezone."`
     - `example`: `"is_after_today($due_date)"`
   - `is_before_today`:
     - `signature`: `"is_before_today(date)"`
     - `description`: `"Returns `true` if `date` (`YYYY-MM-DD` or RFC 3339) is before today in the configured timezone."`
     - `example`: `"is_before_today($due_date)"`
3. **`Func::arity`**:
   - `Self::Now | Self::Today => (0, 0),`
   - `Self::IsAfterToday | Self::IsBeforeToday` fall into the default `(1, 1)` arm.
   - Note: `Parser::primary` already handles 0-arg calls (`if !self.eat(&Tok::RParen) { ... }`), so `now()` and `today()` parse cleanly with zero parser changes!
4. **Date parsing helper**:
   ```rust
   fn parse_date_in_tz(
       value: &RRValue,
       tz: chrono_tz::Tz,
       func: &str,
   ) -> Result<chrono::NaiveDate, ExprError> {
       let raw = as_str(value, func)?.trim();
       if let Ok(date) = chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
           return Ok(date);
       }
       if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
           return Ok(dt.with_timezone(&tz).date_naive());
       }
       Err(type_err(format!(
           "{func} expects a YYYY-MM-DD date or RFC 3339 datetime, got {raw:?}"
       )))
   }
   ```
5. **`call()` evaluation**:
   - `Func::Now`:
     ```rust
     RRValue::String(scope.now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
     ```
   - `Func::Today`:
     ```rust
     RRValue::String(scope.now.date_naive().format("%Y-%m-%d").to_string())
     ```
   - `Func::IsAfterToday`:
     ```rust
     let date = parse_date_in_tz(arg(0), scope.now.timezone(), "is_after_today")?;
     RRValue::Bool(date > scope.now.date_naive())
     ```
   - `Func::IsBeforeToday`:
     ```rust
     let date = parse_date_in_tz(arg(0), scope.now.timezone(), "is_before_today")?;
     RRValue::Bool(date < scope.now.date_naive())
     ```
   - Note: Because `eval_item_expr` (`map`, `filter`, `find`) clones `now: scope.now` into `inner`, these functions also work inside `filter($invoices, "is_before_today($item.due_date)")`!

---

### 3. Frontend: Show `"time"` category in Studio Expression Editor

- **`web/src/features/workflows/components/ExpressionEditorModal.tsx`**:
  - Add `{ id: "time", label: "Time & dates" }` to `CATEGORIES`:
    ```ts
    const CATEGORIES = [
      { id: "check", label: "Checks" },
      { id: "string", label: "Text" },
      { id: "number", label: "Numbers" },
      { id: "collection", label: "Lists" },
      { id: "time", label: "Time & dates" },
    ];
    ```
  - Check `computeFuncInsertion` in `web/src/features/workflows/components/codeEditor/insertion.ts`: for 0-arg functions (`now`, `today`), inserting `now()` with cursor inside `()` is fine (or after `()` if convenient)—do not break existing function insertion tests.

---

### 4. Tests & Documentation

1. **Unit tests in `crates/caviar-core/src/expr.rs`**:
   - Test `now()` and `today()` with a fixed UTC timestamp AND with a non-UTC timezone (e.g. `2026-06-15T23:30:00Z` in `Europe/Lisbon` → `2026-06-16T00:30:00+01:00` and `today() == "2026-06-16"`).
   - Test `is_after_today` and `is_before_today` with:
     - `YYYY-MM-DD` before, equal to, and after today (equal returns `false` for both).
     - RFC 3339 strings that cross midnight when converted into the configured timezone.
     - Direct comparison expressions like `$due_date < today()` and `if(is_after_today($due_date), "unpaid", "undefined")`.
     - Inside `filter($dates, "is_after_today($item)")`.
     - Invalid date string (`"not-a-date"`), non-string (`123`, `null`), and wrong arity (`now(1)`, `is_after_today()`).
   - Confirm the existing `CATALOG` test that parses every `meta.example` still passes.
2. **Docs (`docs/templates-and-expressions.md`)**:
   - Add a **Time & dates** section (or rows in the built-in functions table) documenting `now()`, `today()`, `is_after_today(date)`, and `is_before_today(date)`, noting that all four use the configured `general.timezone`.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / UI checks:
1. Open the Expression Editor modal in Workflow Studio → **Functions** tab → confirm **Time & dates** shows `now()`, `today()`, `is_after_today(date)`, and `is_before_today(date)`.
2. Enter `if(is_after_today($due_date), "unpaid", "undefined")` → live syntax validator reports valid.
