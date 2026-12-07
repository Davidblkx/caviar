# M4.1 — Finance Overview, Budgets, Accounts, Cards, Categories & Mappings UI

## Goal
Build the Personal Finance workspace shell and the first set of Finance tabs: **Overview & Budgets**, **Accounts & Credit Cards**, **Categories & Provider Mappings**, and **Household Users**.

## Prerequisites
- M3.1

## Files to Create / Modify
- **Modify**: `web/src/pages/FinancePage.tsx`
- **Create**:
  - `web/src/features/finance/FinanceOverviewTab.tsx`
  - `web/src/features/finance/BudgetModal.tsx`
  - `web/src/features/finance/AccountsCardsTab.tsx`
  - `web/src/features/finance/CategoriesMappingsTab.tsx`
  - `web/src/features/finance/UsersTab.tsx`
  - `web/src/features/finance/moneyUtils.ts` (`parseDecimalToCents`, `centsToDecimalInput` — exact integer string parsing, zero float bugs!)

## Detailed Specification

1. **Finance Workspace Shell (`FinancePage.tsx`)**:
   - Sub-tab bar (URL-synced via search param `?tab=overview|invoices|ledger|accounts|categories|users`):
     1. Overview & Budgets
     2. Invoices *(implemented in M4.2)*
     3. Ledger *(implemented in M4.2)*
     4. Accounts & Cards
     5. Categories & Mappings
     6. Users
   - Global **User / Household Filter** dropdown in the Finance header (`All`, `Shared only`, or specific `User`) passed to Overview, Budgets, Invoices, and Ledger queries.

2. **Exact Money Input Helper (`moneyUtils.ts`)**:
   - `parseDecimalToCents(raw: string): number | null`: parses `"12.45"` or `"12,45"` → `1245` using integer string arithmetic (rejects negatives or `> 2` decimal places).
   - `centsToDecimalInput(cents: number): string`: formats `1245` → `"12.45"`.

3. **Overview & Budgets Tab (`FinanceOverviewTab.tsx` + `BudgetModal.tsx`)**:
   - Summary KPI row (`GET /api/v1/finance/summary`): Monthly Income, Monthly Expense, Net, Unpaid Invoices Total (+ Overdue badge).
   - **Budgets Grid** (responsive 1→2→3→4 columns on ultra-wide):
     - Each budget card shows name, frequency pill (`Daily`/`Weekly`/`Monthly`/`Yearly`), assigned User (or `"Shared"`), category chips, progress bar color-coded by `%` used (green `<75%`, amber `75–99%`, red `>=100%`), `spent / limit` and `remaining` formatted via `MoneyText`, plus Edit & Delete actions.
   - **+ New Budget** (`BudgetModal.tsx`): name, decimal amount (converted via `parseDecimalToCents`), frequency, optional user (`Shared` = null), multi-select category checkboxes.

4. **Accounts & Credit Cards Tab (`AccountsCardsTab.tsx`)**:
   - Side-by-side split on wide screens (stacked on narrow):
     - **Bank Accounts**: list + Create/Edit/Delete drawer (`name`, `bank`, `currency`, optional `user_id`, optional `iban`, `bic`, `swift`, `account_number`, read-only `last_sync`).
     - **Credit Cards**: list + Create/Edit/Delete drawer (`name`, `provider`, optional `last4`, optional `valid_until`, `physical` toggle, optional `user_id`, optional settlement `account_id` dropdown).

5. **Categories & Provider Mappings Tab (`CategoriesMappingsTab.tsx`)**:
   - Side-by-side split on wide screens:
     - **Categories**: list with color swatch + icon/name, Create/Edit/Delete.
     - **Provider → Category Auto-Mappings**:
       - Table showing `provider_pattern` (monospace), `match_mode` badge (`exact` | `contains`), target Category pill, Edit/Delete.
       - Quick inline "+ Add Mapping" form (`provider_pattern`, `match_mode`, `category_id`) so adding rules like `edp comercial (contains) → Utilities` takes 3 seconds!

6. **Users Tab (`UsersTab.tsx`)**:
   - Clean CRUD list for household user profiles (`name`) with note explaining they are filter/budget profiles (not login accounts).

## Verification
```bash
cd web
npm run lint
npm run typecheck
npm run build
```
Once green, check off **M4.1** in `work/index.md`.
