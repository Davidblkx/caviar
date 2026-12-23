# Task 09: Bulk Edit & Bulk Delete Ledger Rows

## Dependencies
- **Task 07** (`transfer_out` / `transfer_in` kinds) and **Task 08** (`can_pay_invoice()` rule for allocated rows).

## Goal
Mirror the Finance Invoices tab's bulk editing capabilities on the Ledger tab so users can select multiple ledger rows to bulk-update (`kind`, `category`, `user`, `account`, `card`, `excluded_from_budget`) or bulk-delete them — making it effortless to reclassify historical card bill payments into `transfer_out`.

---

## Detailed Changes

### 1. Protocol DTOs (`crates/caviar-protocol/src/finance.rs`)

Add DTOs mirroring `BulkUpdateInvoicesRequest` / `BulkDeleteInvoicesRequest` / `BulkInvoicesResponse`:

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkUpdateLedgerRequest {
    pub ledger_row_ids: Vec<Uuid>,
    #[serde(default)]
    pub kind: Option<LedgerKind>,
    #[serde(default)]
    pub update_category: bool,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub update_user: bool,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub account_id: Option<Uuid>,
    #[serde(default)]
    pub update_credit_card: bool,
    #[serde(default)]
    pub credit_card_id: Option<Uuid>,
    #[serde(default)]
    pub excluded_from_budget: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkDeleteLedgerRequest {
    pub ledger_row_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkLedgerResponse {
    pub affected: u64,
}
```

### 2. Storage (`crates/caviar-storage/src/finance.rs`)

1. Add `LedgerBulkPatch` and `patch_ledger_row(conn, id, patch, now)` mirroring `InvoiceBulkPatch` / `patch_invoice`:
   ```rust
   #[derive(Debug, Default, PartialEq, Eq)]
   pub struct LedgerBulkPatch {
       pub kind: Option<LedgerKind>,
       pub category_id: Option<Option<Uuid>>,
       pub user_id: Option<Option<Uuid>>,
       pub account_id: Option<Uuid>,
       pub credit_card_id: Option<Option<Uuid>>,
       pub excluded_from_budget: Option<bool>,
   }
   ```
   - Build dynamic `SET` clauses (only touching fields that are `Some(...)`, plus `updated_at = ?`).
   - Note on `account_id` + `idx_ledger_account_fingerprint`: if moving a row with `external_fingerprint` to another account that already has the same `(account_id, external_fingerprint)`, SQLite will raise a unique constraint error, which already maps cleanly to `StorageError` / conflict (or catch and return `FinanceError::Conflict`).

### 3. Service (`crates/caviar-core/src/finance.rs`)

1. **`bulk_update_ledger(&self, req: BulkUpdateLedgerRequest) -> Res<BulkLedgerResponse>`**:
   - Deduplicate `req.ledger_row_ids` into `BTreeSet<Uuid>`; reject empty with `FinanceError::Invalid("ledger_row_ids must not be empty".into())`.
   - Build `LedgerBulkPatch` from `req`; if `patch == LedgerBulkPatch::default()`, return `FinanceError::Invalid("select at least one field to update".into())`.
   - Inside a single transaction (`self.begin().await?`):
     - If `patch.account_id` is `Some(account_id)`: verify the account exists (`db::get_account`), else `FinanceError::NotFound("account")`.
     - For each `&id` in `&ids`:
       - Load `current = db::get_ledger_row(&mut tx, id).await?.ok_or(FinanceError::NotFound("ledger row"))?`.
       - If `let Some(new_kind) = patch.kind` and `current.allocated_cents > 0 && !new_kind.can_pay_invoice()`:
         return `Err(FinanceError::Conflict("cannot change rows with linked invoices to income or transfer_in".into()))`.
       - Call `db::patch_ledger_row(&mut tx, id, &patch, now).await?`.
   - Commit transaction (`self.finish(tx, &MutationCtx::api(), &[]).await?`, matching `bulk_update_invoices` which emits no per-row events).
   - Return `BulkLedgerResponse { affected: ids.len() as u64 }`.
2. **`bulk_delete_ledger(&self, req: BulkDeleteLedgerRequest) -> Res<BulkLedgerResponse>`**:
   - Deduplicate `req.ledger_row_ids`; reject empty.
   - Inside a single transaction:
     - Track all affected `linked_invoice_ids` in a `BTreeSet<Uuid>`.
     - For each `&id`: load row (return `NotFound` if missing), extend `affected_invoices` with `row.linked_invoice_ids`, delete row via `db::delete_ledger_row(&mut tx, id).await?`.
     - For each `invoice_id` in `affected_invoices`: call `db::recompute_invoice_status(&mut tx, invoice_id, now, false).await?` so invoices that lost their payment revert cleanly (e.g. back to `undefined` or `partially_paid`, matching single `delete_ledger_row`!).
   - Commit transaction and return `BulkLedgerResponse { affected: ids.len() as u64 }`.

### 4. REST API (`crates/caviar-server/src/finance_api.rs`)

1. Add two routes (requiring `RequireWrite`, matching `/finance/invoices/bulk-update` and `/finance/invoices/bulk-delete`):
   - `POST /api/v1/finance/ledger/bulk-update` → `bulk_update_ledger`
   - `POST /api/v1/finance/ledger/bulk-delete` → `bulk_delete_ledger`
2. Register both routes in `finance_api::routes()`.

### 5. Regenerate OpenAPI & TypeScript Schema

```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

### 6. Frontend: Selection, Action Bar & Modal (`web/src/features/finance/`)

1. **Create `web/src/features/finance/BulkEditLedgerModal.tsx`** (following `BulkEditInvoicesModal.tsx`'s exact opt-in checkbox pattern):
   - Props: `rows: LedgerRow[]`, `accounts: Account[]`, `cards: CreditCard[]`, `categories: Category[]`, `users: FinanceUser[]`, `onClose`, `onSuccess`.
   - Opt-in fields:
     - **Kind**: `<select>` with `Expense` (`expense`), `Income` (`income`), `Transfer out` (`transfer_out`), `Transfer in` (`transfer_in`).
       - If any selected row has `allocated_cents > 0`: disable `income` and `transfer_in` options (with a short amber note `"Income / Transfer in disabled because N selected row(s) pay invoices"`), while still allowing switching between `expense` and `transfer_out`!
     - **Category**: `<select>` with `(Clear category)` + all categories (`update_category: true, category_id: ... || null`).
     - **For (User)**: `<UserSelect>` (`update_user: true, user_id`).
     - **Account**: `<select>` with all accounts (`account_id`).
     - **Card**: `<select>` with `(Clear card)` + all credit cards (`update_credit_card: true, credit_card_id: ... || null`).
     - **Exclude from budgets**: `<select>` (`Yes` / `No`) or checkbox toggle (`excluded_from_budget: true | false`).
   - Calls `POST /api/v1/finance/ledger/bulk-update`, shows toast `"Updated N ledger rows"`, calls `onSuccess()` and `onClose()`.
2. **Update `web/src/features/finance/LedgerTab.tsx`**:
   - Add selection state `const [selected, setSelected] = useState<Set<string>>(new Set())` (reset selection when filters/page change, and derive `chosen = rows.filter((r) => selected.has(r.id))` just like `InvoicesTab.tsx`).
   - Add select-all checkbox column in `<thead>` and per-row checkbox in `<tbody>` (remember to update `tfoot` `colSpan` from `8` to `9`!).
   - In the top action bar (next to `CsvImportButton` and `Add entry`), when `chosen.length > 0`, show:
     - `Bulk edit ({chosen.length})` button opening `BulkEditLedgerModal` (on success clears `selected`).
     - `Delete selected ({chosen.length})` button confirming (mentioning linked invoices count if any) and calling `POST /api/v1/finance/ledger/bulk-delete`, clearing `selected` and showing toast.

### 7. Tests

1. **API tests (`crates/caviar-server/tests/finance_api_test.rs`)**:
   - Bulk update `kind` (`expense` → `transfer_out`), `category_id` (set & clear), `user_id` (set & clear), `account_id`, `credit_card_id` (set & clear), `excluded_from_budget`.
   - Bulk update rejects changing an allocated row to `income` / `transfer_in` with HTTP 409 (`Conflict`) and leaves all rows unchanged (atomic rollback).
   - Bulk update allows changing an allocated row from `expense` to `transfer_out`.
   - Bulk update rejects empty `ledger_row_ids` or no fields selected with HTTP 400.
   - Bulk delete deletes multiple rows atomically and re-derives linked invoice statuses back to `undefined`.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
