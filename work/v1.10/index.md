# Caviar v1.10 Implementation Plan

This folder contains the self-contained implementation tasks for **v1.10**. Each task file is designed to be handed directly to a lighter implementation agent with exact file paths, component APIs, architectural decisions, and verification steps.

## Workflow & Branch Rules

- **Work directly from `main`** (one commit per task or logical milestone, matching v1.4–v1.9).
- Mark each task checkbox (`☐` → `☑`) in the table below as it completes.
- **Keep Implementation Notes up to date**: If during implementation you intentionally deviate from a task spec (e.g., cleaner helper signature, minor UI polish, extra edge case handled, or test adjustment), record a brief bullet in the **Implementation Notes** section below so everything can be reviewed after all tasks are complete.

## Architectural Decisions Locked In

1. **Date & Datetime Inputs for `await_input` ([#24](https://github.com/Davidblkx/caviar/issues/24))**:
   - **Add `PromptFieldType::Date` (`"date"`) and `PromptFieldType::Datetime` (`"datetime"`)** alongside `Text`, `Number`, `Bool`, and `Select`.
   - **Canonical output formats**:
     - `date` → `"YYYY-MM-DD"` (accepts `YYYY-MM-DD` or RFC 3339 converted to `ctx.timezone`'s calendar date).
     - `datetime` → RFC 3339 in configured `general.timezone` (`ctx.timezone`, whole seconds with offset, e.g. `"2026-12-22T14:30:00+00:00"`), matching `now()` and `is_after_today()` / `is_before_today()`. Accepts naive `YYYY-MM-DDTHH:MM` / `YYYY-MM-DDTHH:MM:SS` (interpreted in `ctx.timezone`) as well as full RFC 3339 strings (converted to `ctx.timezone`).
   - **Default normalization**: When `AwaitInput::run` builds a `WaitUser` prompt, normalize valid `date` / `datetime` default values into `ctx.timezone` so browser `<input type="date">` and `<input type="datetime-local">` pre-fill in the configured timezone and round-trip losslessly.
   - **UI controls**: Render native `<input type="date">` and `<input type="datetime-local">` in both `ActionCard.tsx` and `DebugPanel.tsx` (removing `step="any"` from non-number inputs), and expose `"Date"` and `"Date & time"` in `AwaitInputFieldsEditor.tsx`.

2. **Manual `paid` Status on Invoices ([#25](https://github.com/Davidblkx/caviar/issues/25))**:
   - **Allow `paid` as a manual status everywhere** when an invoice has no linked ledger payments (`paid_cents == 0`): `POST /api/v1/finance/invoices`, `PUT /api/v1/finance/invoices/{id}`, `POST /api/v1/finance/invoices/bulk-update`, `finance_create_invoice`, `finance_update_invoice`, Finance UI (`InvoiceFormDrawer`, `BulkEditInvoicesModal`), and Studio `NodeInspector` status dropdowns. Keep `partially_paid` and `overdue` auto-derived only.
   - **`paid_at` & `recompute_invoice_status` semantics**:
     - Creating or updating an invoice with manual `status: "paid"` sets `paid_at` to `now` (preserving an existing `paid_at` if already set), and changing away from `paid` clears `paid_at`.
     - Editing other fields on a manually-paid invoice keeps `status = "paid"` and `paid_at`, whereas unlinking or deleting the last linked ledger payment (`unlink_reconciliation`, `delete_ledger_row`) still reverts a payment-derived `paid` invoice back to `undefined` and clears `paid_at`.
     - Updating an invoice into `paid` emits `finance.invoice.paid` (capturing previous status before writing).
   - **Reconciliation of manually-paid invoices**: Keep manually-paid invoices (`status === "paid"` and `allocations.length === 0`) reconcilable from the Finance Invoices table via a compact link-payment icon button, defaulting `ConsolidationDrawer` to the `"Match existing ledger entry"` tab when opening an already-paid invoice.

3. **Invoke Workflow & For Each Canvas Visual ([#26](https://github.com/Davidblkx/caviar/issues/26))**:
   - **Scope**: Show the target sub-workflow directly on `CaviarNodeCard` for both `invoke_workflow` and `for_each` nodes, in both Workflow Studio and Job Trace canvases (`TraceCanvas`).
   - **Context plumbing**: Expose `workflowsById?: Map<string, WorkflowSummary>` on `StudioContext` (populated from `useWorkflows()` once loaded in `WorkflowStudioPage` and `TraceCanvas`).
   - **Card rendering & quick-open**: Render a compact sub-workflow strip on `CaviarNodeCard` showing the resolved workflow name (or monospace template `{{...}}`, muted `"No workflow selected"`, or red `"Deleted workflow"`), plus a small clickable open-link icon (`<Link to="/workflows/:id">`) that opens the target workflow in a Studio tab without dragging the node.

## Task Execution Order & Dependencies

All three tasks are independent and can be executed in any order (running them sequentially in numerical order keeps commits clean).

| # | Task File | Depends On | Area | Done |
|---|---|---|---|---|
| 01 | [01-await-input-date-datetime.md](./01-await-input-date-datetime.md) | — | Add `date` and `datetime` field types to `await_input` (backend parsing/coercion in `ctx.timezone`, Studio editor, Action Needed & Debug Panel native pickers, tests & docs) (#24) | ☑ |
| 02 | [02-invoice-manual-paid-status.md](./02-invoice-manual-paid-status.md) | — | Allow manual `paid` invoice status across backend service/storage/nodes, Finance UI drawers/modals/table reconciliation, Studio dropdowns, tests & docs (#25) | ☑ |
| 03 | [03-invoke-workflow-canvas-visual.md](./03-invoke-workflow-canvas-visual.md) | — | Expose `workflowsById` in `StudioContext` (`WorkflowStudioPage` & `TraceCanvas`) and render target workflow badge + quick-open link on `CaviarNodeCard` for `invoke_workflow` and `for_each` (#26) | ☑ |

## Implementation Notes (deviations from the task files)

*Implementation agents: add a bullet here whenever you adjust a spec detail, add a helper, or discover an edge case during execution so it can be reviewed once v1.10 is complete.*

- **01**: The shared form helpers live in a new `web/src/lib/promptFields.ts` (not `format.ts`), with a `promptInputProps(field)` helper giving `type` / `step` to both forms.
- **01**: Naive datetimes also accept fractional seconds (dropped in the output), since browsers may send them.
- **01**: The picker shows whole minutes (`slice(0, 16)` as specified), so submitting a pre-filled `{{now()}}` unchanged drops its seconds; documented in `await_input.md`.
- **02**: `recompute_invoice_status` no longer returns early for cancelled invoices: a manually-paid invoice that is then cancelled would have kept its `paid_at`. The status still stays `cancelled`.
- **02**: Creating an invoice as `paid` emits only `finance.invoice.created` (documented); `finance.invoice.paid` is for updates and payments.
- **02**: Reconciling a manually-paid invoice with only part of its amount makes it `partially_paid` and clears `paid_at`, as linked payments decide the status.
- **02**: Also updated the DTO docs (regenerated `openapi.json` / `schema.d.ts`), the `finance.invoice.paid` event description and `finance_find_invoices.md`.
- **03**: The map is built by a shared `useWorkflowsById()` hook in `api/queries.ts`, used by both `WorkflowStudioPage` and `TraceCanvas`, instead of repeating the `useMemo` in each.
