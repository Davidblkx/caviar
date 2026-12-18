# Task 02: Studio Duration Input Helper (#13)

## Dependencies
None.

## Goal
Make it effortless to enter durations like `30m`, `24h`, `7d`, or `1h 30m` for second-based fields in Workflow Studio while continuing to store integer seconds in workflow JSON (100% backwards-compatible with existing workflows, backend validation, and `{{ }}` templates):
1. Add an optional `unit: Option<NodeFieldUnit>` (`Seconds`) hint on `NodeField` / `NodeFieldDto` (`skip_serializing_if = "Option::is_none"`) and attach `.with_unit(NodeFieldUnit::Seconds)` to all second-based node inputs (`deduplicate.ttl_secs`, `delay.duration_secs`, `request.timeout_secs`).
2. Fix unchecked `chrono::TimeDelta::seconds(t)` addition in `deduplicate` so huge `ttl_secs` returns a clean permanent failure instead of panicking.
3. Add a pure duration parser & formatter (`web/src/lib/duration.ts`) and a reusable smart `DurationInput` component (`web/src/components/DurationInput.tsx`) that accepts shorthand (`30s`, `15m`, `24h`, `7d`, `1w`, `1h 30m`, `1.5h`, or plain integer seconds) and displays a live `= 86,400 s` readout.
4. Wire `DurationInput` into:
   - `FieldEditors.tsx` for any `NodeField` with `unit === "seconds"` (retaining the `{{ }}` template toggle).
   - `NodeInspector.tsx` `RetrySection` for `base_delay_secs` and `max_delay_secs`.

---

## Part 1: Backend Field Unit Metadata & Overflow Guard

### 1. Core `NodeFieldUnit` (`crates/caviar-core/src/node.rs`)
Add `NodeFieldUnit` next to `NodeFieldType`:
```rust
/// Display/input hint for Studio field editors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeFieldUnit {
    /// Integer duration stored in seconds (Studio renders a duration helper accepting e.g. `30m`, `24h`, `7d`).
    Seconds,
}
```
Add `pub unit: Option<NodeFieldUnit>` to `NodeField` (defaulting to `None` in `NodeField::required` / `optional`), with `#[serde(default, skip_serializing_if = "Option::is_none")]`, and add a builder method:
```rust
    pub fn with_unit(mut self, unit: NodeFieldUnit) -> Self {
        self.unit = Some(unit);
        self
    }
```

### 2. Protocol DTO (`crates/caviar-protocol/src/workflows.rs`)
Add `NodeFieldUnitDto`:
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeFieldUnitDto {
    Seconds,
}
```
Add to `NodeFieldDto`:
```rust
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<NodeFieldUnitDto>,
```
Because of `skip_serializing_if = "Option::is_none"`, fields without a unit omit `"unit"` from JSON, keeping existing catalog responses (and `catalog_api_test.rs` exact-JSON assertions) unchanged.

### 3. Catalog Conversion (`crates/caviar-server/src/catalog_api.rs`)
In `field_dto(field: NodeField) -> NodeFieldDto`, map `field.unit`:
```rust
        unit: field.unit.map(|u| match u {
            NodeFieldUnit::Seconds => NodeFieldUnitDto::Seconds,
        }),
```

### 4. Mark Second-Based Node Inputs & Fix `deduplicate` Overflow
- **`crates/caviar-nodes/src/flow.rs`**:
  - `deduplicate` input (`ttl_secs`):
    `NodeField::optional("ttl_secs", T::Int, "Forget keys after this many seconds").with_unit(NodeFieldUnit::Seconds)`
  - `delay` input (`duration_secs`):
    `NodeField::optional("duration_secs", T::Int, "Seconds to wait").with_unit(NodeFieldUnit::Seconds)`
  - In `DeduplicateNode::execute`, replace `ttl.map(|t| now + chrono::TimeDelta::seconds(t))` with checked arithmetic matching `delay`:
    ```rust
    let expires_at = match ttl {
        Some(t) => Some(
            chrono::TimeDelta::try_seconds(t)
                .and_then(|d| now.checked_add_signed(d))
                .ok_or_else(|| NodeOutcome::fail("`ttl_secs` is out of range"))?,
        ),
        None => None,
    };
    ```
    (Return the `NodeOutcome::fail(...)` cleanly if `try_seconds` or `checked_add_signed` returns `None`.)
- **`crates/caviar-nodes/src/external.rs`**:
  - `request` input (`timeout_secs`):
    `NodeField::optional("timeout_secs", T::Int, "Timeout").with_default(30).with_unit(NodeFieldUnit::Seconds)`

### 5. Regenerate OpenAPI & TypeScript Schema
```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

---

## Part 2: Duration Parser & Formatter (`web/src/lib/duration.ts`)

Create `web/src/lib/duration.ts` with pure, dependency-free functions:

### 1. Constants & Types
```ts
/** 100 years in seconds — prevents absurd inputs from overflowing server timestamps. */
export const MAX_DURATION_SECS = 3_155_760_000;

export type ParseDurationResult =
  | { ok: true; seconds: number | undefined }
  | { ok: false; error: string };
```

