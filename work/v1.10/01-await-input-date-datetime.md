# Task 01: Date & Datetime Inputs for `await_input` (#24)

## Dependencies
- None.

## Goal
Add dedicated `date` (`YYYY-MM-DD`) and `datetime` (RFC 3339 in configured `general.timezone`) field types to the `await_input` node so users get native date and date-time pickers in Action Needed and Studio Debug runs, with timezone-aware validation, normalization, and round-trip default support.

---

## Detailed Changes

### 1. Backend: Add `PromptFieldType::Date` and `PromptFieldType::Datetime`

1. **`crates/caviar-core/src/node.rs`**:
   - Extend `PromptFieldType` with `Date` and `Datetime`:
     ```rust
     #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
     #[serde(rename_all = "snake_case")]
     pub enum PromptFieldType {
         Text,
         Number,
         Bool,
         Select,
         Date,
         Datetime,
     }
     ```
2. **`crates/caviar-nodes/Cargo.toml`**:
   - Add `chrono-tz.workspace = true` under `[dependencies]` (already declared in workspace `Cargo.toml`) so `human.rs` can take `chrono_tz::Tz` cleanly.
3. **`crates/caviar-nodes/src/human.rs`**:
   - Import `chrono::{DateTime, LocalResult, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone}` and `chrono_tz::Tz`.
   - Update `AwaitInput::description()` to mention `text, number, bool, select, date or datetime fields`.
   - In `AwaitInput::branches()`: map `PromptFieldType::Date | PromptFieldType::Datetime` to `T::String` (alongside `Text | Select`).
   - Add parsing/coercion helpers for `Date` and `Datetime`:
     - **`coerce_date(field_name: &str, value: &RRValue, tz: Tz) -> Result<RRValue, String>`**:
       - Require a string (`value.as_str()`), trim whitespace.
       - First try `NaiveDate::parse_from_str(s, "%Y-%m-%d")` → `Ok(RRValue::from(d.format("%Y-%m-%d").to_string()))`.
       - Next try `DateTime::parse_from_rfc3339(s)` → convert `.with_timezone(&tz).date_naive()` → `Ok(RRValue::from(d.format("%Y-%m-%d").to_string()))`.
       - Otherwise return `Err(format!("`{field_name}` must be a date (YYYY-MM-DD)"))`.
     - **`coerce_datetime(field_name: &str, value: &RRValue, tz: Tz) -> Result<RRValue, String>`**:
       - Require a string (`value.as_str()`), trim whitespace.
       - First try `DateTime::parse_from_rfc3339(s)` → convert `.with_timezone(&tz)` → format with `.to_rfc3339_opts(SecondsFormat::Secs, false)`.
       - Next try naive formats emitted by HTML `<input type="datetime-local">` (with or without seconds):
         - `NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M")`
         - `NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")`
         - (Optionally also `%Y-%m-%d %H:%M` and `%Y-%m-%d %H:%M:%S` for convenience.)
         - Interpret the `NaiveDateTime` in `tz` via `tz.from_local_datetime(&naive)`:
           - `LocalResult::Single(dt)` | `LocalResult::Ambiguous(dt, _)` → `Ok(RRValue::from(dt.to_rfc3339_opts(SecondsFormat::Secs, false)))`
           - `LocalResult::None` → `Err(format!("`{field_name}` is not a valid local datetime in timezone `{tz}`"))` (DST gap).
       - Otherwise return `Err(format!("`{field_name}` must be a datetime (YYYY-MM-DDTHH:MM or RFC 3339)"))`.
   - Thread `tz: Tz` into `coerce(field, value, tz)` and `collect_values(fields, payload, tz)`, calling it with `ctx.timezone` inside `AwaitInput::run`.
   - **Normalize defaults on outgoing prompts**:
     - Before returning `NodeOutcome::WaitUser { prompt }` (and before `ask_again` if needed), normalize each field's `default` when `field_type` is `Date` or `Datetime`:
       - If `field.default` is `Some(v)` and `v` is empty/whitespace string or `RRValue::None`, clear to `None`.
       - If `field.default` is `Some(v)` and `coerce(&field, &v, ctx.timezone)` returns `Ok(normalized)`, replace `field.default = Some(normalized)`.
       - If `coerce` returns `Err(_)`, leave `field.default` as-is (do not fail pausing; submission will validate).
     - Why: if a workflow passes a UTC timestamp or `{{now()}}` as `default`, the prompt carries the canonical `general.timezone` date/datetime so the frontend `<input type="date">` / `<input type="datetime-local">` pre-fills the exact right wall-clock date/time and round-trips without timezone drift.

---

### 2. Frontend: Type definitions, Studio editor, and Resume forms

1. **`web/src/api/types.ts`**:
   - Extend `PromptField["field_type"]`:
     ```ts
     field_type: "text" | "number" | "bool" | "select" | "date" | "datetime";
     ```
2. **`web/src/features/types/typeModel.ts`**:
   - Extend `PromptFieldSpec["field_type"]`:
     ```ts
     field_type: "text" | "number" | "bool" | "select" | "date" | "datetime";
     ```
