# Task 01: Upcoming Payments List on Finance Overview (#8)

## Dependencies
None.

## Goal
Show a list of upcoming open invoices due within the next **30 days** (`today ..= today + 30 days`) on the `/finance` overview tab, positioned between the KPI cards and the Budgets section, with:
1. Total remaining amount summary in the section header.
2. Compact rows ordered soonest-first (`due_date ASC`), respecting the active household `owner` filter (`all`, `shared`, or specific user) and independent of the selected KPI month.
3. Inline **Pay / Reconcile** action (opening `ConsolidationDrawer` right on the Overview tab) plus a link to open the invoice in `/finance?tab=invoices&invoice=<id>`.

---

## Part 1: Protocol DTO (`crates/caviar-protocol/src/finance.rs`)

Extend `FinanceSummaryDto` with the upcoming payments window:

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct FinanceSummaryDto {
    /// `YYYY-MM`.
    pub month: String,
    pub income_cents: i64,
    pub expense_cents: i64,
    /// `income_cents - expense_cents` (may be negative).
    pub net_cents: i64,
    pub unpaid_invoices_count: i64,
    /// Outstanding amount (amount minus paid) of unpaid, partially paid and overdue invoices.
    pub unpaid_invoices_total_cents: i64,
    pub overdue_invoices_count: i64,
    /// `general.default_currency`, for displaying the totals.
    pub currency: String,
    /// Current period of every budget.
    pub budgets: Vec<BudgetStatusDto>,
    /// Open invoices (`undefined`, `unpaid`, `partially_paid`) due in `today..=today+30d`,
    /// ordered soonest first (`due_date ASC, id ASC`). Excludes overdue, paid, and cancelled.
    #[serde(default)]
    pub upcoming_invoices: Vec<InvoiceDto>,
    /// Sum of remaining (`max(amount_cents - paid_cents, 0)`) across `upcoming_invoices`.
    #[serde(default)]
    pub upcoming_invoices_total_cents: i64,
}
```

---

## Part 2: Storage Query (`crates/caviar-storage/src/finance.rs`)

Add `list_upcoming_invoices` in the `// === summary` (or `// === invoices`) section of `crates/caviar-storage/src/finance.rs`:

```rust
/// Open invoices (`undefined`, `unpaid`, `partially_paid`) with `due_date` in `[start, end]`
/// (inclusive), ordered soonest due first. Excludes overdue (since `due_date >= start` when
/// `start == today`), paid, and cancelled invoices.
pub async fn list_upcoming_invoices(
    conn: &mut Conn,
    start: NaiveDate,
    end: NaiveDate,
    owner: Owner,
) -> Res<Vec<InvoiceDto>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{INVOICE_SELECT}
         WHERE i.status IN ('undefined', 'unpaid', 'partially_paid')
           AND i.due_date BETWEEN ?1 AND ?2
           AND (?3 IS NULL OR i.user_id = ?3)
           AND (?4 = 0 OR i.user_id IS NULL)
         ORDER BY i.due_date ASC, i.id ASC"
    )))
    .bind(fmt_date(start))
    .bind(fmt_date(end))
    .bind(opt_str(owner.user_id))
    .bind(owner.shared_only)
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(|r| invoice(r, start)).collect()
}
```

Notes:
- Because `start == today` and `i.due_date >= start`, no returned invoice will be derived as `overdue`.
- Using `INVOICE_SELECT` populates `paid_cents`, `file_ids`, and `allocations` consistently with `list_invoices`.
- Passing `owner` enforces the exact same `user_id` / `shared_only` semantics as `open_invoice_stats` and `ledger_totals`.

---

## Part 3: Core Service (`crates/caviar-core/src/finance.rs`)

In `FinanceService::summary(&self, month: Option<&str>, owner: db::Owner)`:
- Compute `let upcoming_end = today + chrono::Duration::days(30);` (using `chrono::Days::new(30)` via `today.checked_add_days(chrono::Days::new(30)).unwrap_or(today)`).
- Query `let upcoming_invoices = db::list_upcoming_invoices(&mut conn, today, upcoming_end, owner).await?;`.
- Compute:
  ```rust
  let upcoming_invoices_total_cents: i64 = upcoming_invoices
      .iter()
      .map(|i| (i.amount_cents - i.paid_cents).max(0))
      .sum();
  ```
- Populate `upcoming_invoices` and `upcoming_invoices_total_cents` on the returned `FinanceSummaryDto`.

