# Task 07: Transfer Kinds in the Ledger (`transfer_out` & `transfer_in`)

## Dependencies
- None.

## Goal
Add `transfer_out` and `transfer_in` ledger entry kinds alongside `expense` and `income` so moving money between own accounts (e.g. paying a credit card bill from a bank account) is recorded without counting in budgets or Overview Income / Expenses / Net totals.

---

## Detailed Changes

### 1. SQLite Migration (`crates/caviar-storage/migrations/0013_ledger_transfer_kinds.sql`)

Create `crates/caviar-storage/migrations/0013_ledger_transfer_kinds.sql` rebuilding `ledger_rows` to widen its `CHECK` constraint while keeping `invoice_ledger_links` intact (follow the exact `-- no-transaction` + `PRAGMA foreign_keys = OFF` pattern of `0005_invoice_undefined_status.sql`):

```sql
-- no-transaction
-- Ledger rows gain `transfer_out` and `transfer_in` kinds for moving money between
-- own accounts (e.g. paying a credit card bill) without counting in budgets or totals.
-- Existing rows keep their kind (`expense` / `income`).
--
-- SQLite cannot alter a CHECK constraint, so `ledger_rows` is rebuilt with foreign keys
-- temporarily disabled so `invoice_ledger_links (ON DELETE CASCADE)` rows are preserved.

PRAGMA foreign_keys = OFF;

BEGIN IMMEDIATE;

CREATE TABLE ledger_rows_new (
    id                   TEXT PRIMARY KEY NOT NULL,
    kind                 TEXT NOT NULL CHECK (kind IN ('expense', 'income', 'transfer_out', 'transfer_in')),
    amount_cents         INTEGER NOT NULL CHECK (amount_cents >= 0),
    currency             TEXT NOT NULL DEFAULT 'EUR',
    date                 TEXT NOT NULL,
    description          TEXT NOT NULL DEFAULT '',
    merchant             TEXT,
    notes                TEXT,
    account_id           TEXT NOT NULL REFERENCES accounts (id) ON DELETE RESTRICT,
    credit_card_id       TEXT REFERENCES credit_cards (id) ON DELETE SET NULL,
    category_id          TEXT REFERENCES categories (id) ON DELETE SET NULL,
    user_id              TEXT REFERENCES users (id) ON DELETE SET NULL,
    external_fingerprint TEXT,
    excluded_from_budget INTEGER NOT NULL DEFAULT 0 CHECK (excluded_from_budget IN (0, 1)),
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL
);

INSERT INTO ledger_rows_new (
    id, kind, amount_cents, currency, date, description, merchant, notes,
    account_id, credit_card_id, category_id, user_id, external_fingerprint,
    excluded_from_budget, created_at, updated_at
)
SELECT
    id, kind, amount_cents, currency, date, description, merchant, notes,
    account_id, credit_card_id, category_id, user_id, external_fingerprint,
    excluded_from_budget, created_at, updated_at
FROM ledger_rows;

DROP TABLE ledger_rows;
ALTER TABLE ledger_rows_new RENAME TO ledger_rows;

CREATE UNIQUE INDEX idx_ledger_account_fingerprint
    ON ledger_rows (account_id, external_fingerprint)
    WHERE external_fingerprint IS NOT NULL;
CREATE INDEX idx_ledger_date ON ledger_rows (date DESC);
CREATE INDEX idx_ledger_category_date ON ledger_rows (category_id, date);

COMMIT;

PRAGMA foreign_keys = ON;
```

### 2. Protocol & Backend Core (`crates/caviar-protocol`, `crates/caviar-storage`, `crates/caviar-core`)

1. **`crates/caviar-protocol/src/finance.rs`**:
   - Extend `LedgerKind`:
     ```rust
     str_enum!(LedgerKind {
         Expense => "expense",
         Income => "income",
         TransferOut => "transfer_out",
         TransferIn => "transfer_in",
     });
     ```
   - Add small helper methods on `LedgerKind` (e.g. `pub fn is_transfer(self) -> bool { matches!(self, Self::TransferOut | Self::TransferIn) }` and `pub fn can_pay_invoice(self) -> bool { matches!(self, Self::Expense | Self::TransferOut) }` — Task 08 will also use `can_pay_invoice()`).
2. **Verify SQL queries (`crates/caviar-storage/src/finance.rs`)**:
   - `budget_spent` already filters `WHERE r.kind = 'expense'` → transfers are excluded from budgets.
   - `ledger_totals` already sums `CASE WHEN kind = 'income'` and `CASE WHEN kind = 'expense'` → transfers are excluded from Overview Income, Expenses, and Net.
   - `list_ledger` filters `AND (?1 IS NULL OR r.kind = ?1)` → automatically supports `transfer_out` and `transfer_in`.
3. **Provider-rule category lookup on `create_ledger_row` (`crates/caviar-core/src/finance.rs`)**:
   - Keep existing behavior (only auto-lookup category when `category_id` is `None`; no transfer inference in provider rules).

### 3. Workflow Nodes (`crates/caviar-nodes/src/finance.rs`)

