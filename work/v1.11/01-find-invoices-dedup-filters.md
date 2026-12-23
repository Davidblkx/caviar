# Task 01: Invoice Lookup Filters for Duplicate Detection (`reference` & `invoice_date`) (#27)

## Dependencies
- None.

## Goal
Extend `InvoiceQuery`, SQLite `list_invoices`, `GET /api/v1/finance/invoices`, and the `finance_find_invoices` workflow node with `reference` and `invoice_date` filtering so workflows can check whether an invoice with the same provider, invoice date, and reference already exists before creating a duplicate.

---

## Detailed Changes

### 1. Protocol & OpenAPI (`crates/caviar-protocol/src/finance.rs`)

1. Add `reference: Option<String>` to `InvoiceQuery`:
   ```rust
   /// Case-insensitive exact match on `reference` (trimmed).
   pub reference: Option<String>,
   ```
   (Note: `InvoiceQuery` already has `from: Option<NaiveDate>` and `to: Option<NaiveDate>` for inclusive bounds on `invoice_date`, and already derives `utoipa::ToSchema` and `utoipa::IntoParams`, so `GET /api/v1/finance/invoices` automatically accepts `?reference=...`.)

### 2. Storage (`crates/caviar-storage/src/finance.rs`)

1. Update `list_invoices` (`crates/caviar-storage/src/finance.rs`, around line 782) to filter by `q.reference`:
   - Add the predicate to the `WHERE` clause:
     ```sql
     AND (?15 IS NULL OR lower(trim(i.reference)) = lower(?15))
     ```
   - Bind parameter `?15` after `q.shared_only`:
     ```rust
     .bind(
         q.reference
             .as_deref()
             .map(str::trim)
             .filter(|r| !r.is_empty()),
     )
     ```
   - Semantics:
     - When `q.reference` is `None` or whitespace-only, `?15` is `NULL` and all invoices (including those with `reference IS NULL`) pass.
     - When `q.reference` is non-empty, only invoices whose non-null `reference` matches case-insensitively after trimming both sides are returned.
     - Existing `provider` (case-insensitive substring), `from`/`to` (`invoice_date`), `due_from`/`due_to` (`due_date`), `min_amount_cents`/`max_amount_cents`, and `status` (all statuses included unless specified) remain unchanged.

### 3. Workflow Node (`crates/caviar-nodes/src/finance.rs`)

1. Update `FindInvoices` (`finance_find_invoices`):
   - Update `node_meta!` description to mention `reference` and `invoice_date` alongside `status`, `provider`, `user`, `category`, `due date`, and `amount`.
   - Add four optional inputs to `inputs()`:
     - `field("reference", T::String, "Exact invoice reference (case-insensitive, trimmed)")`
     - `field("invoice_date", T::String, "Exact invoice date (YYYY-MM-DD)")`
     - `field("invoice_date_after", T::String, "Invoice date on or after (YYYY-MM-DD)")`
     - `field("invoice_date_before", T::String, "Invoice date on or before (YYYY-MM-DD)")`
   - In `FindInvoices::run`:
     - Parse:
       ```rust
       let exact_invoice_date = try_node!(opt_date(&input, "invoice_date"));
       let invoice_date_after = try_node!(opt_date(&input, "invoice_date_after"));
       let invoice_date_before = try_node!(opt_date(&input, "invoice_date_before"));
       if exact_invoice_date.is_some()
           && (invoice_date_after.is_some() || invoice_date_before.is_some())
       {
           return NodeOutcome::fail(
               "`invoice_date` cannot be combined with `invoice_date_after` or `invoice_date_before`",
           );
       }
       let (from, to) = match exact_invoice_date {
           Some(d) => (Some(d), Some(d)),
           None => (invoice_date_after, invoice_date_before),
       };
       ```
     - Populate `InvoiceQuery`:
       - `reference: opt_nonempty(&input, "reference")`
       - `from`
       - `to`
       - Keep all existing fields (`status`, `user_id`, `category_id`, `provider`, `due_from`, `due_to`, `min_amount_cents`, `max_amount_cents`, `limit`).

### 4. Regenerate OpenAPI & TypeScript Schema

Because `InvoiceQuery` gained `reference`:
```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

### 5. Tests & Documentation

1. **Node integration tests (`crates/caviar-nodes/tests/domain_nodes.rs`)**:
   - Extend the finance invoice test block (around lines 70–100) to create invoices with distinct `reference` and `invoice_date` values (including one with `reference: None`) and verify:
     - Filtering by `reference` matches case-insensitively and ignores surrounding whitespace (e.g., `"  inv-2026-001  "` matches `"INV-2026-001"`), does **not** substring-match (`"2026"` returns `empty`), and does not match invoices with `reference: null`.
     - Filtering by exact `invoice_date` matches only invoices on that date.
     - Filtering by `invoice_date_after` and `invoice_date_before` matches inclusive ranges.
     - Combining `provider` + `invoice_date` + `reference` finds an existing duplicate (`ok`, `count == 1`) and returns `empty` when any of the three differs.
     - Passing both `invoice_date` and `invoice_date_after` (or `invoice_date_before`) fails with a clear error message.
     - Cancelled invoices are still returned when `status` is omitted (preserving existing behavior).
2. **Documentation (`docs/nodes/finance_find_invoices.md` and `docs/nodes/README.md`)**:
   - Document `reference`, `invoice_date`, `invoice_date_after`, and `invoice_date_before` in the Inputs table of `docs/nodes/finance_find_invoices.md`.
   - Add a concise example showing duplicate detection before `finance_create_invoice` (wire `empty` → `finance_create_invoice`, `ok` → skip/update).
   - Update the one-line summary for `finance_find_invoices` in `docs/nodes/README.md` to mention reference and invoice date.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
