# Task 03: Invoice Status Lifecycle (`undefined` Default, Manual `Not Paid`)

## Dependencies
None.

## Goal
Update the finance invoice status lifecycle so that:
1. Newly created invoices default to status **`undefined`** (displayed as `"Undefined"`).
2. Linking an invoice to a ledger statement marks it **`paid`** (or **`partially_paid`** if partially allocated), as today.
3. Unlinking ledger allocations back to `0` paid reverts the invoice to **`undefined`**.
4. **`unpaid`** (displayed in UI as **`"Not Paid"`**) is **only set manually** by the user (or explicitly via `finance_update_invoice`).
5. **`overdue`** read-time derivation applies **only** to `unpaid` invoices whose `due_date < today` — **not** to `undefined` invoices.
6. Existing `'unpaid'` rows in SQLite remain `'unpaid'` (no destructive migration of existing user data).

---

## Part 1: SQLite Migration (`0005_invoice_undefined_status.sql`)

Create `crates/caviar-storage/migrations/0005_invoice_undefined_status.sql`.

SQLite does not support `ALTER TABLE ... DROP/ADD CONSTRAINT`, so rebuild `invoices` cleanly to update the `CHECK` constraint:
- Inspect `crates/caviar-storage/migrations/0001_initial_schema.sql:192-215` to match every column, type, default, foreign key, and index on `invoices` **exactly** (including any tables referencing `invoices(id)` such as `invoice_ledger_links` and `invoice_files`).
- Wrap the table rebuild with `PRAGMA foreign_keys = OFF;` before the swap and `PRAGMA foreign_keys = ON;` after (note: sqlx runs migrations inside a transaction where `PRAGMA foreign_keys = OFF` is a no-op unless handled carefully — verify how sqlx executes `0004_debug_jobs.sql`! Check `crates/caviar-storage/migrations/0004_debug_jobs.sql` first to follow the exact pattern already used in this repo!).
- Update the CHECK constraint to:
  ```sql
  CHECK (status IN ('undefined', 'unpaid', 'partially_paid', 'paid', 'overdue', 'cancelled'))
  ```
- Recreate `idx_invoices_status_due_date` and any other indexes from `0001_initial_schema.sql`.

---

## Part 2: Protocol DTOs (`crates/caviar-protocol/src/finance.rs`)

1. Add `Undefined` variant to `InvoiceStatus`:
   ```rust
   pub enum InvoiceStatus {
       Undefined,      // "undefined"
       Unpaid,         // "unpaid"
       PartiallyPaid,  // "partially_paid"
       Paid,           // "paid"
       Overdue,        // "overdue"
       Cancelled,      // "cancelled"
   }
   ```
   Ensure `FromStr`, `Display`, `as_str`, and serde rename (`snake_case`) support `"undefined"`.
2. Update `InvoiceInput`:
   - Add `#[serde(default)] pub status: Option<InvoiceStatus>` (allowed manual values: `Undefined`, `Unpaid`, `Cancelled`).
   - Keep `#[serde(default)] pub cancelled: bool` for backwards compatibility if helpful, OR replace it cleanly if all callers are updated in this same PR (check `InvoiceFormDrawer.tsx`, `finance_create_invoice`, `finance_update_invoice`, and all tests). Prefer clean `status: Option<InvoiceStatus>` (where `None` on create defaults to `Undefined`, and `None` on update preserves existing manual status; `Some(Paid | PartiallyPaid | Overdue)` returns `DomainError::Invalid`).

---

## Part 3: Storage & Domain Logic

### `crates/caviar-storage/src/finance.rs`
1. **`insert_invoice`** (lines 749–785):
   - Default status to `"undefined"` when `input.status` is `None`.
   - If `input.status` is `Some(s)` (validated as `Undefined | Unpaid | Cancelled`), store `s.as_str()`.
2. **`update_invoice`** (lines 789–823):
   - When `input.status` is `Some(target)`:
     - Reject setting `Cancelled` or `Undefined` or `Unpaid` if `paid_cents > 0` (cannot override a paid/partially-paid invoice manually without unlinking first).
     - Otherwise update `status` to `target.as_str()`.
3. **`recompute_invoice_status`** (lines 829–875):
   - If stored status is `Cancelled`, return early (unchanged).
   - Sum `allocated_cents` from `invoice_ledger_links`:
     - `paid > 0 && paid >= amount` → `InvoiceStatus::Paid` (set `paid_at` if `None`).
     - `paid > 0` → `InvoiceStatus::PartiallyPaid` (clear `paid_at`).
     - `paid == 0` →
       - If this was triggered by **unlinking / ledger deletion** (i.e. previous status was `Paid` or `PartiallyPaid`), revert to **`InvoiceStatus::Undefined`** (clear `paid_at`).
       - If the invoice had `paid == 0` already and its stored status is `Unpaid` (manually set by user), preserve `Unpaid` when non-status fields (like description/provider) are edited!
       - If stored status is `Undefined`, keep `Undefined`.
