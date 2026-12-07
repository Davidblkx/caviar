# M2.1 — Personal Finance Domain, Provider Auto-Mapping, Consolidation & API

## Goal
Implement the complete Personal Finance persistence layer, domain service (with exact `i64` cents, `provider_category_mappings` auto-resolution, budget period math, 1:1 / N:1 / 1:N `invoice_ledger_links` consolidation, and transactional `finance.*` events), and `/api/v1/finance/*` REST endpoints.

## Prerequisites
- M1.6

## Files to Create / Modify
- **Modify**: `crates/caviar-protocol/src/lib.rs`, `crates/caviar-storage/src/lib.rs`, `crates/caviar-core/src/lib.rs`, `crates/caviar-server/src/lib.rs`
- **Create**:
  - `crates/caviar-protocol/src/finance.rs`
  - `crates/caviar-storage/src/finance.rs`
  - `crates/caviar-core/src/finance.rs`
  - `crates/caviar-server/src/finance_api.rs`
  - `crates/caviar-server/tests/finance_api_test.rs`

## Detailed Specification

1. **Entities & DTOs (`crates/caviar-protocol/src/finance.rs`)**:
   - `FinanceUserDto` (`id`, `name`, `created_at`, `updated_at`)
   - `CategoryDto` (`id`, `name`, `color?`, `icon?`, `created_at`)
   - `ProviderMappingDto` (`id`, `provider_pattern`, `match_mode: Exact | Contains`, `category_id`, `category_name?`, `created_at`, `updated_at`)
   - `AccountDto` (`id`, `name`, `user_id?`, `bank`, `currency`, `iban?`, `bic?`, `swift?`, `account_number?`, `last_sync?`, `created_at`, `updated_at`)
   - `CreditCardDto` (`id`, `name`, `user_id?`, `account_id?`, `provider`, `last4?`, `valid_until?`, `physical`, `created_at`, `updated_at`)
   - `BudgetDto` (`id`, `name`, `amount_cents: i64`, `currency`, `frequency: Daily | Weekly | Monthly | Yearly`, `user_id?`, `category_ids: Vec<Uuid>`, `created_at`, `updated_at`)
   - `BudgetStatusDto` (`budget: BudgetDto`, `period_start`, `period_end`, `spent_cents: i64`, `remaining_cents: i64`, `percent_used: f64`)
   - `InvoiceDto` (`id`, `provider`, `reference?`, `description?`, `amount_cents: i64`, `paid_cents: i64`, `currency`, `invoice_date`, `due_date`, `paid_at?`, `status: Unpaid | PartiallyPaid | Paid | Overdue | Cancelled`, `category_id?`, `user_id?`, `file_ids: Vec<Uuid>`, `created_at`, `updated_at`)
   - `LedgerRowDto` (`id`, `kind: Expense | Income`, `amount_cents: i64`, `allocated_cents: i64`, `currency`, `date`, `description`, `merchant?`, `notes?`, `account_id`, `credit_card_id?`, `category_id?`, `user_id?`, `external_fingerprint?`, `excluded_from_budget: bool`, `linked_invoice_ids: Vec<Uuid>`, `created_at`, `updated_at`)
   - `FinanceSummaryDto`: monthly totals (`income_cents`, `expense_cents`, `net_cents`), `unpaid_invoices_count`, `unpaid_invoices_total_cents`, `overdue_invoices_count`, `budgets: Vec<BudgetStatusDto>`.
   - All money fields MUST be `i64` (`amount_cents >= 0`).

2. **Provider → Category Auto-Mapping (`FinanceService::lookup_provider_category`)**:
   - Normalizes input text via `text.trim().to_lowercase()`.
   - Lookup precedence:
     1. Exact match (`match_mode = 'exact'` AND `provider_pattern == normalized`).
     2. Longest `contains` match (`match_mode = 'contains'` AND `normalized.contains(provider_pattern)` ordered by `LENGTH(provider_pattern) DESC`).
   - Automatically invoked inside `create_invoice` (when `category_id.is_none()`, using `provider`) and `create_ledger_row` (when `category_id.is_none()`, checking `merchant` first, then `description`).
   - Creating/updating a mapping normalizes `provider_pattern` (`trim().to_lowercase()`) and rejects empty patterns.