### 2. `parseDurationSeconds(raw: string): ParseDurationResult`
Behavior:
- Trim `raw`. If empty (`""`), return `{ ok: true, seconds: undefined }`.
- If `raw` is a plain non-negative integer (`/^\d+$/`):
  - Parse with `Number(trimmed)`.
  - Reject if `!Number.isSafeInteger(n)` or `n > MAX_DURATION_SECS` (`"Duration is too large"`).
  - Return `{ ok: true, seconds: n }`.
- Otherwise, parse as one or more `<number><unit>` tokens separated by optional whitespace (case-insensitive):
  - Accepted unit aliases:
    - `s`, `sec`, `secs`, `second`, `seconds` → `1`
    - `m`, `min`, `mins`, `minute`, `minutes` → `60`
    - `h`, `hr`, `hrs`, `hour`, `hours` → `3600`
    - `d`, `day`, `days` → `86400`
    - `w`, `wk`, `wks`, `week`, `weeks` → `604800`
  - Pattern per token: `/(\d+(?:\.\d+)?)\s*([a-z]+)/gi` — ensure the **entire** trimmed string is consumed (only whitespace between tokens; reject trailing garbage, negative signs, unknown units, or bare numbers mixed with invalid tokens).
  - Sum `Number(amount) * multiplier` across all tokens, then `Math.round(total)`.
  - Reject if `!Number.isFinite(seconds)` or `seconds > MAX_DURATION_SECS` (`"Duration is too large"`).
  - Return `{ ok: true, seconds }`.
- On any syntax mismatch, return:
  `{ ok: false, error: "Use e.g. 30s, 15m, 24h, 7d, 1h 30m, or seconds" }`.

Examples to double-check:
- `""` → `undefined`
- `"0"` / `"0s"` → `0`
- `"30s"` → `30`
- `"30m"` → `1800`
- `"24h"` → `86400`
- `"7d"` → `604800`
- `"1w"` → `604800`
- `"1h 30m"` / `"1h30m"` → `5400`
- `"1.5h"` → `5400`
- `"3600"` → `3600`
- `"-5m"`, `"abc"`, `"10x"`, `"1h foo"` → `{ ok: false, error: ... }`

### 3. `formatDurationSeconds(seconds: number): string`
Converts a non-negative integer `seconds` into a compact, readable string using `d`, `h`, `m`, `s` that round-trips cleanly through `parseDurationSeconds`:
- If `seconds <= 0` or `!Number.isFinite(seconds)` → `"0s"`.
- Decompose `s = Math.trunc(seconds)`:
  - `d = Math.floor(s / 86400); s %= 86400;`
  - `h = Math.floor(s / 3600); s %= 3600;`
  - `m = Math.floor(s / 60); s %= 60;`
  - Join non-zero parts with `" "` (e.g., `86400` → `"1d"`, `5400` → `"1h 30m"`, `1800` → `"30m"`, `45` → `"45s"`, `604800` → `"7d"`).

### 4. `formatSecondsReadout(raw: string, seconds: number): string`
Builds the live readout text shown under/beside the input:
- Format the numeric count with thousands separators: `${seconds.toLocaleString("en-US")} s`.
- If `raw.trim()` is a plain integer (`/^\d+$/`) and `seconds >= 60`, include the human form too:
  - e.g. typing `86400` shows `= 1d · 86,400 s`
- Otherwise (e.g. typing `24h`, `30m`, `1h 30m`, or `45`), show:
  - e.g. typing `24h` shows `= 86,400 s`

---

## Part 3: Reusable `DurationInput` Component (`web/src/components/DurationInput.tsx`)

Create `web/src/components/DurationInput.tsx`:

```ts
export interface DurationInputProps {
  /** Stored duration in integer seconds, or undefined when empty. */
  value: number | undefined;
  onChange: (seconds: number | undefined) => void;
  /** When false (e.g. Retry policy fields), clearing the input shows an error instead of emitting undefined. */
  allowEmpty?: boolean;
  disabled?: boolean;
  placeholder?: string;
  ariaLabel?: string;
  /** Extra classes for the <input> (e.g. "h-7" in compact grids). */
  inputClassName?: string;
}
```

Implementation details:
- Local state `text` initialized from `typeof value === "number" ? formatDurationSeconds(value) : ""`.
- Local state `error: string | null`.
- Sync external `value` changes (e.g. when a different node is selected or Retry override checkbox toggles):
  - Track the last external `value` seen (or compare `value` against `parseDurationSeconds(text)`). When `value` prop changes and does not match the currently parsed `text`, reset `text` to `typeof value === "number" ? formatDurationSeconds(value) : ""` and clear `error`. (Keep this clean—e.g. track `prevValue` in state or ref—so typing `"24h"` is never overwritten with `"1d"` while the user is actively typing!)
- On `onChange` of the `<input type="text">`:
  - Update `text`.
  - Run `parseDurationSeconds(next)`:
    - If `!res.ok`: set `error = res.error` (do **not** call `onChange`).
    - If `res.seconds === undefined`:
      - If `allowEmpty === false`: set `error = "Enter a duration (e.g. 30s, 5m)"` (do **not** call `onChange`).
      - Else: clear `error` and call `onChange(undefined)`.
    - Otherwise: clear `error` and call `onChange(res.seconds)`.
