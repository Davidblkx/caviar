# Caviar v1.9 Implementation Plan

This folder contains the self-contained implementation tasks for **v1.9**. Each task file is designed to be handed directly to a lighter implementation agent with exact file paths, component APIs, architectural decisions, and verification steps.

## Workflow & Branch Rules

- **Work directly from `main`** (one commit per task or logical milestone, matching v1.4–v1.8).
- Mark each task checkbox (`☐` → `☑`) in the table below as it completes.
- **Keep Implementation Notes up to date**: If during implementation you intentionally deviate from a task spec (e.g., cleaner helper signature, minor UI polish, extra edge case handled, or test adjustment), record a brief bullet in the **Implementation Notes** section below so everything can be reviewed after all tasks are complete.

## Architectural Decisions Locked In

1. **Proton Mail Reader Lookback Duration Input ([#21](https://github.com/Davidblkx/caviar/issues/21))**:
   - **Keep `lookback_hours` as integer hours** (100% backward-compatible with existing workflows, `keep_unseen` TTL calculation, and the `proton-bridge` sidecar API).
   - **Add `NodeFieldUnit::Hours`** (`NodeFieldUnitDto::Hours`, `"hours"` in OpenAPI) alongside `Seconds`, and attach `.with_unit(NodeFieldUnit::Hours)` to `proton_mail_reader.lookback_hours`.
   - **Generalize `DurationInput` & `web/src/lib/duration.ts`** with `unit?: "seconds" | "hours"` (default `"seconds"`):
     - In `"hours"` mode, accepts `h`/`hr`/`hrs`/`hour`/`hours`, `d`/`day`/`days`, `w`/`wk`/`wks`/`week`/`weeks`, or plain integer hours (e.g. `24`, `48h`, `3d`, `1w`, `2d 12h`).
     - **Rejects sub-hour units** (e.g. `30m`, `60s`) and non-whole-hour values (e.g. `1.5h`) with a clear validation message instead of silently rounding.
     - Displays a readable readout (e.g. `3d` → `= 72 h`, `72` → `= 3d · 72 h`).

2. **Time Built-in Expression Functions ([#22](https://github.com/Davidblkx/caviar/issues/22))**:
   - **Function set (snake_case, matching existing builtins)** under category `"time"`:
     - `now()` → current datetime in configured `general.timezone` formatted as RFC 3339 with whole seconds and offset (e.g. `"2026-12-21T12:34:56+00:00"`).
     - `today()` → current date in configured `general.timezone` formatted as `"YYYY-MM-DD"`.
     - `is_after_today(date)` → `true` if `date` is strictly after `today()` in `general.timezone`.
     - `is_before_today(date)` → `true` if `date` is strictly before `today()` in `general.timezone`.
   - **Date parsing**: `is_after_today` and `is_before_today` accept both `YYYY-MM-DD` date strings and RFC 3339 datetime strings (converting RFC 3339 timestamps to `general.timezone` before extracting the calendar date). Invalid or non-string inputs return `ExprError::Type`.
   - **Deterministic scope**: Carry `now: chrono::DateTime<chrono_tz::Tz>` on `InterpolationScope` (and `timezone: chrono_tz::Tz` on `NodeContext`) so evaluation stays synchronous and unit tests can pin `now` and timezone cleanly.
   - **Studio Expression Editor**: Add `{ id: "time", label: "Time & dates" }` to `CATEGORIES` in `ExpressionEditorModal.tsx` so all 4 functions appear in the Functions tab.

3. **Invoice Status on Create ([#23](https://github.com/Davidblkx/caviar/issues/23))**:
   - **Expose optional `status` on `finance_create_invoice`** with the exact same manual status rules as `finance_update_invoice` and `FinanceService::check_manual_status`: accepts `"undefined"` (default), `"unpaid"`, or `"cancelled"`; rejects `"paid"`, `"partially_paid"`, and `"overdue"` (payments continue to be recorded via `finance_consolidate_invoice`).
   - **Studio `NodeInspector` dropdown**: Render a `StructuredOrRaw` `<select>` for `status` on both `finance_create_invoice` and `finance_update_invoice` (with `{{ }}` template toggle so users can bind expressions like `{{if(is_after_today(extract.parsed.due_date), "unpaid", "undefined")}}`).

## Task Execution Order & Dependencies

All three tasks are independent and can be executed in any order (running them sequentially in numerical order keeps commits clean).

| # | Task File | Depends On | Area | Done |
|---|---|---|---|---|
| 01 | [01-proton-lookback-duration-input.md](./01-proton-lookback-duration-input.md) | — | Add `NodeFieldUnit::Hours`, attach to `proton_mail_reader.lookback_hours`, extend `DurationInput` & `FieldEditors` for hour-based durations, regen OpenAPI & update docs (#21) | ☑ |
| 02 | [02-time-builtin-functions.md](./02-time-builtin-functions.md) | — | Add `now` (`DateTime<Tz>`) to `InterpolationScope`, implement `now()`, `today()`, `is_after_today(date)`, `is_before_today(date)` in `expr.rs`, expose `"time"` category in `ExpressionEditorModal`, add tests & docs (#22) | ☑ |
| 03 | [03-invoice-status-on-create.md](./03-invoice-status-on-create.md) | — | Add optional `status` (`undefined`/`unpaid`/`cancelled`) to `finance_create_invoice`, add Studio `NodeInspector` dropdown for create & update invoice nodes, add tests & docs (#23) | ☑ |

## Implementation Notes (deviations from the task files)

*Implementation agents: add a bullet here whenever you adjust a spec detail, add a helper, or discover an edge case during execution so it can be reviewed once v1.9 is complete.*

- **01**: `DurationInput` now puts back the value stored when editing began while the text is invalid (both units). Without it, typing `30m` in an hours field passes through a valid `30` and leaves 30 hours stored under the error.
- **01**: `second_based_inputs_declare_their_unit` was renamed `duration_inputs_declare_their_unit` and extended, rather than adding a second test.
- **02**: `is_after_today(null)` / `is_before_today(null)` return `ExprError::NullType` (not `Type`), like the other functions, so a `switch` case on a missing date is `false` instead of failing the step.
- **02**: Added an engine-level test (`debug_mode.rs`) that `general.timezone` reaches `now()` in both real steps and debug previews.
- **03**: `StructuredOrRaw` got an optional `rawLabel` prop (default `raw JSON`) so the `status` toggle reads `{{ }}` as specified; other fields keep their label.
- **03**: The docs example uses `is_after_today(extract.parsed.due_date ?? today())`, so an invoice without a due date stays `undefined` instead of failing the step.