4. **Read-time `overdue` derivation** (`invoice`, lines 648–653):
   - Keep `status == InvoiceStatus::Unpaid && due_date < today` → `InvoiceStatus::Overdue`.
   - Do **not** derive `Overdue` for `InvoiceStatus::Undefined`.
5. **`list_invoices`** (lines 687–697):
   - `Some(InvoiceStatus::Undefined)` → `i.status = 'undefined'`
   - `Some(InvoiceStatus::Unpaid)` → `i.status = 'unpaid' AND i.due_date >= ?1`
   - `Some(InvoiceStatus::Overdue)` → `i.status IN ('unpaid', 'overdue') AND i.due_date < ?1`
6. **`open_invoice_stats`** (lines 1109–1134):
   - Open/unreconciled invoices count & total should include `'undefined'` (or clarify: `WHERE i.status IN ('undefined', 'unpaid', 'partially_paid', 'overdue')`), while `overdue_invoices_count` remains strictly `i.status IN ('unpaid', 'overdue') AND i.due_date < ?1`.

### `crates/caviar-core/src/finance.rs`
- Validate `input.status` in `create_invoice` and `update_invoice`: only `Undefined`, `Unpaid`, `Cancelled` are accepted manually; `Paid`, `PartiallyPaid`, `Overdue` return `DomainError::Invalid("status paid/partially_paid/overdue is derived automatically")`.
- If `update_invoice` tries to change manual status while `paid_cents > 0`, return `DomainError::Conflict("cannot manually change status of an invoice with linked payments")`.

### `crates/caviar-nodes/src/finance.rs`
- `finance_create_invoice`: sets `status: None` (so newly created invoices are `undefined`).
- `finance_update_invoice`: accept `status` values `"undefined"`, `"unpaid"`, `"cancelled"` (reject others with clear message).

---

## Part 4: Web UI Updates

1. Regenerate OpenAPI & TS types (`export_openapi` + `npm run gen:api`).
2. **`web/src/components/StatusBadge.tsx`**:
   - Add `"undefined"` → label `"Undefined"`, muted/neutral badge tone (e.g. `bg-elevated text-muted` or similar existing neutral style).
   - Update `"unpaid"` label to **`"Not Paid"`** (keep warning/amber tone).
3. **`web/src/features/finance/financeData.ts`**:
   - Ensure `isOpen(i)` returns `true` for `undefined`, `unpaid`, `partially_paid`, `overdue` (i.e. `i.status !== "paid" && i.status !== "cancelled"`), so users can pay/reconcile `undefined` invoices directly.
4. **`web/src/features/finance/InvoicesTab.tsx`**:
   - Add `"undefined"` to status filter pills: `["undefined", "unpaid", "partially_paid", "overdue", "paid", "cancelled"]` with human labels (`"Undefined"`, `"Not Paid"`, etc.).
5. **`web/src/features/finance/InvoiceFormDrawer.tsx`**:
   - Replace the single "Cancelled" checkbox with a **Status** `<select>` offering:
     - `undefined` — `"Undefined"`
     - `unpaid` — `"Not Paid"`
     - `cancelled` — `"Cancelled"`
   - Disable the selector when `paid_cents > 0`, with helper text: *"Paid and partially paid follow from linked ledger statements; Overdue applies to Not Paid invoices past due date."*

---

## Files to Touch
- `crates/caviar-storage/migrations/0005_invoice_undefined_status.sql`
- `crates/caviar-protocol/src/finance.rs`
- `crates/caviar-storage/src/finance.rs`
- `crates/caviar-core/src/finance.rs`
- `crates/caviar-nodes/src/finance.rs`
- `web/openapi.json` & `web/src/api/schema.d.ts` (generated)
- `web/src/components/StatusBadge.tsx`
- `web/src/features/finance/financeData.ts`
- `web/src/features/finance/InvoicesTab.tsx`
- `web/src/features/finance/InvoiceFormDrawer.tsx`

## Tests & Verification
Add/update backend tests in `crates/caviar-storage/src/finance.rs` and `crates/caviar-core/src/finance.rs`:
- New invoice defaults to `Undefined`, even if `due_date < today` (must NOT become `Overdue`).
- Manually setting `Unpaid` with `due_date < today` reads as `Overdue`.
- Linking ledger row transitions `Undefined` → `Paid` (or `PartiallyPaid`).
- Unlinking ledger row transitions `Paid` → `Undefined`.
- Rejecting manual `Paid` / `Overdue` on create/update, and rejecting manual status change when `paid_cents > 0`.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api && npm run build
```
