# Task 07: Android Finance & Packages Tabs

## Dependencies
- [Task 05](./05-android-pairing-and-adaptive-shell.md) (Adaptive shell, `CaviarListDetailScaffold`, `DeepLinkBus`, Room cache).

## Goal
Implement the **Finance** tab (Invoices, Ledger, Budgets with offline Room caching and quick actions to view invoice PDFs and mark/pay invoices) and the **Packages** tab (active/all tracked shipments with offline caching and quick actions to mark delivered and open carrier tracking links), both with full Galaxy Z Fold 7 2-pane adaptive layouts.

---

## Detailed Changes

### 1. Formatting & Shared Financial Utilities (`ui/common/Formatters.kt`)

1. `formatCents(cents: Long, currency: String)`: formats exact integer cents with locale-aware currency symbols (e.g. `€12.50`, `-$45.00`) without floating-point rounding drift.
2. `formatDate(isoDate: String)` & `formatRelativeTimestamp(isoDateTime: String)` helpers.
3. Shared `StatusChip` composable with clear, accessible colors for invoice statuses (`undefined`, `unpaid`, `partially_paid`, `paid`, `overdue`, `cancelled`), ledger kinds (`expense`, `income`, `transfer_out`, `transfer_in`), and package statuses (`ordered`, `shipped`, `in_transit`, `out_for_delivery`, `delivered`, `cancelled`).

### 2. Finance Tab (`ui/finance/`)

Implement `FinanceScreen.kt` + `FinanceViewModel.kt`:
- **Sub-navigation**: Segmented control / tabs at top of the Finance screen: **Invoices**, **Ledger**, **Budgets**, with pull-to-refresh (`SyncRepository.refreshFinance()`) and offline cache banner if disconnected.
- **Invoices sub-view** (uses `CaviarListDetailScaffold` — 2-pane on unfolded Z Fold 7):
  - **List pane**: filter chips (`All`, `Unpaid / Overdue`, `Paid`, `Undefined`), search field (provider/reference), and invoice rows showing provider, reference, due date, formatted amount, category dot/name, and status chip.
  - **Detail pane**:
    - Header with provider, amount, status chip, paid/remaining progress (if `partially_paid`), category & household user labels, invoice date, due date, paid date, reference, and description.
    - Linked ledger allocations list (if any).
    - **Attachments (`file_ids`)**: clickable rows to **View PDF / File** — downloads via `OfflineFileCache` (`GET /api/v1/files/{id}` with Bearer auth) and opens via `FileProvider` intent (or built-in `PdfViewerDialog` shared with Task 08).
    - **Quick Actions** (visible when online and `status != paid && status != cancelled`):
      - **"Mark as paid"** (when `allocations.isEmpty()`): confirmation dialog → sends `PUT /api/v1/finance/invoices/{id}` preserving all existing `InvoiceInput` fields with `status = "paid"`, then refreshes Finance cache.
      - **"Pay from account…"** (opens modal bottom sheet): select account (from cached `accounts`), payment kind (`Expense` default or `Transfer out`), optional date/amount/description → calls `POST /api/v1/finance/invoices/{id}/pay`, then refreshes Finance cache.
- **Ledger sub-view** (uses `CaviarListDetailScaffold`):
  - **List pane**: filter chips (`All`, `Expenses`, `Income`, `Transfers`), search (merchant/description), rows showing date, merchant/description, category, account name, kind chip, and signed amount (`-€12.50` / `+€500.00` / transfer styling).
  - **Detail pane**: full ledger row metadata (amount, allocated amount, kind, date, merchant, description, account, category, user, excluded-from-budget badge, fingerprint).
- **Budgets sub-view**:
  - Adaptive grid (1 column on cover screen, 2 columns on unfolded Z Fold 7) of budget cards from `GET /api/v1/finance/budgets/status`:
    - Budget name, frequency (`Daily` / `Weekly` / `Monthly` / `Yearly`), period dates, linear progress bar (color-coded green / amber ≥ 80% / red > 100%), spent / limit / remaining amounts, and percentage used.
- **Deep-link handling**: `DeepLinkTarget.Invoice(id)` switches Finance to the **Invoices** sub-view and selects that invoice in the detail pane.

### 3. Packages Tab (`ui/packages/`)

Implement `PackagesScreen.kt` + `PackagesViewModel.kt` using `CaviarListDetailScaffold`:
- **List pane**:
  - Filter chips: **Active** (default: `ordered`, `shipped`, `in_transit`, `out_for_delivery`) and **All**, plus search bar (description, provider, tracking ID) and pull-to-refresh (`SyncRepository.refreshPackages()`).
  - Package rows showing description, carrier/provider, status chip, expected delivery date (or delivered date), and tracking ID snippet.
- **Detail pane**:
  - Full details: description, provider, status chip, tracking ID (with one-tap **Copy** button), expected delivery / delivered timestamp, notes, linked invoice button (navigates via `DeepLinkTarget.Invoice(invoiceId)` if present).
  - **Quick Actions**:
    - **"Open tracking link"** (when `url != null`): launches browser `Intent(ACTION_VIEW, Uri.parse(url))`.
    - **"Mark delivered"** (when online and `status` is active): confirmation dialog → calls `POST /api/v1/packages/{id}/status` with `{"status": "delivered"}`, refreshes Room cache, and shows snackbar confirmation.
- **Deep-link handling**: `DeepLinkTarget.Package(id)` ensures the package is visible (switching filter to **All** if it is already delivered/cancelled) and selects it in the detail pane.

### 4. Unit Tests (`android/app/src/test/`)
1. `FormattersTest.kt`: tests `formatCents` across positive/zero/negative cents and currencies (`EUR`, `USD`, `GBP`).
2. `FinanceViewModelTest.kt`: verifies invoice filtering, `InvoiceInput` payload preservation when marking an invoice manually paid, and `PayInvoiceRequest` construction.
3. `PackagesViewModelTest.kt`: verifies active vs all filtering and `markDelivered` state update & error handling.

---

## Verification

```bash
(cd android && ./gradlew testDebugUnitTest lintDebug assembleDebug)
```
