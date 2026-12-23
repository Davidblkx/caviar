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
   - Workflow nodes that create or find ledger rows accept them. Finding rows sums every kind unless filtered, so its `total_cents` needs a clear rule for transfers.
   - Existing rows keep their kind. The allowed values are fixed in the database table, so this needs a table rebuild that keeps the invoice links.

2. **Pay invoices with a transfer**: The card bill is still an invoice, with a due date and a reminder.
   - It can be matched to a `transfer_out` row; today only `expense` rows can pay invoices.
   - "Pay" (UI, API and the consolidate node's pay mode) can record the payment as a transfer instead of always as an expense.

3. **Bulk edit ledger rows**: Change the kind of several rows at once, mainly to turn past card bills into `transfer_out`. Invoices already have a bulk edit; the ledger does not.

4. **Fill in the category when matching**: Matching an invoice to a ledger row without a category copies the invoice's category to the row, as "Pay" already does. A category already on the row is kept.

5. **Budgets for past periods**: Budgets are only calculated for the period containing today. A statement imported after the month ends would never show up in that month's budgets, so the Overview month picker should also apply to budgets.

6. **Card statement import guide and example workflow** (docs):
   - Set up the card issuer as an account and import its statement into it.
   - Set the kind in the workflow: `expense` or `income` from the sign of the amount, and a transfer when the description matches a condition (e.g. the card issuer's name). The current CSV example always uses `expense`.
   - Make overlapping exports safe to import. The current example identifies rows partly by their position in the file, which can shift between exports. Use the transaction ID or, without one, number identical purchases.
   - For invoices paid by card: mark them Paid by hand, then match them after the import. "Pay" would create a second entry.

# Decisions

- **Names**: Keep `expense` / `income` rather than debit / credit. Those are easily confused with credit cards, and renaming would break existing workflows.
- **Who marks transfers**: The import workflow, with a condition. Provider rules stay category-only.
- **"Exclude from budgets"**: Stays, for real one-off spending. Its hint should no longer mention transfers.

# Open questions

- Can card transactions be exported during the month, or only as a statement at the end? CSV or PDF? This shapes the import example and how much past-period budgets matter.
- Refunds are recorded as `income`, so they do not reduce the budget they came from. Change that in this release or leave it?
- Budgets have weekly, daily and yearly periods too. What should they show when a past month is picked?
- When one ledger row pays several invoices with different categories, should the row's category stay empty?

# Not in this release

- Provider rules that mark rows as transfers.
- Linking the two sides of a transfer, or warning when one side is missing.
- Account balances, such as how much is owed on the card.
- Comparing the statement total with recorded purchases. The import makes it mostly unnecessary.