1. **`CreateLedgerRow` (`finance_create_ledger_row`)**:
   - Update `node_meta!` description and `kind` input description to `"expense, income, transfer_out or transfer_in"`.
   - Update missing `kind` error message to ``"`kind` is required (expense, income, transfer_out or transfer_in)"``.
2. **`FindLedgerRows` (`finance_find_ledger_rows`)**:
   - Update `kind` input description to `"expense, income, transfer_out or transfer_in"`.
   - Update `node_meta!` description and `total_cents` output description for the transfer rule:
     - When `query.kind` **is specified** (e.g. `kind: "transfer_out"`): `total_cents` sums `amount_cents` of all returned rows.
     - When `query.kind` **is omitted** (unfiltered): `total_cents` excludes transfer rows (`rows.iter().filter(|r| !r.kind.is_transfer()).map(|r| r.amount_cents).sum()`), so mixing expenses/income with transfers doesn't inflate spending totals.
   - Implement that exact rule in `FindLedgerRows::run`:
     ```rust
     let total: i64 = rows
         .iter()
         .filter(|r| query.kind.is_some() || !r.kind.is_transfer())
         .map(|r| r.amount_cents)
         .sum();
     ```

### 4. Regenerate OpenAPI & TypeScript Schema

```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

### 5. Frontend: Ledger Page & Form (`web/src/features/finance/`)

1. **`web/src/features/finance/LedgerTab.tsx`**:
   - Add `"transfer_out"` (`"Transfer out"`) and `"transfer_in"` (`"Transfer in"`) to the **Kind** filter `<select>`:
     ```tsx
     <option value="">All kinds</option>
     <option value="expense">Expenses</option>
     <option value="income">Income</option>
     <option value="transfer_out">Transfer out</option>
     <option value="transfer_in">Transfer in</option>
     ```
   - Amount display & sign:
     - `income` → positive (`+` / green `text-accent-green`).
     - `expense` → negative (`-` / `text-bright`).
     - `transfer_in` → positive (`+r.amount_cents`) in neutral muted style (`text-muted`), with a subtle `Transfer in` pill badge in the badges column (e.g. `<Pill tone="blue">Transfer in</Pill>` or neutral `<Pill>`).
     - `transfer_out` → negative (`-r.amount_cents`) in neutral muted style (`text-muted`), with a subtle `Transfer out` pill badge in the badges column.
   - Footer totals:
     - `income` and `expense` already filter strictly on `r.kind === "income"` and `r.kind === "expense"`, so transfers are left out of Income, Expenses, and Net automatically!
     - If any rows on the page are transfers, show a subtle note in the footer count (e.g. `transfers excluded from totals`) so the user understands why transfer rows don't change Expenses/Net.
2. **`web/src/features/finance/LedgerFormDrawer.tsx`**:
   - Expand the `Kind` selector from 2 buttons to all 4 kinds:
     - `expense` ("Expense")
     - `income` ("Income")
     - `transfer_out` ("Transfer out")
     - `transfer_in` ("Transfer in")
   - Use a clean 2×2 grid or 4-segment button group (`grid grid-cols-2 gap-1` or flex wrap) with clear labels.
   - Disable `income` and `transfer_in` when editing a row that already has `row.allocated_cents > 0` (leaving `expense` and `transfer_out` enabled — note: Task 08 will also update the backend guard to allow `transfer_out` on allocated rows; coordinate so both agree!).
   - Update the **"Exclude from budgets"** checkbox hint text:
     - Remove `"transfers,"` from the hint (per `next_release.md` Decisions: *"Its hint should no longer mention transfers"*): e.g. `(one-offs, extraordinary expenses)`.
     - Optionally dim/hide the checkbox note when `f.kind === "transfer_out" || f.kind === "transfer_in"` (since transfers are never counted in budgets anyway).

### 6. Tests & Documentation

1. **Migration test (`crates/caviar-storage/src/db.rs` and/or `crates/caviar-storage/tests/migrations_test.rs`)**:
   - Mirror `invoice_rebuild_keeps_referencing_rows`: verify running migration `0013_ledger_transfer_kinds.sql` on a database with existing `ledger_rows` and `invoice_ledger_links` preserves all rows and links, and allows inserting `transfer_out` and `transfer_in` rows while still rejecting invalid kinds.
2. **Backend & API tests (`crates/caviar-server/tests/finance_api_test.rs`)**:
   - Create `transfer_out` and `transfer_in` ledger rows, filter by `kind=transfer_out` / `kind=transfer_in`, and confirm they do **not** affect `GET /api/v1/finance/summary` (`income_cents`, `expense_cents`, `net_cents`) or budget `spent_cents`.
3. **Node tests (`crates/caviar-nodes/tests/domain_nodes.rs`)**:
   - Test `finance_create_ledger_row` with `transfer_out` and `transfer_in`.
   - Test `finance_find_ledger_rows`: unfiltered `total_cents` excludes transfer rows, while `kind: "transfer_out"` sums the returned `transfer_out` rows.
4. **Documentation (`docs/nodes/finance_create_ledger_row.md`, `docs/nodes/finance_find_ledger_rows.md`)**:
   - Document `transfer_out` and `transfer_in` kinds, and document the `total_cents` rule on `finance_find_ledger_rows`.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
