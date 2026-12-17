# Caviar v1.5 Implementation Plan

This folder contains the self-contained implementation tasks for **v1.5: Finance Bulk & Rule Ergonomics, Studio Node Picker, Invokable Workflows, Workflow Folders, Reusable Enums, Read-Only SQL & Gemini Decision Models**. Each task file is designed to be handed directly to an implementation agent with exact file paths, DTO shapes, architectural decisions, and verification steps.

## Workflow & Branch Rules

- **Work directly from `main`** (one commit per task or logical milestone, matching v1.3 and v1.4).
- Mark each task checkbox (`☐` → `☑`) in the table below as it completes.
- **Keep Implementation Notes up to date**: If during implementation you intentionally deviate from a task spec (e.g., cleaner helper signature, minor UI polish, extra edge case handled, or test adjustment), record a brief bullet in the **Implementation Notes** section below so everything can be reviewed after all tasks are complete.

## Architectural Decisions Locked In

1. **Upcoming Payments on `/finance` (#8)**:
   - Strict 30-day window (`today ..= today + 30 days`) over open invoices (`undefined`, `unpaid`, `partially_paid`), excluding `overdue`, `paid`, and `cancelled`, ordered soonest-first (`due_date ASC, id ASC`).
   - Returned on `FinanceSummaryDto` (`upcoming_invoices`, `upcoming_invoices_total_cents`), respecting the active `owner` filter and independent of the selected KPI `month`.
   - Rendered between KPI cards and Budgets on `FinanceOverviewTab.tsx` with total remaining summary, inline Pay/Reconcile (`ConsolidationDrawer`), and link to `/finance?tab=invoices&invoice=<id>`.
2. **Apply Provider Rules (#9)**:
   - `POST /api/v1/finance/provider-mappings/apply` evaluates current rules using the exact same matching precedence as `lookup_mapping` (exact wins, then longest `contains`) in a single atomic transaction.
   - Checkboxes in a compact modal launched from the `Provider → category rules` card header: Invoices (checked), Ledger rows (checked), and Override existing categories (unchecked).
   - When `override_existing` is checked and an item matches **no** rule, its existing category is preserved.
3. **Easy Provider Rule Creation (#10)**:
   - Broadens `InvoicesTab.tsx` checkboxes to select **any** invoice (including `paid`/`cancelled`), keeping **Reconcile selected** scoped to open invoices in the selection.
   - Two entry points: (a) **"Create rules"** selection bar modal deduplicating providers, flagging existing rules to update or skip, with an optional *"Also apply rules to uncategorized invoices & ledger rows"* checkbox (checked by default, calling Task 02's endpoint); (b) inline *"Also save / update provider rule"* checkbox inside `InvoiceFormDrawer.tsx`.
4. **Bulk Invoice Editing & Deletion (#11)**:
   - Dedicated atomic endpoints: `POST /api/v1/finance/invoices/bulk-update` and `POST /api/v1/finance/invoices/bulk-delete`.
   - Bulk-editable opt-in fields: **Category** (set or clear), **User / Owner** (set or Shared), **Status** (`undefined`/`unpaid`/`cancelled`), and **Provider**.
   - Changing **Status** is disabled in the modal (and rejected atomically with `409 Conflict` on the backend) if any selected invoice has linked payments (`paid_cents > 0`).
   - Includes **Delete selected** with confirmation mentioning linked payments when present.
5. **Studio Node Select Picker (#12)**:
   - Floating command-palette popover (`NodePickerPopover.tsx`) anchored near the drop point (clamped to viewport) with auto-focused search, `ArrowUp`/`ArrowDown`/`Enter`/`Escape` keyboard nav.
   - Opens when dragging from a node's **output (source) handle** onto empty canvas (excluding `start`, which has no input handle) and wires the new node automatically.
   - Also opens centered over the canvas via `Shift+A` or `Ctrl/Cmd+K` (outside text inputs/editors) to add a standalone node.
6. **Invokable Workflows (`invoke_workflow`)**:
   - New Flow node reusing Caviar's durable child-job machinery (`WaitingChildren`, `TriggerKind::SubJob`, `SubJobsPanel`, `SubWorkflowPicker`) with **no DB migration**.
   - References target by `workflow_id` (UUID), always waits for completion, enforces cycle prevention + `engine.max_event_depth`, and outputs `{ output, job_id }` on `ok` (failing / routing to `on_error` if the child fails or is cancelled).
7. **Workflow Folders**:
   - Nested folders (`workflow_folders` table + `workflows.folder_id` in migration `0008`), purely visual organization (`for_each` / `invoke_workflow` continue referencing by `workflow_id`).
   - Deleting a folder atomically moves both its direct workflows **and** its subfolders up to its parent folder (or root), auto-suffixing any colliding sibling subfolder name.
   - Global case-insensitive workflow name uniqueness enforced at the API layer (`409 duplicate_workflow_name`, without a destructive SQL unique index so existing drafts migrate safely); UI auto-suffixes new/duplicated workflow names.
   - File-explorer + breadcrumb UI on `/workflows?folder=<id>` with global search, "Move to folder" modal, HTML5 drag-and-drop onto folder rows and breadcrumbs, and a Folder selector in Studio `WorkflowSettingsModal`.
8. **Reusable Enum Types, Read-Only SQL & Gemini Decision Models**:
   - Migration `0009` extends `custom_types` with `kind: 'struct' | 'enum'` and `enum_values_json` (`[{ value, description }]`), plus `TypeFieldKind::EnumRef` so Structs, JSON Schema, `await_input`, and `gemini_decision` all share reusable Enum types.
   - Adds zero-SQL `finance_list_categories` (`{ categories, names, by_name, count }`), defense-in-depth read-only `sql_query` (`PRAGMA query_only = ON`, single `SELECT`/`WITH` guard, auth table blocklist, `{ rows, values, columns, count, truncated }`), and built-in `get(collection, key)` expression function (`{{get(cats.by_name, classify.choice)}}`).
   - Adds `gemini_decision` node calling Google's **Gemini Decisions API** (`POST /v1beta/decisions`, default `gemini-decision-2`, reusing `nodes.gemini.api_key`):
     - Evaluates 1..1,000 typed questions (`noul`, `choice`, `score`) in one zero-output-token call; `choice` accepts static key/description maps, dynamic upstream lists/maps (`{{cats.names}}`, `{{sql.values}}`), or reusable Enum types (`enum_type_id`).
     - Supports both single-item mode (`input`, with single-question top-level shortcuts) and batch mode (`items` array, 1 call per item with bounded concurrency), plus optional `min_confidence` routing to a `low_confidence` branch.
     - Rich `DecisionQuestionsEditor` in Studio with `StructuredOrRaw` toggle and dynamic variable picker hints.

## SQLite Migration Allocation

| Migration | Task | Purpose |
|---|---|---|
| `0008_workflow_folders.sql` | Task 07 | Add `workflow_folders` table and `workflows.folder_id` column |
| `0009_enum_types.sql` | Task 09 | Add `kind` and `enum_values_json` columns to `custom_types` |

## Task Execution Order & Dependencies

| # | Task File | Depends On | Area | Done |
|---|---|---|---|---|
| 01 | [01-upcoming-payments.md](./01-upcoming-payments.md) | — | Backend `FinanceSummaryDto` upcoming 30-day invoices + Overview UI with inline Pay/Reconcile (#8) | ☑ |
| 02 | [02-apply-provider-rules.md](./02-apply-provider-rules.md) | — | Backend `POST /finance/provider-mappings/apply` + Categories tab Apply Rules modal (#9) | ☑ |
| 03 | [03-easy-rule-creation.md](./03-easy-rule-creation.md) | 02 | Broaden `InvoicesTab` selection + `CreateRulesModal` + `InvoiceFormDrawer` rule checkbox (#10) | ☑ |
| 04 | [04-bulk-invoice-editing.md](./04-bulk-invoice-editing.md) | 03 | Backend atomic bulk update & bulk delete endpoints + `BulkEditInvoicesModal` & Delete Selected (#11) | ☑ |
| 05 | [05-node-select-dialog.md](./05-node-select-dialog.md) | — | Frontend Studio `NodePickerPopover` on output-handle drop & `Shift+A` / `Ctrl+K` shortcut (#12) | ☑ |
| 06 | [06-invokable-workflows.md](./06-invokable-workflows.md) | — | Backend `invoke_workflow` node + single-child engine collection + Studio `SubWorkflowPicker` + docs | ☑ |
| 07 | [07-workflow-folders-backend.md](./07-workflow-folders-backend.md) | — | Migration `0008`, `workflow_folders` CRUD, reparent-on-delete, `PATCH /workflows/{id}/folder`, unique names | ☑ |
| 08 | [08-workflow-folders-ui.md](./08-workflow-folders-ui.md) | 07 | Frontend breadcrumb folder explorer, global search, drag-and-drop move, Studio settings folder picker | ☑ |
| 09 | [09-reusable-enum-types.md](./09-reusable-enum-types.md) | 07 (migration order) | Migration `0009`, standalone Enum types (`kind`, `enum_values`, `EnumRef`) + Types UI & `TypePicker` filter | ☑ |
| 10 | [10-sql-query-and-list-categories-nodes.md](./10-sql-query-and-list-categories-nodes.md) | — | Backend `finance_list_categories` node, read-only `sql_query` node, `get()` expr function + docs | ☑ |
| 11 | [11-gemini-decision-backend.md](./11-gemini-decision-backend.md) | 09 | Backend `gemini_decision` node (`v1beta/decisions`, `noul`/`choice`/`score`, batch `items`, `min_confidence`) | ☑ |
| 12 | [12-gemini-decision-studio-ui.md](./12-gemini-decision-studio-ui.md) | 09, 11 | Frontend `DecisionQuestionsEditor`, Studio variable hints, used-type pinning + docs | ☑ |

## Implementation Notes (deviations from the task files)

*Implementation agents: add a bullet here whenever you adjust a spec detail, add a helper, or discover an edge case during execution so it can be reviewed once v1.5 is complete.*

- **01**: `upcoming_invoices` / `upcoming_invoices_total_cents` carry no `#[serde(default)]`: the server always sends them, and the attribute would make them optional in the generated TypeScript types.
- **03**: in the invoice form the rule is saved in a second step after the invoice. If only the rule fails, the drawer still closes (with the error shown), so retrying cannot create the invoice twice.
- **05**: the palette and the picker share one `groupNodes` search helper, so the palette now also matches category names. The shortcut is ignored while any modal overlay is open (checked through `aria-modal`) instead of listing each modal's state.
- **07**: folder storage lives in its own module (`caviar-storage/src/workflow_folders.rs`). Workflow and folder names are compared in Rust instead of SQL, because SQLite's `lower()` only folds ASCII (`Água` / `água`). On delete, subfolders that can keep their name move first, so a generated `Sub (2)` never takes the name of an existing one.
- **08**: `folderTreeOptions` labels each folder with its full path and has no separate `depth`; the modals' submit callbacks resolve to whether the change was saved, so a failed save (e.g. a duplicate name) keeps the modal open.
- **09**: the kind checks live in `CustomTypeService::get_struct` / `get_enum_options`, which take the setting's name for the error message. The JSON importer can also use `enum_ref` fields, since it shares the list of field kinds. A field's own description replaces the enum's in the JSON Schema; option descriptions are not added to it.
- **10**: the SQL guard and runner live in `caviar-storage/src/readonly.rs` (which already depends on `sqlx`) instead of the node crate. Beyond the spec: a cancelled query never returns a read-only connection to the pool, queries stop after 30 s, the number of `params` must match the placeholders, and single-quoted table names (`FROM 'sessions'`, valid in SQLite) are blocked too. The `replace()` string function is allowed; `REPLACE INTO` is not.
- **11**: checked against Google's Decisions API reference, which differs from the spec in a few details: token counts are `usage.total_input_tokens` / `total_output_tokens` (the spec's names are still accepted), question ids must match `[A-Za-z0-9_-]{1,64}`, and a blocked input may come back as HTTP 200 with `prompt_feedback.block_reason` (a permanent failure). Setting both `input` and `items` is an error. The node's documentation is part of this task, because a test requires every built-in node to have it.
- **12**: the question and answer hints are built in `branchesFor` (next to the other nodes whose output depends on their settings) instead of `typedBranchesFor`. Question ids that are not identifiers (e.g. `is-paid`) get no `answers.<id>.…` hints, since the picker cannot write them as a dot path.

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
