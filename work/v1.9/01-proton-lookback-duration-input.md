# Task 01: Proton Mail Reader Lookback Duration Input (#21)

## Dependencies
- None.

## Goal
Allow users to enter human-readable durations (like `24h`, `3d`, `1w`, `2d 12h`, or plain hours like `72`) for `proton_mail_reader.lookback_hours` in Workflow Studio—reusing the same `DurationInput` UX used for `deduplicate.ttl_secs`—while keeping the stored JSON field as integer hours (`lookback_hours`) for full backward compatibility with existing workflows and the `proton-bridge` sidecar.

---

## Detailed Changes

### 1. Backend: Add `NodeFieldUnit::Hours` and attach it to `lookback_hours`

1. **`crates/caviar-core/src/node.rs`**:
   - Extend `NodeFieldUnit` with `Hours`:
     ```rust
     #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
     #[serde(rename_all = "snake_case")]
     pub enum NodeFieldUnit {
         /// Integer duration stored in seconds. Studio shows an input accepting `30m`, `24h`, `7d`.
         Seconds,
         /// Integer duration stored in hours. Studio shows an input accepting `12h`, `3d`, `1w`.
         Hours,
     }
     ```
2. **`crates/caviar-protocol/src/workflows.rs`**:
   - Extend `NodeFieldUnitDto` with `Hours`:
     ```rust
     #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
     #[serde(rename_all = "snake_case")]
     pub enum NodeFieldUnitDto {
         /// Integer duration in seconds.
         Seconds,
         /// Integer duration in hours.
         Hours,
     }
     ```
3. **`crates/caviar-server/src/catalog_api.rs`**:
   - In `field_dto`, map `NodeFieldUnit::Hours => NodeFieldUnitDto::Hours`.
4. **`crates/caviar-nodes/src/proton.rs`**:
   - Import `NodeFieldUnit` from `caviar_core::node`.
   - In `ProtonMailReader::inputs`, add `.with_unit(NodeFieldUnit::Hours)` to `lookback_hours`:
     ```rust
     NodeField::optional("lookback_hours", T::Int, "How far back to search")
         .with_default(24)
         .with_unit(NodeFieldUnit::Hours),
     ```
5. **`crates/caviar-server/tests/catalog_api_test.rs`**:
   - Update `second_based_inputs_declare_their_unit` (or add a companion assertion / test) to verify `proton::ProtonMailReader::new(http)` declares `("lookback_hours", json!("hours"))`.
6. **Regenerate OpenAPI schema & TypeScript types**:
   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   (cd web && bun --bun run gen:api)
   ```
   Verify `web/src/api/schema.d.ts` now has `NodeFieldUnitDto: "seconds" | "hours"`.

---

### 2. Frontend: Support `"hours"` unit in `duration.ts`, `DurationInput.tsx`, and `FieldEditors.tsx`

1. **`web/src/lib/duration.ts`**:
   - Keep existing `parseDurationSeconds`, `formatDurationSeconds`, `formatSecondsReadout` intact (or build them on shared helpers) and add hour-based equivalents:
     - `export const MAX_DURATION_HOURS = Math.floor(MAX_DURATION_SECS / 3600);` (100 years in hours).
     - `export type ParseDurationHoursResult = { ok: true; hours: number | undefined } | { ok: false; error: string };`
     - `parseDurationHours(raw: string): ParseDurationHoursResult`:
       - Empty / whitespace-only string → `{ ok: true, hours: undefined }`.
       - Plain integer (`^\d+$`) → parsed directly as hours.
       - Shorthand tokens (`(\d+(?:\.\d+)?)\s*([a-z]+)`):
         - Allowed units:
           - `h`, `hr`, `hrs`, `hour`, `hours` → `1`
           - `d`, `day`, `days` → `24`
           - `w`, `wk`, `wks`, `week`, `weeks` → `168`
         - Reject any other unit (including `s`/`sec`/`m`/`min`) with a clear error: `"Use whole hours, days or weeks (e.g. 12h, 3d, 1w)"`.
         - Reject non-whole-hour totals (e.g. `1.5h` → `1.5` hours; note `0.5d` = `12` hours IS a whole hour and may be accepted): check `Math.abs(total - Math.round(total)) > 1e-9` and return `{ ok: false, error: "Use whole hours (e.g. 12h, 3d, 1w)" }`.
         - Range check: `!Number.isFinite(hours) || hours > MAX_DURATION_HOURS` → `{ ok: false, error: "Duration is too large" }`.
     - `formatDurationHours(hours: number): string`:
       - If `!Number.isFinite(hours) || hours <= 0` return `"0h"`.
       - Decompose `Math.trunc(hours)` into `d` (`24`) and `h` (`1`), e.g. `72` → `"3d"`, `36` → `"1d 12h"`, `24` → `"1d"`, `12` → `"12h"`.
     - `formatHoursReadout(raw: string, hours: number): string`:
       - `count = "${hours.toLocaleString("en-US")} h"`.
       - If `PLAIN_INT.test(raw.trim()) && hours >= 24`, return `` `= ${formatDurationHours(hours)} · ${count}` ``; otherwise return `` `= ${count}` ``.
2. **`web/src/components/DurationInput.tsx`**:
   - Add optional prop `unit?: "seconds" | "hours"` (default `"seconds"`).
   - Pick parser, formatter, readout formatter, and empty-value error message based on `unit`:
     - `"seconds"`: existing behavior (`parseDurationSeconds`, `formatDurationSeconds`, `formatSecondsReadout`, empty error `"Enter a duration (e.g. 30s, 5m)"`).
     - `"hours"`: hour helpers (`parseDurationHours`, `formatDurationHours`, `formatHoursReadout`, empty error `"Enter a duration (e.g. 12h, 3d, 1w)"`).
   - Preserve the existing UX where typing `"24h"` keeps `"24h"` in the input instead of snapping to `"1d"` while the external `value` hasn't changed.
3. **`web/src/features/workflows/components/FieldEditors.tsx`**:
   - In `nativeMode(field)`:
     ```ts
     if (field.value_type === "int" && (field.unit === "seconds" || field.unit === "hours")) return "duration";
     ```
   - In the type badge (`FieldEditor`):
     ```ts
     {field.unit === "seconds" ? "duration (s)" : field.unit === "hours" ? "duration (h)" : field.value_type}
     ```
   - In `DurationFieldEditor`:
     - Determine `const unit = field.unit === "hours" ? "hours" : "seconds";`
     - Pass `unit={unit}` to `<DurationInput />`.
     - Format default placeholder using `formatDurationHours` when `unit === "hours"` (e.g. `` `Default: ${formatDurationHours(field.default)} (${field.default}h)` ``, fallback `"e.g. 12h, 3d, 1w"`).

---

### 3. Documentation

- **`docs/nodes/proton_mail_reader.md`**:
  - Update the `lookback_hours` row in the Inputs table to note that Workflow Studio accepts duration shorthand (e.g. `12h`, `3d`, `1w`), stored as integer hours.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / UI checks:
1. Open a workflow containing `proton_mail_reader` in Studio and select it.
2. Confirm `lookback_hours` shows `duration (h)` with placeholder `Default: 1d (24h)`.
3. Type `3d` → readout shows `= 72 h` and the saved JSON has `"lookback_hours": 72`.
4. Type `30m` or `1.5h` → red validation error appears and the stored value is not corrupted.
5. Toggle `{{ }}` mode → still switches cleanly to template editing and back.
6. Confirm `deduplicate.ttl_secs` still works identically in `duration (s)` mode.
