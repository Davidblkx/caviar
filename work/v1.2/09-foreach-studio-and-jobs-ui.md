# Task 09: `for_each` Studio Editor, Parent/Child Jobs UI & Docs

## Dependencies
- **Task 08** (`08-foreach-subjobs-engine-and-node.md`) must be completed first.

## Goal
Expose the new `for_each` sub-workflow node and parent/child job relationships cleanly in the Web UI:
1. Custom **Workflow Picker** dropdown for `for_each.workflow_id` in Studio `NodeInspector`.
2. **`waiting_children` status badge** and **Parent / Child Jobs** navigation & progress view on `JobDetailPage` and `JobsPage`.
3. Node documentation at `docs/nodes/for_each.md`.

---

## Part 1: Backend API Endpoint for Child Jobs (`crates/caviar-server`)

1. In `crates/caviar-server/src/jobs_api.rs`:
   - Add `GET /api/v1/jobs/{id}/children` returning `Vec<JobSummaryDto>` (ordered by `item_index ASC`, combining active `jobs` and archived `job_history` via `list_children` from Task 08).
   - Register the route in `utoipa` OpenAPI and regenerate:
     ```bash
     cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
     cd web && npm run gen:api
     ```

---

## Part 2: Studio `NodeInspector` Workflow Picker

1. **`web/src/features/workflows/components/NodeInspector.tsx`**:
   - When `entry.key === "for_each" && field.name === "workflow_id"`, render a `<select>` dropdown listing all workflows (excluding the currently edited workflow ID to prevent self-recursion):
     - Option label: `<workflow.name>` (and if `workflow.input_type_id` is set, show the input type name in parentheses as a hint, e.g. `"Process Invoice (InvoiceItem)"`).
     - Include a quick link button `"Open sub-workflow ↗"` to jump to `/workflows/<id>`.
   - When `entry.key === "for_each" && field.name === "on_item_error"`, render a `<select>` with `"fail_fast"` (`"Fail fast (stop on first error)"`) and `"collect_all"` (`"Collect all (continue on errors)"`).

---

## Part 3: Jobs UI & Status Badge

1. **`web/src/components/StatusBadge.tsx`**:
   - Add `"waiting_children"` → label `"Waiting for sub-jobs"`, info/blue or purple pulsing/active badge style matching `"waiting_user"` / `"waiting_time"`.
2. **`web/src/features/jobs/JobDetailPage.tsx`**:
   - **Parent link**: If `job.parent_job_id` is set, render a subtle header banner/pill: `"Sub-job #{item_index + 1} of parent job <link>"` linking to `/jobs/${job.parent_job_id}`.
   - **Child Jobs section**: Fetch `GET /api/v1/jobs/{id}/children` (with SSE/polling refresh while `status === "waiting_children"`). When `children.length > 0`, render a `"Sub-jobs"` card showing:
     - Progress summary: e.g. `3 / 5 completed · 0 failed` with a progress bar.
     - Compact table of child jobs: `#` (`item_index + 1`), workflow name, `<StatusBadge />`, duration, and link to `/jobs/${child.id}` (plus `last_error` tooltip/snippet if failed).
3. **`web/src/pages/JobsPage.tsx`** (or job list table):
   - Add `"waiting_children"` to any status filter list if present.
   - Show a small `"Sub-job"` badge or parent icon on child job rows so top-level jobs and sub-jobs are easy to distinguish.

---

## Part 4: Documentation

- Create `docs/nodes/for_each.md` matching the structure of `docs/nodes/emit_event.md` / `docs/nodes/transform.md`, documenting:
  - Inputs (`items`, `workflow_id`, `item_field`, `context`, `on_item_error`)
  - Outputs (`results`, `errors`, `total`, `succeeded`, `failed`)
  - Error policies (`fail_fast` vs `collect_all`)
  - Cycle & depth guardrails
  - Example workflow pairing `for_each` with a sub-workflow and Complex Types.

---

## Files to Touch
- `crates/caviar-server/src/jobs_api.rs`
- `crates/caviar-server/src/lib.rs` (router + OpenAPI registration)
- `web/openapi.json` & `web/src/api/schema.d.ts` (generated)
- `web/src/components/StatusBadge.tsx`
- `web/src/features/workflows/components/NodeInspector.tsx`
- `web/src/features/jobs/JobDetailPage.tsx`
- `web/src/pages/JobsPage.tsx`
- `docs/nodes/for_each.md` (new)

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api && npm run build
```