Note: `upcoming_invoices` is always relative to `today` (in the server's configured timezone via `self.today().await`), independent of the `month` query parameter, matching `open_invoice_stats` and `budgets`.

---

## Part 4: OpenAPI & Frontend (`web/src/features/finance/FinanceOverviewTab.tsx`)

1. Regenerate OpenAPI schema and TypeScript types:
   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   (cd web && bun --bun run gen:api)
   ```

2. Update `web/src/features/finance/FinanceOverviewTab.tsx`:
   - Import `Wallet` (or `ExternalLink`) from `lucide-react`, `StatusBadge` from `../../components/StatusBadge.tsx`, `ConsolidationDrawer` from `./ConsolidationDrawer.tsx`, and `remainingCents` from `./financeData.ts`.
   - Add local state `const [reconcilingId, setReconcilingId] = useState<string | null>(null);`.
   - Insert a new `<section className="flex flex-col gap-3">` **between the Month/KPI section and the Budgets section**:
     - **Section Header**:
       - Left: `Upcoming payments` with muted subtitle `(next 30 days)` and count badge/text when non-empty.
       - Right: Total remaining amount summary (`<MoneyText cents={s.upcoming_invoices_total_cents} currency={s.currency} className="font-semibold text-bright" />`) plus a subtle `"View all"` `<Link to="/finance?tab=invoices">` link.
     - **Empty state**: `<EmptyState>No invoices due in the next 30 days{owner !== "all" ? " for this filter" : ""}.</EmptyState>`.
     - **Non-empty list**: Compact bordered table/card (`rounded-md border border-subtle bg-surface`) with columns:
       - **Provider**: Link to `/finance?tab=invoices&invoice=${i.id}` (`font-medium text-bright hover:text-accent-blue`), with optional muted `reference` or `description` line below if present.
       - **Category**: `<CategoryPill category={i.category_id ? categoryMap.get(i.category_id) : undefined} />` (or `—`).
       - **User**: `<UserLabel users={userMap} id={i.user_id} />`.
       - **Due**: `<span className="whitespace-nowrap tabular-nums">{formatDate(i.due_date)}</span>` + a compact relative day hint (`Due today` in amber, `in 1d`, `in Xd` in muted text) computed by comparing plain `YYYY-MM-DD` dates against local `today()` (parse `YYYY-MM-DD` parts into UTC midnight so DST does not skew day difference).
       - **Status**: `<StatusBadge status={i.status} />`.
       - **Remaining**: Right-aligned `<MoneyText cents={remainingCents(i)} currency={i.currency} className="font-medium text-bright" />`, with a small muted `"of <total>"` line when `i.paid_cents > 0`.
       - **Actions**: Right-aligned compact `<Button size="sm" variant="ghost" icon={Wallet} onClick={() => setReconcilingId(i.id)} aria-label={`Pay or reconcile ${i.provider}`}>Pay</Button>` (or icon+label matching `InvoicesTab`).
   - Render `ConsolidationDrawer` when `reconcilingId !== null`:
     ```tsx
     {reconcilingId && (
       <ConsolidationDrawer invoiceIds={[reconcilingId]} onClose={() => setReconcilingId(null)} />
     )}
     ```
     Because `ConsolidationDrawer` uses `useFinanceAction()`, paying or reconciling an invoice automatically invalidates `["finance"]` queries, refreshing the summary and removing fully paid invoices from Upcoming Payments immediately.

---

## Tests to Write

In `crates/caviar-server/tests/finance_api_test.rs`:
1. **Window & status filtering**:
   - Create invoices with:
     - `unpaid` due yesterday (overdue) → **excluded**
     - `unpaid` due today → **included** (1st)
     - `undefined` due in 10 days → **included** (2nd)
     - `partially_paid` (linked partial payment) due in 30 days → **included** (3rd), and `upcoming_invoices_total_cents` counts only its **remaining** (`amount_cents - paid_cents`), not full `amount_cents`
     - `unpaid` due in 31 days → **excluded**
     - `paid` due in 5 days → **excluded**
     - `cancelled` due in 5 days → **excluded**
   - Assert `GET /api/v1/finance/summary` returns exactly the 3 expected invoices in ascending `due_date` order and the exact expected `upcoming_invoices_total_cents`.
2. **Owner filtering & month independence**:
   - Query `/api/v1/finance/summary?month=2020-01&user_id=<u1>` → still returns upcoming invoices relative to today, filtered to `u1`.
   - Query `/api/v1/finance/summary?shared_only=true` → returns only shared (`user_id IS NULL`) upcoming invoices.

---

## Files to Touch
- `crates/caviar-protocol/src/finance.rs`
- `crates/caviar-storage/src/finance.rs`
- `crates/caviar-core/src/finance.rs`
- `crates/caviar-server/tests/finance_api_test.rs`
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)
- `web/src/features/finance/FinanceOverviewTab.tsx`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun install --frozen-lockfile && bun --bun run gen:api && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