3. **Invoice Consolidation Logic (`FinanceService`)**:
   - `pay_invoice(invoice_id, req: PayInvoiceRequest)`:
     - In ONE SQLite transaction: creates a `LedgerRow` (`kind = Expense`, `amount_cents = req.amount_cents.unwrap_or(remaining)`, `account_id`, `credit_card_id?`, `date`, `category_id = invoice.category_id`, `user_id = invoice.user_id`), inserts `invoice_ledger_links(invoice_id, ledger_row_id, allocated_cents)`, recomputes invoice status (`Paid` if total allocated >= `invoice.amount_cents`, else `PartiallyPaid`), sets `paid_at` when `Paid`, emits `finance.ledger.created` and `finance.invoice.paid` (or `updated`).
   - `reconcile(req: ReconcileRequest { links: Vec<{ invoice_id, ledger_row_id, allocated_cents }> })`:
     - Validates each `allocated_cents > 0`, ensures `SUM(allocated_cents)` for a `ledger_row_id` does not exceed `ledger_row.amount_cents` (preventing over-allocation!).
     - Supports **1:1**, **N:1** (multiple invoices linked to 1 bank ledger row), and **1:N** (multiple ledger rows partially paying 1 invoice).
     - Recomputes affected invoices' status (`Unpaid` / `PartiallyPaid` / `Paid`) and emits `finance.invoice.paid` / `finance.invoice.updated` inside the transaction.
   - `unlink_reconciliation(invoice_id, ledger_row_id)`: deletes link and recalculates invoice status (`Unpaid` or `PartiallyPaid`).

4. **Budget Status Calculation**:
   - Period bounds (UTC or configured timezone):
     - `Daily`: current calendar day
     - `Weekly`: current ISO week (Mon 00:00 → Sun 23:59:59)
     - `Monthly`: 1st of month → end of month
     - `Yearly`: Jan 1 → Dec 31
   - Sums `ledger_rows.amount_cents` where `kind = 'expense'` AND `excluded_from_budget = 0` AND `date` in `[period_start, period_end]` AND (`budget.category_ids` is empty OR `category_id IN budget.category_ids`) AND (`budget.user_id IS NULL` OR `ledger_row.user_id = budget.user_id`).

5. **Transactional Domain Events & SSE**:
   - Every Finance mutation takes `emit_events: bool` (REST API always `true`; workflow nodes default `true` with opt-out) and dispatches `finance.invoice.*`, `finance.ledger.*`, `finance.budget.*` via `EventDispatcher::dispatch_in_tx` inside the same SQLite transaction, then broadcasts `SseEvent::DomainChanged { domain: "finance" }`.

6. **REST Routes (`crates/caviar-server/src/finance_api.rs`)**:
   - `GET/POST /api/v1/finance/users`, `PUT/DELETE /api/v1/finance/users/{id}`
   - `GET/POST /api/v1/finance/categories`, `PUT/DELETE /api/v1/finance/categories/{id}`
   - `GET/POST /api/v1/finance/provider-mappings`, `PUT/DELETE /api/v1/finance/provider-mappings/{id}`
   - `GET/POST /api/v1/finance/accounts`, `PUT/DELETE /api/v1/finance/accounts/{id}`
   - `GET/POST /api/v1/finance/credit-cards`, `PUT/DELETE /api/v1/finance/credit-cards/{id}`
   - `GET/POST /api/v1/finance/budgets`, `PUT/DELETE /api/v1/finance/budgets/{id}`
   - `GET/POST /api/v1/finance/invoices`, `GET/PUT/DELETE /api/v1/finance/invoices/{id}`
   - `POST /api/v1/finance/invoices/{id}/pay`
   - `POST /api/v1/finance/invoices/reconcile`
   - `DELETE /api/v1/finance/reconciliations/{invoice_id}/{ledger_row_id}`
   - `GET/POST /api/v1/finance/ledger`, `GET/PUT/DELETE /api/v1/finance/ledger/{id}`
   - `GET /api/v1/finance/summary`
   - Auth: `RequireRead` for `GET`, `RequireFull` for `POST`/`PUT`/`DELETE`.

## Edge Cases & Gotchas
- Ledger creation with duplicate `(account_id, external_fingerprint)` should return a clean, distinguishable conflict (`409 Conflict` in REST, or `CreateLedgerOutcome::Duplicate(existing)` in `FinanceService` so workflow nodes can branch to `"duplicate"` cleanly!).
- When querying invoices, dynamically treat `status = 'unpaid'` with `due_date < now` as overdue in summary/UI (or provide an optional `mark_overdue` check) without breaking manually `cancelled`/`paid` invoices.

## Tests Required
- `finance_api_test.rs`:
  1. CRUD for users, categories, accounts, credit cards, budgets, invoices, ledger rows.
  2. Provider mapping auto-resolution: exact match wins over contains; longest contains wins; creating invoice/ledger with `category_id: None` auto-assigns mapped category; explicit `category_id` is never overwritten.
  3. Consolidation: 1:1 pay creates ledger row & marks invoice `paid`; N:1 reconciles 2 EV invoices against 1 bank debit; 1:N partial payment marks `partially_paid` then `paid` on second installment; unlink reverts status; over-allocating a ledger row is rejected (`422`).
  4. Budget calculation respects `excluded_from_budget = true`, `kind = 'income'` exclusion, category filter, and nullable `user_id` (shared vs personal).
  5. Duplicate `external_fingerprint` on same account returns `409` without duplicating.
  6. Creating an invoice dispatches `finance.invoice.created` to a subscribed active workflow!

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M2.1** in `work/index.md`.
