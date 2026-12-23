# Next release (v1.11.0)

High-level view of the next release. See [`docs/development-workflow.md`](../docs/development-workflow.md) for how it is used.

## Theme: stop counting credit card spending twice

**Problem.** Card purchases are recorded as expenses during the month. When the card bill is paid from the main bank account, that payment is recorded as an expense too, so budgets and Overview totals count the same money twice. Leaving the bill's category out of budgets, or ticking "Exclude from budgets", does not fix the Overview Expenses and Net, which ignore that flag.

**How it should work**

- The ledger is the only source for budgets and totals. Invoices are paperwork matched to ledger entries and never count by themselves (already true today).
- The card issuer has its own account in Caviar, and the card statement is imported into it.
- Paying the card bill moves money between our own accounts. It is a transfer, not spending.

| Event | Account | Kind |
|---|---|---|
| Groceries, €60 | Card | `expense` |
| Bill leaves the bank, €840 | Main account | `transfer_out` |
| Payment arrives at the card, €840 | Card | `transfer_in` |

Only the groceries count as spending. Moving money between the two bank accounts works the same way.

# Features

1. **Transfer kinds in the ledger**: Add `transfer_out` and `transfer_in` next to `expense` and `income`.
   - Amounts stay positive; the kind says which way the money moved.
   - Transfers count in neither budgets nor Overview Income, Expenses and Net.
   - The Ledger page can create, edit, filter and display them with the right sign, and its own totals leave them out.
   - Workflow nodes that create or find ledger rows accept them. Finding rows excludes transfers from `total_cents` when unfiltered, and sums all returned rows when filtered by `kind`.
   - Existing rows keep their kind. The allowed values are fixed in the database table, so this needs a table rebuild that keeps the invoice links.

2. **Pay invoices with a transfer**: The card bill is still an invoice, with a due date and a reminder.
   - It can be matched to a `transfer_out` row; today only `expense` rows can pay invoices.
   - "Pay" (UI, API and the consolidate node's pay mode) can record the payment as a transfer instead of always as an expense.

3. **Bulk edit ledger rows**: Change `kind`, `category`, `user`, `account`, `card`, or `excluded_from_budget` on several rows at once (plus bulk delete), mainly to turn past card bills into `transfer_out`. Mirrors Invoices bulk edit.

4. **Fill in the category when matching**: Matching an invoice to a ledger row without a category copies the invoice's category to the row, as "Pay" already does. A category already on the row is kept; if matched invoices disagree on categories, the row stays uncategorized.

5. **Budgets for past periods**: Budgets are only calculated for the period containing today. A monthly PDF statement imported after the month ends would never show up in that month's budgets, so the Overview month picker applies to Monthly and Yearly budgets (hiding Daily/Weekly on non-current months).

6. **Card statement import guide and example workflow** (docs):
   - Set up the card issuer as an account and import its monthly PDF statement into it (`pdf_reader` + `gemini`).
   - Update the bank CSV example to derive `kind` (`expense` / `income` from sign, transfer when matching a condition) and avoid fragile row-index fingerprints across overlapping exports.
   - For invoices paid by card: mark them Paid by hand, then match them after the import. "Pay" would create a second entry.

7. **Detect duplicated invoices** ([#27](https://github.com/Davidblkx/caviar/issues/27)): Extend `finance_find_invoices` and `InvoiceQuery` with exact (case-insensitive, trimmed) `reference` and `invoice_date` / `invoice_date_after` / `invoice_date_before` filters so workflows can check for duplicates before creating invoices.

8. **String concatenation in expressions** ([#28](https://github.com/Davidblkx/caviar/issues/28)): Add a variadic `concat(a, b, ...)` function to the Caviar expression language, rendering non-string values as text and `null` as empty.

9. **Path aggregator** ([#29](https://github.com/Davidblkx/caviar/issues/29)): Add a dedicated `merge` flow node (converging branches with optional explicit `value`, default `{{$}}`) and an optional `base` pass-through input on `transform` (making `fields` optional overrides) so converging paths do not require hand-mapping every field.

10. **Z Fold 7 job run view** ([#30](https://github.com/Davidblkx/caviar/issues/30)): Fix `/jobs/:id` and `/history/:id` below `1280px` (e.g. `832×704` landscape) with a compact collapsible header and a balanced split + Expand / Restore / Collapse toggle on the bottom details panel (auto-restoring when tapping a node or tab).

11. **LLM help in full input editor** ([#31](https://github.com/Davidblkx/caviar/issues/31)): Add a `studio.assistant.models` setting (`gemini/<model>`, `openrouter/<model>`, reusing existing API keys, defaulting to Gemini with OpenRouter fallback), server-side expression assistant API with secret redaction + real parser validation and 1-shot self-repair, and a multi-turn **AI** tab inside `ExpressionEditorModal`.

# Decisions

- **Names**: Keep `expense` / `income` rather than debit / credit. Those are easily confused with credit cards, and renaming would break existing workflows.
- **Who marks transfers**: The import workflow, with a condition. Provider rules stay category-only.
- **"Exclude from budgets"**: Stays, for real one-off spending. Its hint should no longer mention transfers.
- **Card statement format**: Monthly PDF statements only (parsed with `pdf_reader` + `gemini`).
- **Refunds**: Leave as `income` for this release (no budget netting).
- **Past-month budgets**: Overview shows Monthly (for that month) and Yearly (for that year) and hides Daily/Weekly on non-current months. `finance_budget_status` stays current-period only.
- **Multi-invoice category conflict on match**: Leave the ledger row's category empty if matched invoices have different non-null categories.
- **`finance_find_ledger_rows` `total_cents`**: Exclude transfers when `kind` is omitted; sum all returned rows when `kind` is specified.

# Not in this release

- Provider rules that mark rows as transfers.
- Linking the two sides of a transfer, or warning when one side is missing.
- Account balances, such as how much is owed on the card.
- Comparing the statement total with recorded purchases. The import makes it mostly unnecessary.
- Netting `income` refunds against category budgets.