- Visual layout:
  - `<input type="text" inputMode="text" spellCheck={false} ... className={inputCls(`font-mono ${error ? "border-accent-red" : ""} ${inputClassName ?? ""}`)} />`
  - Below the input:
    - If `error`: `<span className="text-[11px] text-accent-red">{error}</span>`
    - Else if `typeof value === "number"` (and `!disabled` or even when disabled so defaults like `30s` / `5m` are readable):
      `<span className="font-mono text-[11px] text-muted">{formatSecondsReadout(text, value)}</span>`
  - Use `aria-invalid={!!error}`.

---

## Part 4: Wire Into Studio (`FieldEditors.tsx` & `NodeInspector.tsx`)

### 1. `web/src/features/workflows/components/FieldEditors.tsx`
- Extend `Mode`:
  ```ts
  type Mode = "text" | "number" | "duration" | "bool" | "json" | "template";
  ```
- In `nativeMode(field: NodeField)`:
  - When `field.value_type === "int" && field.unit === "seconds"` → return `"duration"`.
- In `initialMode(field: NodeField, value: unknown)`:
  - Keep `if (typeof value === "string" && t !== "string" && t !== "any") return "template";` first so `{{ ... }}` templates open in template mode.
  - Otherwise return `nativeMode(field)` (preserving the `"any"` fallback logic).
- In `FieldEditor`:
  - Show a helpful type tag in the header: `{field.unit === "seconds" ? "duration (s)" : field.value_type}`.
  - Render `{mode === "duration" && <DurationFieldEditor field={field} value={value} onChange={onChange} />}`.
  - `DurationFieldEditor` wraps `<DurationInput>`:
    - `value={typeof value === "number" ? value : undefined}`
    - `onChange={onChange}`
    - `allowEmpty` (`true` — clearing sets `undefined` so optional defaults apply)
    - `placeholder`: if `typeof field.default === "number"`, `"Default: ${formatDurationSeconds(field.default)} (${field.default}s)"`, else `"e.g. 30m, 24h, 7d"`
    - `ariaLabel={field.name}`
  - Ensure `FieldEditor` is keyed per node in `NodeInspector` (already keyed on `node.id` in `NodeInspector`, and `DurationInput` also syncs on external `value` changes).

### 2. `web/src/features/workflows/components/NodeInspector.tsx` (`RetrySection`)
- Update `RETRY_FIELDS`:
  ```ts
  const RETRY_FIELDS: { key: keyof RetryPolicy; label: string; step: number; isDuration?: boolean }[] = [
    { key: "max_attempts", label: "Retries", step: 1 },
    { key: "base_delay_secs", label: "Base delay", step: 1, isDuration: true },
    { key: "backoff_multiplier", label: "Backoff ×", step: 0.1 },
    { key: "max_delay_secs", label: "Max delay", step: 1, isDuration: true },
  ];
  ```
- When `isDuration` is true, render `<DurationInput>` with:
  - `value={policy[key]}`
  - `allowEmpty={false}`
  - `disabled={value === null}`
  - `inputClassName="h-7"`
  - `ariaLabel={label}`
  - `onChange={(secs) => { if (value && secs !== undefined) onChange({ ...value, [key]: secs }); }}`

---

## Tests to Write

1. **Backend tests**:
   - In `crates/caviar-nodes/tests/flow_and_human_nodes.rs`:
     - Verify `deduplicate` with a huge `ttl_secs` (e.g. `i64::MAX`) returns a permanent failure (`NodeOutcome::Fail`) instead of panicking.
   - In `crates/caviar-server/tests/catalog_api_test.rs` (or a new test in `crates/caviar-nodes/`):
     - Verify `deduplicate.ttl_secs`, `delay.duration_secs`, and `request.timeout_secs` declare `unit == Some(NodeFieldUnit::Seconds)` (and serialize `"unit": "seconds"` via `field_dto`), while non-duration fields omit `"unit"`.
2. **Frontend checks**:
   - Verify TypeScript types, ESLint, and Vite production build succeed cleanly.
   - Sanity-check `parseDurationSeconds` & `formatDurationSeconds` edge cases (`30s`, `30m`, `24h`, `7d`, `1w`, `1h 30m`, `1.5h`, `0`, `3600`, empty string, invalid inputs, overflow).

---

## Files to Touch
- `crates/caviar-core/src/node.rs`
- `crates/caviar-protocol/src/workflows.rs`
- `crates/caviar-server/src/catalog_api.rs`
- `crates/caviar-nodes/src/flow.rs`
- `crates/caviar-nodes/src/external.rs`
- `crates/caviar-nodes/tests/flow_and_human_nodes.rs`
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)
- `web/src/lib/duration.ts` (new)
- `web/src/components/DurationInput.tsx` (new)
- `web/src/features/workflows/components/FieldEditors.tsx`
- `web/src/features/workflows/components/NodeInspector.tsx`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun install --frozen-lockfile && bun --bun run gen:api && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
