# Caviar v1.11 Implementation Plan

This folder contains the self-contained implementation tasks for **v1.11**. See [`docs/development-workflow.md`](../../docs/development-workflow.md) for the workflow rules (branching, commits, checkboxes, Implementation Notes, and when to stop).

## Architectural Decisions Locked In

### Studio, Expressions & Workflow UX

1. **Duplicate Invoice Lookup Filters ([#27](https://github.com/Davidblkx/caviar/issues/27))**:
   - Extend `InvoiceQuery`, SQLite `list_invoices`, `GET /api/v1/finance/invoices`, and `finance_find_invoices` only (workflows check `ok` vs `empty` before creating; no duplicate guard on `finance_create_invoice`).
   - `reference`: case-insensitive exact match (trimmed on both query and stored column); `provider` keeps its case-insensitive substring match.
   - Expose `invoice_date` (exact shorthand) plus `invoice_date_after` and `invoice_date_before` (mirroring `due_after`/`due_before`, mapping to `InvoiceQuery.from`/`to`). Reject combining `invoice_date` with `invoice_date_after`/`invoice_date_before`.
   - Keep current status behavior (all statuses included unless `status` is passed).

2. **`concat(...)` Expression Function ([#28](https://github.com/Davidblkx/caviar/issues/28))**:
   - Variadic `concat(a, b, ...)` function only (no `+` operator); arity `(1, usize::MAX)` with `"at least 1 argument(s)"` parse error formatting.
   - Renders every argument via `crate::interpolate::render` (numbers/bools as text, `null` as empty `""`, arrays/maps as JSON), matching mixed `{{ ... }}` templates.

3. **Path Aggregator — `merge` Node & `transform.base` ([#29](https://github.com/Davidblkx/caviar/issues/29))**:
   - Add **both** a dedicated `merge` flow node (`NodeCategory::Flow`) and an optional `base` pass-through input on `transform` (making `fields` optional when `base` is provided).
   - Explicit expressions (no magic `$.parsed` unwrapping): e.g. `{{$parsed ?? $}}`. `merge` defaults to `{{$}}` when `value` is omitted/blank.
   - Keep all keys from `base` with `fields` overrides applied on top; allow non-map pass-through (arrays/scalars) when no `fields` overrides are set. Fail clearly if non-empty `fields` are combined with a non-map `base`. Both nodes support `output_type_id` in Studio.

4. **Responsive Job Run View for Z Fold 7 ([#30](https://github.com/Davidblkx/caviar/issues/30))**:
   - Below `1280px`: replace fixed `h-[420px]` canvas with a balanced default split (canvas ~40% capped `160px–360px`, details panel `flex-1`) plus **Expand / Restore / Collapse** toggle buttons in the details panel tab bar.
   - Compact collapsible header below `1280px`: single-row title + status + duration + compact actions, with secondary metadata (`job`, `corr`, `started`, `workflow`, sub-job badge) behind a toggle (unchanged on `>= 1280px`).
   - Auto-restore to split view when tapping a node on `TraceCanvas` or clicking a tab while collapsed.

5. **Expression Editor LLM Assistant ([#31](https://github.com/Davidblkx/caviar/issues/31))**:
   - Reuse configured Gemini (`nodes.gemini.api_key`) and OpenRouter (`nodes.openrouter.api_key`) keys, and add a new `studio.assistant.models` setting (`Studio` section, one `gemini/<model>` or `openrouter/<model>` per line) rendered as a multi-line textarea in Settings.
   - Model dropdown defaults to Gemini (`nodes.gemini.default_model`), falling back to OpenRouter when Gemini is not configured.
   - 3rd **"AI"** tab inside `ExpressionEditorModal`'s `InsertPanel` with multi-turn chat, syntax-valid badge, explanation, and **Replace editor** / **Insert** buttons.
   - Context includes unsaved workflow graph, active node/field/mode, current draft, available variables (including live debug previews), and embedded `docs/templates-and-expressions.md` + `Func::catalog()`, with all secrets redacted server-side via `run_export::redact_secrets`.
   - Server validates generated output with Caviar's real parser and auto-retries once with the syntax error if invalid.

### Finance: Transfers, Credit Cards & Past-Period Budgets

6. **Transfer Kinds in the Ledger**:
   - Add `transfer_out` and `transfer_in` to `LedgerKind` via a table-rebuild SQLite migration (`0013_ledger_transfer_kinds.sql`) preserving `invoice_ledger_links`.
   - Amounts stay positive; transfers count in neither budgets nor Overview Income / Expenses / Net nor LedgerTab footer totals.
   - `finance_find_ledger_rows.total_cents`: sums all returned rows when `kind` is filtered (e.g. `kind: "transfer_out"`), and excludes transfer rows when `kind` is omitted (unfiltered).
   - Remove `"transfers"` from the `"Exclude from budgets"` hint in `LedgerFormDrawer`.
   - Refunds stay `income` (no budget netting in v1.11).

7. **Pay & Match Invoices with `transfer_out` + Category Auto-Fill on Match**:
   - Allow `transfer_out` alongside `expense` in `reconcile`, `update_ledger_row` (for allocated rows), and `pay_invoice` (optional `kind: "expense" | "transfer_out"`, default `"expense"`, exposed on `POST /api/v1/finance/invoices/{id}/pay`, `finance_consolidate_invoice`, and a 2-button toggle in `ConsolidationDrawer`'s Pay tab).
   - Include `transfer_out` rows in `ConsolidationDrawer`'s Match tab.
   - When matching an invoice to a ledger row with `category_id: None`, copy the invoice's category when all matched invoices with a category agree on one category; leave `None` if matched invoices have conflicting categories; always preserve an existing category on the ledger row.

8. **Bulk Edit & Bulk Delete Ledger Rows**:
   - Mirror Invoices bulk editing with `POST /api/v1/finance/ledger/bulk-update` (`kind`, `category_id`, `user_id`, `account_id`, `credit_card_id`, `excluded_from_budget`) and `POST /api/v1/finance/ledger/bulk-delete` (atomic, re-derives affected invoices on delete, guards allocated rows from switching to `income` / `transfer_in`), plus `LedgerTab` checkboxes, action bar, and `BulkEditLedgerModal`.

9. **Budgets for Past / Selected Month in Overview**:
   - In `FinanceService::summary(month, owner)`: when `month` is not the current month, evaluate Monthly budgets for `month` and Yearly budgets for `month`'s year, and hide Daily/Weekly budgets (showing a subtle caption in `FinanceOverviewTab`). Keep `GET /api/v1/finance/budgets/status` and `finance_budget_status` current-period only.

10. **Card Statement Monthly PDF Import Guide & Updated Bank CSV Workflow**:
    - Card statements are monthly PDFs (`pdf_reader` + `gemini`), so add a dedicated monthly PDF import guide + starter workflow in `docs/workflows/README.md`, plus upgrade the Bank CSV example to derive `kind` (`expense`/`income`/transfer) and avoid fragile row-index fingerprints, verified by `starter_workflows_doc`.

## Task Execution Order & Dependencies

Tasks **01–04**, **07**, and **10** have no dependencies. Follow the `Depends On` column for the rest.

| # | Task File | Depends On | Issue | Area | Done |
|---|---|---|---|---|---|
| 01 | [01-find-invoices-dedup-filters.md](./01-find-invoices-dedup-filters.md) | — | [#27](https://github.com/Davidblkx/caviar/issues/27) | Add `reference` and `invoice_date` / `_after` / `_before` filters to `InvoiceQuery`, SQLite `list_invoices`, OpenAPI, and `finance_find_invoices` | ☑ |
| 02 | [02-expr-concat-function.md](./02-expr-concat-function.md) | — | [#28](https://github.com/Davidblkx/caviar/issues/28) | Add variadic `concat(a, b, ...)` built-in function to Caviar expression language, catalog, tests, and docs | ☑ |
| 03 | [03-merge-node-and-transform-base.md](./03-merge-node-and-transform-base.md) | — | [#29](https://github.com/Davidblkx/caviar/issues/29) | Add `merge` flow node and optional `base` pass-through (with optional `fields` overrides) on `transform`, debug preview, validation, Studio editors, tests, and docs | ☑ |
| 04 | [04-job-detail-responsive-panel.md](./04-job-detail-responsive-panel.md) | — | [#30](https://github.com/Davidblkx/caviar/issues/30) | Compact collapsible header and balanced split + Expand / Restore / Collapse bottom panel on `JobDetailPage` below `1280px` | ☑ |
| 05 | [05-expression-assist-backend.md](./05-expression-assist-backend.md) | 02 | [#31](https://github.com/Davidblkx/caviar/issues/31) | Add `studio.assistant.models` config, `/api/v1/expressions/assist/models`, and `/api/v1/expressions/assist` (Gemini + OpenRouter, secret redaction, validation + 1-shot self-repair, OpenAPI, mock-server tests) | ☑ |
| 06 | [06-expression-assist-frontend.md](./06-expression-assist-frontend.md) | 05 | [#31](https://github.com/Davidblkx/caviar/issues/31) | Multi-line model list editor in Settings and **AI** tab in `ExpressionEditorModal` (model picker, multi-turn chat, syntax badge, Replace / Insert actions, docs) | ☑ |
| 07 | [07-ledger-transfer-kinds.md](./07-ledger-transfer-kinds.md) | — | — | Migration `0013_ledger_transfer_kinds.sql`, `transfer_out` & `transfer_in` kinds across protocol, storage, nodes (`find_ledger_rows` `total_cents` rule), Ledger UI, tests, and docs | ☑ |
| 08 | [08-pay-invoices-with-transfer-and-category-autofill.md](./08-pay-invoices-with-transfer-and-category-autofill.md) | 07 | — | Allow `transfer_out` in `reconcile`, `update_ledger_row`, `pay_invoice`, `finance_consolidate_invoice`, and `ConsolidationDrawer` (Pay toggle + Match list), plus category auto-fill on match | ☑ |
| 09 | [09-bulk-edit-ledger-rows.md](./09-bulk-edit-ledger-rows.md) | 07, 08 | — | Bulk update (`kind`, `category`, `user`, `account`, `card`, `excluded_from_budget`) and bulk delete ledger rows API, OpenAPI, `LedgerTab` checkboxes/actions, and `BulkEditLedgerModal` | ☑ |
| 10 | [10-past-period-budgets.md](./10-past-period-budgets.md) | — | — | Evaluate Monthly and Yearly budgets for selected `month` in Finance Overview (hiding Daily/Weekly on non-current months), Overview UI caption, and tests | ☑ |
| 11 | [11-card-statement-import-guide.md](./11-card-statement-import-guide.md) | 07, 08 | — | Upgrade Bank CSV example (sign/transfer kind + stable fingerprints) and add Monthly Card PDF Statement Import guide + starter workflow in `docs/workflows/README.md` | ☑ |

## Implementation Notes (deviations from the task files)

*Implementation agents: add a bullet here whenever you adjust a spec detail, add a helper, or discover an edge case during execution so it can be reviewed once v1.11 is complete.*

- **Task 02**: `crates/caviar-server/tests/catalog_api_test.rs` also hard-codes the number of functions; updated to 28.
- **Task 03**: instead of an `eval_transform_val` helper in `flow.rs` mirrored by the debug preview, the whole `transform` input is evaluated by one shared `caviar_core::transform::ResolvedTransform`, used by both `Transform::run` and `preview_transform_input`. As a result the preview now also accepts `null` / `"true"` / `"false"` for `eval_expressions`, as the node already did.
- **Task 04**: `TraceCanvas` never refitted on resize (its nodes had no measured size, so React Flow did not consider them initialized). It now keeps the measured sizes, which centers the graph again when the panel is collapsed or restored. The expanded state keeps the canvas mounted at `h-0`.
- **Task 05**:
  - `docs/` was in `.dockerignore` and not copied by `deploy/Dockerfile`, so embedding `docs/templates-and-expressions.md` would have broken the release image. Only that file is now let through and copied.
  - `POST /expressions/assist` uses `RequireFull` (there is no `RequireWrite`).
  - Redaction also covers the current draft, the chat messages and the field description. A live variable is redacted when its reference goes through a secret-looking key (`fetch.body.api_key`), because its preview alone does not look like a secret.
  - `run_export` redacts `"api_key": "..."` pairs inside JSON that is cut off or part of a longer text. Run exports get this too.
  - Provider failures are 422 (`assistant_rejected`, e.g. an invalid key) or 502 (`assistant_unavailable`). A reply that is not the expected JSON object is a 502, not a repair.
- **Task 06**: the AI tab stays mounted once opened, so switching tabs keeps the conversation. Failed prompts are left out of the history sent to the model and go back into the input. The Settings link opens in a new tab, so unsaved edits are not lost. A proposal that contains `[REDACTED]` warns that the secret must be put back.
- **Task 08**: invalid payment kinds return 422, as every other invalid finance input does, not 400.
- **Task 09**: both routes use `RequireFull` (there is no `RequireWrite`), and an empty request returns 422, not 400. `OptIn` moved to `finance/common.tsx`, as both bulk editors use it.
- **Task 11**:
  - The previous bank CSV example passed a signed amount, which `finance_create_ledger_row` rejects, so exports with negative expenses failed. It now passes a positive amount.
  - `starter_workflows_doc` also runs both importers (3a + 3b, 5a + 5b) through the engine with synthetic files, including a second import.
  - The card fingerprint also contains the `kind`, so a purchase and its refund on the same day stay apart.
