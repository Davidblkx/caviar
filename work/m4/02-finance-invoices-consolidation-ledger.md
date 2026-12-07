# M4.2 — Invoices, Consolidation Drawer, File Preview & Ledger UI

## Goal
Build the **Invoices** tab (with create/edit, attached PDF/file upload & preview, and the Pay / Reconcile 1:1, N:1, 1:N consolidation drawer) and the **Ledger** tab (filterable transaction table, create/edit, `excluded_from_budget` toggle, and quick-run shortcut to trigger a Bank CSV import workflow).

## Prerequisites
- M4.1, M3.2 (reuses `ManualRunModal` for running a Bank CSV import workflow!)

## Files to Create / Modify
- **Modify**: `web/src/pages/FinancePage.tsx` (wire `InvoicesTab` and `LedgerTab`)
- **Create**:
  - `web/src/features/finance/InvoicesTab.tsx`
  - `web/src/features/finance/InvoiceFormDrawer.tsx` (create/edit + attach files via `POST /api/v1/files`)
  - `web/src/features/finance/ConsolidationDrawer.tsx` (Pay & Create Ledger Row OR Reconcile 1..N Invoices ↔ Existing Ledger Row + unlink existing allocations)
  - `web/src/features/finance/LedgerTab.tsx`
  - `web/src/features/finance/LedgerFormDrawer.tsx`

## Detailed Specification

1. **Invoices Tab (`InvoicesTab.tsx` + `InvoiceFormDrawer.tsx`)**:
   - Filters: Status pills (`All`, `Unpaid`, `Partially Paid`, `Overdue`, `Paid`, `Cancelled`), Category filter, Provider search, inherits Finance User filter.
   - Table columns: Provider (+ reference/description subtitle), Category pill, User (`Shared` or name), Invoice Date, Due Date (highlighted red if overdue), Amount & Paid progress (`MoneyText`), Status badge, Attachment count icon, Actions.
   - Multi-select checkboxes on unpaid/partially-paid invoices enabling a bulk **"Reconcile Selected"** button (supports N:1 consolidation against one bank debit in a single click!).
   - Row actions: **Pay / Reconcile** (opens `ConsolidationDrawer`), **View Files** (opens PDF/image preview modal or new tab via `/api/v1/files/{id}`), **Edit**, **Delete**.
   - `InvoiceFormDrawer`:
     - Fields: `provider`, `reference`, `description`, `amount` (decimal → `amount_cents`), `invoice_date`, `due_date`, `status`, `category_id` (shows helper note *"Leave blank to auto-assign via Provider Mappings"*), `user_id`, and file uploader (`POST /api/v1/files` → attaches `file_ids`).

2. **Consolidation Drawer (`ConsolidationDrawer.tsx`)**:
   - Two clear tabs inside the drawer:
     - **Tab 1 — Pay & Create Ledger Entry** (single invoice):
       - Choose `account_id`, optional `credit_card_id`, payment `date`, `amount` (defaults to remaining unpaid cents — allows partial payment!), optional `description`.
       - Submits `POST /api/v1/finance/invoices/{id}/pay`.
     - **Tab 2 — Match Existing Ledger Entry** (supports 1:1, N:1, 1:N):
       - Lists the selected invoice(s) with editable `allocated_cents` per invoice (defaulting to each invoice's remaining amount).
       - Searchable picker of unallocated/partially-allocated `expense` `LedgerRow`s showing each row's date, description, total, and remaining unallocated amount.
       - Live validation showing sum of allocations vs selected ledger row's remaining capacity.
       - Submits `POST /api/v1/finance/invoices/reconcile`.
   - Also lists any existing linked ledger rows on an invoice with an **Unlink** button (`DELETE /api/v1/finance/reconciliations/{invoice_id}/{ledger_row_id}`).

3. **Ledger Tab (`LedgerTab.tsx` + `LedgerFormDrawer.tsx`)**:
   - Filters: Date range (`date_from` / `date_to`), Account, Credit Card, Category, Kind (`All` / `Expense` / `Income`), Search (`description` / `merchant`), inherits User filter.
   - Header actions:
     - **+ Add Entry** (opens `LedgerFormDrawer`: `kind`, `amount`, `date`, `account_id`, optional `credit_card_id`, `description`, `merchant`, `category_id` with auto-map hint, `user_id`, `excluded_from_budget` checkbox, `notes`).
     - **Import CSV via Workflow**: dropdown/button letting user pick an active workflow (remembered in `localStorage` `caviar.finance.csv_workflow_id`) and immediately open `ManualRunModal` to upload a bank CSV file!
   - Table columns: Date, Description / Merchant, Account (+ Card badge if any), Category, User, Kind + Amount (`MoneyText`, green income / default expense), Linked Invoices indicator, Budget-Excluded pill, Edit / Delete.
   - Footer totals bar showing filtered sum of Income, Expense, and Net.

## Verification
```bash
cd web
npm run lint
npm run typecheck
npm run build
```
Once green, check off **M4.2** in `work/index.md`.
