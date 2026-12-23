# Task 08: Pay & Match Invoices with `transfer_out` + Category Auto-Fill on Match

## Dependencies
- **Task 07** (`LedgerKind::TransferOut` & `TransferIn` must exist).

## Goal
Allow credit card bills (and other transfer-paid invoices) to be paid or matched with `transfer_out` ledger rows across the backend, REST API, workflow node, and Consolidation Drawer — and automatically fill an empty ledger row's `category_id` when matching it to invoice(s) that share a single category.

---

## Detailed Changes

### 1. Protocol (`crates/caviar-protocol/src/finance.rs`)

1. Extend `PayInvoiceRequest` with an optional `kind` field (backwards-compatible, defaults to `expense` when omitted):
   ```rust
   /// `expense` (default) or `transfer_out`.
   #[serde(default)]
   pub kind: Option<LedgerKind>,
   ```

### 2. Backend Service & Storage (`crates/caviar-core/src/finance.rs` & `crates/caviar-storage/src/finance.rs`)

1. **`FinanceService::pay_invoice` (`crates/caviar-core/src/finance.rs`)**:
   - Resolve `kind = req.kind.unwrap_or(LedgerKind::Expense)`.
   - Validate `kind.can_pay_invoice()` (`Expense | TransferOut`); otherwise return `Err(FinanceError::Invalid("invoice payments must be `expense` or `transfer_out`".into()))`.
   - Use `kind` when constructing `LedgerRowInput` (instead of hardcoded `LedgerKind::Expense`).
2. **`FinanceService::reconcile` (`crates/caviar-core/src/finance.rs`)**:
   - Replace `if row.kind != LedgerKind::Expense` with:
     ```rust
     if !row.kind.can_pay_invoice() {
         return Err(FinanceError::Invalid(
             "only expense or transfer_out ledger rows can pay invoices".into(),
         ));
     }
     ```
   - **Auto-fill empty ledger row category**:
     - Track, for each touched `row_id` (only when the row currently has `row.category_id.is_none()`), the distinct non-null `category_id` values across the invoices being linked to that row in this `reconcile` call (or across all invoices linked to that row — specifically, collect the `category_id` of each invoice linked to `row_id` in this call):
       - If the row already has `category_id: Some(_)`: **keep it unchanged**.
       - If `row.category_id` is `None`: collect all `Some(cat_id)` from the matched invoice(s) for that `row_id` into a `BTreeSet<Uuid>`:
         - If `cats.len() == 1`: set the ledger row's `category_id` to that single `cat_id` (using `db::update_ledger_row_category(&mut tx, row_id, Some(cat_id), now)` — `caviar-storage/src/finance.rs` already has `update_ledger_row_category` at line 389!). Also emit `entity_event("finance.ledger.updated", &updated_row)` so SSE/UI refreshes the row cleanly.
         - If `cats.is_empty()` or `cats.len() > 1` (matched invoices have different categories): leave the row's `category_id` as `None`.
3. **`FinanceService::update_ledger_row` (`crates/caviar-core/src/finance.rs`)**:
   - Replace `if current.allocated_cents > 0 && input.kind != LedgerKind::Expense` with:
     ```rust
     if current.allocated_cents > 0 && !input.kind.can_pay_invoice() {
         return Err(FinanceError::Invalid(
             "a row paying invoices must stay an expense or transfer_out".into(),
         ));
     }
     ```

### 3. Workflow Node (`crates/caviar-nodes/src/finance.rs`)

1. **`ConsolidateInvoice` (`finance_consolidate_invoice`)**:
   - Update `node_meta!` description to note that pay mode can record an `expense` (default) or `transfer_out` row, and match mode links `expense` or `transfer_out` rows (filling in a blank ledger category from the invoice).
   - Add optional input to `inputs()`:
     ```rust
     field("kind", T::String, "Pay mode: `expense` (default) or `transfer_out`"),
     ```
   - In `ConsolidateInvoice::run` (pay mode):
     - Parse `kind: try_node!(opt_enum::<LedgerKind>(&input, "kind"))` and pass it into `PayInvoiceRequest`.

### 4. Regenerate OpenAPI & TypeScript Schema

```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

### 5. Frontend: Consolidation Drawer (`web/src/features/finance/ConsolidationDrawer.tsx`)

1. **`PayForm`**:
   - Add local state `const [kind, setKind] = useState<"expense" | "transfer_out">("expense");`.
   - Render a compact 2-button toggle (`role="radiogroup"`, `aria-label="Payment kind"`) with **"Expense"** and **"Transfer out"** (default `"Expense"`), plus a short hint when `"Transfer out"` is chosen (e.g. `"Does not count in budgets or Overview expenses — use for credit card bills"`).
   - Include `kind` in the `POST /api/v1/finance/invoices/{id}/pay` request body.
2. **`MatchForm`**:
   - Currently fetches `useLedger({ kind: "expense", search: debounced || undefined, limit: 200 })`, which hides `transfer_out` rows!
   - Update `MatchForm` to fetch without filtering out `transfer_out`:
     - Either query `useLedger({ search: debounced || undefined, limit: 200 })` and client-filter `r.kind === "expense" || r.kind === "transfer_out"` (or fetch both `expense` and `transfer_out` if `limit: 200` could be crowded by income rows — fetching two `useLedger` queries for `kind: "expense"` and `kind: "transfer_out"` and merging/sorting by date DESC guarantees a full 200 eligible rows of each kind without income/transfer_in noise!).
   - In each candidate row item of `MatchForm`, display a compact `Transfer out` pill when `r.kind === "transfer_out"` so it's immediately distinguishable from normal expenses.

### 6. Tests & Documentation

1. **API & service tests (`crates/caviar-server/tests/finance_api_test.rs`)**:
   - `POST /api/v1/finance/invoices/{id}/pay` with `kind: "transfer_out"` creates a `transfer_out` ledger row, marks the invoice paid, and does not count in Overview expenses/budgets.
   - `POST /api/v1/finance/invoices/{id}/pay` with `kind: "income"` or `"transfer_in"` returns HTTP 400.
   - `POST /api/v1/finance/invoices/reconcile` accepts `transfer_out` rows and rejects `income` / `transfer_in` rows.
   - `PUT /api/v1/finance/ledger/{id}` allows switching an allocated row between `expense` and `transfer_out`, and rejects switching it to `income` or `transfer_in`.
   - Category auto-fill on reconcile:
     - Ledger row with `category_id: None` matched to 1 invoice with category A → row gets category A.
     - Ledger row with `category_id: None` matched to 2 invoices both with category A (or 1 with A and 1 with `None`) → row gets category A.
     - Ledger row with `category_id: None` matched to 2 invoices with different categories A and B → row stays `None`.
     - Ledger row that already has category C matched to invoice with category A → row keeps category C.
2. **Node tests (`crates/caviar-nodes/tests/domain_nodes.rs`)**:
   - `finance_consolidate_invoice` pay mode with `kind: "transfer_out"` and match mode with a `transfer_out` row.
3. **Documentation (`docs/nodes/finance_consolidate_invoice.md`)**:
   - Document `kind` input in Pay mode (`expense` default, `transfer_out` for card bills) and category auto-fill + `transfer_out` support in Match mode.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
