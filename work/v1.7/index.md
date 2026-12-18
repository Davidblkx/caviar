# Caviar v1.7 Implementation Plan

This folder contains the self-contained implementation tasks for **v1.7: Workflow-Scoped Types (#15) and Ticket/Events Management (#16)**. Each task file is designed to be handed directly to an implementation agent with exact file paths, DTO shapes, SQL migrations, architectural decisions, and verification steps.

## Workflow & Branch Rules

- **Work directly from `main`** (one commit per task or logical milestone, matching v1.4–v1.6).
- Mark each task checkbox (`☐` → `☑`) in the table below as it completes.
- **Keep Implementation Notes up to date**: If during implementation you intentionally deviate from a task spec (e.g., cleaner helper signature, minor UI polish, extra edge case handled, or test adjustment), record a brief bullet in the **Implementation Notes** section below so everything can be reviewed after all tasks are complete.

## Architectural Decisions Locked In

1. **Workflow-Scoped Local Types (#15)**:
   - Migration `0011_workflow_scoped_types.sql` adds `workflow_id TEXT REFERENCES workflows (id) ON DELETE CASCADE` (+ index) to `custom_types`.
   - **Scope invariants**:
     - Global types have `workflow_id = None` (and optional `folder_id`). Workflow-local types have `workflow_id = Some(wf_id)` and `folder_id = None` (local types do not live in global `type_folders`).
     - Name uniqueness is case-insensitive within `(workflow_id, folder_id)`: two workflows can each define a local `Result`, and global root can also define `Result`.
     - **Reference hierarchy**: Global types may only reference global types; local types of workflow `W` may reference global types or local types of `W` (never another workflow's local types). Enforced in `caviar-core::custom_types`, `workflows` (`input_type_id`), and runtime node resolution (`gemini` / `gemini_decision` using `ctx.workflow_id`).
     - `type_folders::delete_and_reparent` ignores workflow-local types (`workflow_id.is_none()`) so root folder deletion never collides with local types.
   - **Workflow `input_type_id`**: allowed to be either a global struct or a local struct of the **same** workflow; `WorkflowSummaryDto` gains `input_type_name: Option<String>` so `SubWorkflowPicker` displays any target workflow's expected input type cleanly even when it is local.
   - **Atomic promotion (`POST /api/v1/types/{id}/promote`)**: promotes a workflow-local type to global (into an optional `folder_id`), **atomically promoting any transitive nested local types it depends on** in the same transaction (rejecting with `409 Conflict` if any promoted name collides in the destination folder).
   - **Atomic workflow duplication (`POST /api/v1/workflows/{id}/duplicate`)**: clones the workflow row, clones all its local `custom_types` with fresh UUIDs, remaps nested `Struct`/`EnumRef` references inside their `fields_json`, and remaps `input_type_id`, node `output_type_id`, `gemini.input.output_type_id`, and `gemini_decision.input.questions.*.enum_type_id` (leaving global type refs shared).
   - **Studio & JSON import UX**:
     - `StudioTypesDrawer` shows **"This workflow"** (local types with Edit, **Promote to global**, and **Delete**) plus a secondary **"Global types"** section; `New` / `From JSON` defaults to workflow-local with a scope toggle to create Global.
     - `TypePicker` & `AwaitInputFieldsEditor` group choices into `<optgroup label="This workflow">` and `<optgroup label="Global">`.
     - `CreateTypeFromJsonButton` defaults to workflow-local in Studio (`DebugPanel`) **and** on `JobDetailPage` when the job's workflow still exists (with a Global toggle).
     - `/types` (`TypesPage`) continues managing global types only (`GET /api/v1/types` returns global types by default; `?workflow_id=<id>` returns global + that workflow's local types).

2. **Ticket/Events Management (#16)**:
   - **Namespace & Routing**: UI lives at `/events` (sidebar **"Events"**), while backend modules, REST routes, SSE domain, and workflow nodes use the collision-free **`tickets`** namespace (`/api/v1/tickets/events/*`, `caviar_core::tickets`, `DomainServices.tickets`, `NodeCategory::Tickets`, `tickets.*` pub/sub events) so there is zero collision with the workflow event bus (`caviar_core::events`, `/api/v1/events/catalog`, `/api/v1/events/emit`).
   - **Schema (`0012_tickets_events.sql`)**:
     - `ticket_events`: `id`, `title`, `category` (`concert | festival | cinema | theater | sports | travel | conference | other`), `status` (`upcoming | attended | cancelled`), `event_date` (`YYYY-MM-DD`), optional `start_time` (`HH:MM`), optional `end_date`, optional `end_time`, `location`, `url`, `notes`, optional `user_id` (household owner / `NULL` = Shared), optional `invoice_id` (`REFERENCES invoices(id) ON DELETE SET NULL`), `created_at`, `updated_at`.
     - `event_tickets`: `id`, `event_id` (`ON DELETE CASCADE`), `kind` (`file | qr | link`), `label`, `seat`, `file_id` (`REFERENCES stored_files(id) ON DELETE SET NULL`), `qr_content`, `url`, `position`, `created_at`, `updated_at`.
   - **Tickets & QR codes**:
     - Strict per-kind validation (`file` requires existing `file_id`, `qr` requires non-empty `qr_content`, `link` requires `http(s)://` `url`).
     - Client-side SVG QR rendering via `qrcode` on an explicit white quiet-zone container (`bg-white p-3 rounded-md`) so scanners work reliably on dark themes.
     - 1-click `TicketViewerModal` (PDF/image preview, scannable QR card + copy, external ticket link) launchable from both `/events` and the `/` Dashboard.
   - **Workflow automation**:
     - New `NodeCategory::Tickets` and 4 built-in nodes: `tickets_create_event`, `tickets_update_event`, `tickets_add_ticket`, `tickets_find_events` (with docs in `docs/nodes/`).
     - Built-in pub/sub events under `"tickets."` (`tickets.event.created`, `tickets.event.updated`, `tickets.event.cancelled`, `tickets.ticket.added`).
   - **Dashboard (`/`)**:
     - 5-column top KPI strip (`min-[1280px]:grid-cols-5`) adding an **"Upcoming events"** card (next 30 days count).
     - **"Upcoming events"** widget card listing the next 5 upcoming events (soonest-first) with date/countdown, location, and a 1-click ticket viewer button.

## SQLite Migration Allocation

| Migration | Task | Purpose |
|---|---|---|
| `0011_workflow_scoped_types.sql` | Task 01 | Add `workflow_id` (`ON DELETE CASCADE`) and index to `custom_types` |
| `0012_tickets_events.sql` | Task 05 | Create `ticket_events` and `event_tickets` tables and indexes |

## Task Execution Order & Dependencies

| # | Task File | Depends On | Area | Done |
|---|---|---|---|---|
| 01 | [01-workflow-types-backend-core.md](./01-workflow-types-backend-core.md) | — | Migration `0011`, `custom_types.workflow_id` storage/core scoping, `promote_to_global`, `input_type_name`, runtime scope checks (#15) | ☑ |
| 02 | [02-workflow-types-api-and-duplicate.md](./02-workflow-types-api-and-duplicate.md) | 01 | `GET /types?workflow_id=`, `POST /types/{id}/promote`, atomic `POST /workflows/{id}/duplicate`, cascade SSE, OpenAPI & tests (#15) | ☑ |
| 03 | [03-workflow-types-studio-drawer-and-forms.md](./03-workflow-types-studio-drawer-and-forms.md) | 02 | Scoped `typesApi`, `WorkflowList` duplicate API, `StudioTypesDrawer` local+global+promote/delete, `TypeFormDrawer` & `JsonImportDrawer` scope (#15) | ☑ |
| 04 | [04-workflow-types-pickers-and-studio-wiring.md](./04-workflow-types-pickers-and-studio-wiring.md) | 03 | Grouped `TypePicker` & `AwaitInputFieldsEditor`, thread `workflowId` across Studio, `DecisionQuestionsEditor`, `SubWorkflowPicker`, `RunInputEditor` (#15) | ☑ |
| 05 | [05-tickets-events-backend.md](./05-tickets-events-backend.md) | 01 (migration order) | Migration `0012`, `tickets` protocol/storage/core service, `tickets.*` pub/sub events, `/api/v1/tickets/events/*` REST API & tests (#16) | ☑ |
| 06 | [06-tickets-events-workflow-nodes.md](./06-tickets-events-workflow-nodes.md) | 05 | `NodeCategory::Tickets`, `tickets_create_event`/`update_event`/`add_ticket`/`find_events` nodes, Studio category meta, docs & tests (#16) | ☑ |
| 07 | [07-tickets-events-ui-and-qr-viewer.md](./07-tickets-events-ui-and-qr-viewer.md) | 05 | `qrcode` SVG renderer, `TicketViewerModal`, `EventFormDrawer` (file/QR/link tickets), `/events` page & sidebar nav (#16) | ☑ |
| 08 | [08-tickets-events-dashboard.md](./08-tickets-events-dashboard.md) | 07 | Dashboard `/` 30-day Upcoming Events KPI card + Upcoming Events widget with 1-click `TicketViewerModal` (#16) | ☑ |

## Implementation Notes (deviations from the task files)

*Implementation agents: add a bullet here whenever you adjust a spec detail, add a helper, or discover an edge case during execution so it can be reviewed once v1.7 is complete.*

- **Task 01**:
  - `compile_struct_schema` was replaced by `compile_struct_schema_for_workflow`; only workflow nodes used it.
  - `InputTypeWrongWorkflow` carries the type name instead of its id, like `InputTypeNotStruct`.
  - `web/openapi.json` and the TS schema were already regenerated here: a test fails when they are stale.
- **Task 02**:
  - `gemini_decision.questions` is a map of question ids, not an array. Instead of naming node inputs one by one, `WorkflowRecord::remap_types` replaces the copied ids in every string of a node input, so nested, templated or future type settings follow too.
  - The duplicate body is required (`{}` is enough), like the other POST endpoints.
- **Task 03**:
  - No `defaultScope` prop: every caller with a `workflowId` starts on "This workflow", which is the default.
  - The JSON helpers take one `TypeTarget { workflowId, folderId }` instead of two optional ids.
  - New shared pieces: `SegmentedControl` in `ui.tsx` (also used by the Struct/Enum switch) and `features/types/TypeScope.tsx`. The type form also rejects a nested type that is no longer on offer after switching to Global.
  - Global types used by the workflow come first and are marked "In use" (local ones too), rather than split in two lists.
- **Task 04**:
  - The `This workflow` / `Global` groups live in one `TypeOptions` component used by `TypePicker`, `AwaitInputFieldsEditor` and the type form.
  - `SubWorkflowPicker` prefers the live type label and falls back to `input_type_name`, so a rename shows up at once.
  - Tasks 03 and 04 were exercised in headless Firefox: drawer, scope toggle, JSON import, promote, delete, duplicate, all pickers, variable picker, run and debug forms, job detail.
- **Task 05**:
  - `today` for `upcoming_only` is the date in the configured timezone (`ConfigStore::today`), not UTC, since event dates are local dates.
  - `patch` never rewrites ticket rows. Deleting a stored file leaves its `file` ticket with `file_id = null`; such an event can still be patched, while a `PUT` listing that ticket is rejected until it is fixed or removed.
  - The batch ticket loader binds one JSON array (`json_each`) instead of building an `IN (?, ?, …)` list.
  - `tickets.ticket.added` carries `{ event_id, event_title, ticket }` and is only emitted by the add-ticket endpoint and node, not for tickets sent inline with an event.
  - Deleting an event emits no workflow event (the plan lists four), only the SSE change; stored files are kept.
- **Task 06**:
  - The `not_found` branches output the requested id (`id` / `event_id`), like `package_update`, instead of nothing.
  - In `tickets_update_event`, an empty string clears an optional field; a missing one keeps it.
  - Blank and null fields inside inline `tickets` items are ignored, because extracted data usually has every key.
- **Task 07**:
  - `QrCodeSvg` reads `modules.get(row, col)`: the sample in the plan passes `(x, y)`, which draws a transposed code that some scanners reject. Verified against the library's own text renderer. The quiet zone is the standard 4 modules.
  - `InvoicePicker` moved to `features/finance/InvoicePicker.tsx`; the list row is its own `EventRow.tsx`.
  - The open event lives in `?event=<id>` itself, so links also work for events the current filters hide (fetched by id).
  - `today()` from `financeData.ts` is reused instead of adding `localIsoDate`; `addDays` replaces `localIsoDateOffset`.
  - Exercised in headless Firefox: create with all three ticket kinds, viewer, edit, filters, attended, delete, direct link.
- **Task 08**:
  - The widget grid is the uniform 2×2 (1280 px) / 4×1 (1920 px) variant from the plan. Long workflow names in "Recent jobs" now truncate; they used to push the table out of its card.
  - The event title links to `/events?event=<id>`; the ticket button opens the viewer on the Dashboard.
  - Exercised in headless Firefox at 1280, 1400 and 1920 px: empty state, 30-day count, amber tone, QR and PDF viewer.

## Standard Verification Checklist (Every Task)

Every task must pass before being considered complete:

```bash
# Backend checks (Rust Edition 2024, unsafe_code = "forbid")
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Whenever API DTOs or routes change:
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)

# Frontend checks (whenever web/ files change):
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