3. **`web/src/features/workflows/components/AwaitInputFieldsEditor.tsx`**:
   - Add `{ value: "date", label: "Date" }` and `{ value: "datetime", label: "Date & time" }` to `FIELD_TYPES`.
   - Use helpful field-type-specific placeholders on the default `ExpressionInput`:
     - `date`: `"Default (YYYY-MM-DD or {{today()}})"`
     - `datetime`: `"Default (YYYY-MM-DDTHH:MM, RFC 3339, or {{now()}})"`
     - others: `"Default (optional, may use {{…}})"`
4. **`web/src/features/workflows/graphUtils.ts`**:
   - Verify `branchesFor` for `await_input` maps `date` and `datetime` to `value_type: "string"` (it already falls through to `"string"` for non-`number`/non-`bool`, which is right).
5. **Shared prompt input helper (e.g. small helper in `web/src/lib/format.ts` or local helper shared by `ActionCard.tsx` and `DebugPanel.tsx`)**:
   - `toDateInputValue(value: unknown): string`:
     - If `typeof value !== "string"` return `""`.
     - Trim; if `/^\d{4}-\d{2}-\d{2}/.test(s)` return `s.slice(0, 10)` (handles both `YYYY-MM-DD` and already-localized RFC 3339 strings like `2026-12-22T14:30:00+01:00`).
     - Otherwise return `""`.
   - `toDateTimeLocalValue(value: unknown): string`:
     - If `typeof value !== "string"` return `""`.
     - Trim; if `/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/.test(s)` return `s.slice(0, 16)` (preserves the exact wall-clock date & time produced by the backend in `general.timezone`, as well as naive `YYYY-MM-DDTHH:MM` defaults).
     - Otherwise return `""`.
   - `initialPromptValue(f: PromptField): unknown`:
     - If `f.field_type === "bool"`: `f.default !== undefined && f.default !== null ? Boolean(f.default) : false`.
     - If `f.field_type === "date"`: `toDateInputValue(f.default)`.
     - If `f.field_type === "datetime"`: `toDateTimeLocalValue(f.default)`.
     - Otherwise: `f.default !== undefined && f.default !== null ? f.default : ""`.
6. **`web/src/features/action-needed/ActionCard.tsx`**:
   - Use `initialPromptValue(f)` for initial form state.
   - In `InputForm`:
     - Map `f.field_type` to input `type`:
       - `"number"` → `type="number"` with `step="any"`
       - `"date"` → `type="date"` (no `step="any"`)
       - `"datetime"` → `type="datetime-local"` (no `step="any"`)
       - default (`"text"`) → `type="text"`
     - Note: only pass `step="any"` when `f.field_type === "number"` so browser date/datetime pickers don't switch to sub-minute or malformed stepping.
7. **`web/src/features/workflows/components/DebugPanel.tsx`**:
   - Apply the exact same `initialPromptValue(f)` and `<input type=...>` mapping (with `step={f.field_type === "number" ? "any" : undefined}`) in the inline `prompt.kind === "input"` form (around lines 633–770).

---

### 3. Tests & Documentation

1. **Integration tests in `crates/caviar-nodes/tests/flow_and_human_nodes.rs`**:
   - Add tests (or extend the `await_input` test block) covering:
     - `date` field: accepts `"2026-12-22"`, accepts RFC 3339 converted to configured `general.timezone` (e.g. `"2026-06-15T23:30:00Z"` with `Europe/Lisbon` → `"2026-06-16"`), rejects invalid strings like `"22/12/2026"` with re-prompt error.
     - `datetime` field: accepts naive `"2026-06-15T14:30"` and outputs RFC 3339 in configured `general.timezone` (`"2026-06-15T14:30:00+01:00"` for `Europe/Lisbon`), accepts `"2026-06-15T14:30:45"`, accepts RFC 3339 in another offset and normalizes to `general.timezone`, rejects invalid strings like `"not-a-date"` with re-prompt error.
     - Optional blank `date` / `datetime` field → outputs `null`; required blank → re-prompts with `"is required"`.
     - Prompt `default` normalization: a `datetime` field with `"default": "{{now()}}"` or a UTC RFC 3339 default arrives on `prompt["fields"]` normalized to `general.timezone`, and submitting with empty/default values returns the normalized RFC 3339 value.
2. **Unit test in `crates/caviar-core/src/node.rs`**:
   - Verify `PromptFieldType::Date` and `PromptFieldType::Datetime` serialize/deserialize as `"date"` and `"datetime"`.
3. **Documentation (`docs/nodes/await_input.md` & `docs/nodes/README.md`)**:
   - Update `docs/nodes/README.md` summary for `await_input` to mention `date, datetime`.
   - Update `docs/nodes/await_input.md` to document `"date"` (`YYYY-MM-DD`) and `"datetime"` (RFC 3339 in `general.timezone`, accepting `YYYY-MM-DDTHH:MM` from the picker or RFC 3339), including a short example using `default: "{{today()}}"` / `default: "{{now()}}"`.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / UI checks:
1. In Workflow Studio, add an `await_input` node and add both a **Date** field (default `{{today()}}`) and a **Date & time** field (default `{{now()}}`).
2. Run in **Debug** mode → verify native date and datetime-local inputs render pre-filled with today's date and current date/time in `general.timezone`.
3. Submit the form → verify the step output contains `"YYYY-MM-DD"` for the date field and RFC 3339 with offset (e.g. `"2026-12-22T14:30:00+00:00"`) for the datetime field.
4. Run a normal job pausing on `await_input` → verify **Action Needed** renders the same native date and datetime-local inputs and resumes cleanly.
