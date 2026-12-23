# Task 10: Budgets for Past / Selected Month in Finance Overview

## Dependencies
- None.

## Goal
Make the Finance Overview month picker apply to budgets too, so credit card statements imported after a month ends show up in that month's Monthly and Yearly budgets instead of only ever showing today's current period.

---

## Detailed Changes

### 1. Backend: Period-Aware Budgets in `FinanceService::summary` (`crates/caviar-core/src/finance.rs`)

1. Inspect `FinanceService::summary(&self, month: Option<&str>, owner: db::Owner)` (around lines 1068–1105 in `crates/caviar-core/src/finance.rs`):
   - Currently:
     - `today = self.today().await`
     - `first = ...` (1st day of the requested `YYYY-MM`, or 1st day of `today`'s month)
     - For every budget, it calls `Self::status_of(&mut conn, budget, today).await?`.
   - Update budget evaluation in `summary`:
     - Determine `is_current_month = first.year() == today.year() && first.month() == today.month()`.
     - When `is_current_month` is `true`:
       - Evaluate **all** budgets against `today` (exact existing behavior: Daily = today, Weekly = this week, Monthly = this month, Yearly = this year).
     - When `is_current_month` is `false` (past or future month selected):
       - Skip `BudgetFrequency::Daily` and `BudgetFrequency::Weekly` budgets (they have no unambiguous single day/week inside a month picker).
       - Evaluate `BudgetFrequency::Monthly` and `BudgetFrequency::Yearly` budgets against `first` (so `budget_period(Monthly, first)` gives `[first, last_day_of_month]` and `budget_period(Yearly, first)` gives `[YYYY-01-01, YYYY-12-31]` for that month's year!).
   - Keep `FinanceService::budget_statuses(&self)` (`GET /api/v1/finance/budgets/status` and the `finance_budget_status` workflow node) unchanged — always evaluating current periods against `today`.
   - Update the doc comment on `FinanceService::summary` to reflect that Monthly and Yearly budgets follow `month` while Daily/Weekly budgets are included only for the current month.

### 2. Frontend: Finance Overview Budgets Section (`web/src/features/finance/FinanceOverviewTab.tsx`)

1. Determine whether the selected `month` is the current month:
   - `const isCurrentMonth = month === thisMonth();`
2. Update the **Budgets** section heading (around line 128):
   - When `isCurrentMonth`: `Budgets` + `(current period)` (existing label).
   - When `!isCurrentMonth`: `Budgets` + `(${s.month})` (e.g. `(2026-11)`), making it immediately obvious the bars reflect that selected month (and its year for yearly budgets).
3. Subtle hint on non-current months:
   - When `!isCurrentMonth`, render a small muted note (e.g. `"Showing monthly and yearly budgets for ${s.month}. Daily and weekly budgets are shown on the current month."`) — or only show it when relevant (it's already crisp and helpful even as a single muted caption under the heading or in the empty state if a user only has daily/weekly budgets!).
   - If `s.budgets.length === 0 && !isCurrentMonth`: show `"No monthly or yearly budgets for ${s.month}."` instead of `"No budgets yet."`.
4. Verify `BudgetCard` in `FinanceOverviewTab.tsx` (lines 220–303):
   - Confirm each `BudgetCard` already displays `status.period_start` / `status.period_end` (or add the date range cleanly if not shown) so yearly vs monthly ranges are crystal clear.

### 3. Tests (`crates/caviar-server/tests/finance_api_test.rs` & `crates/caviar-core/src/finance.rs`)

1. Add integration tests in `crates/caviar-server/tests/finance_api_test.rs`:
   - Create a Monthly, Yearly, Weekly, and Daily budget.
   - Insert expenses in a past month (e.g. `2025-11-15`) and in the current month.
   - Call `GET /api/v1/finance/summary?month=2025-11`:
     - Returns only the Monthly (`period_start: 2025-11-01`, `period_end: 2025-11-30`) and Yearly (`period_start: 2025-01-01`, `period_end: 2025-12-31`) budgets with `spent_cents` matching 2025-11 / 2025.
     - Excludes Daily and Weekly budgets.
   - Call `GET /api/v1/finance/summary` (current month):
     - Returns all 4 budgets (Daily, Weekly, Monthly, Yearly) evaluated against today.
   - Confirm `GET /api/v1/finance/budgets/status` still returns all 4 budgets for today's current period.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
