# Finance Nodes (`ledger_record_document`, `ledger_classify`, `budget_check`)

Built-in stateless workflow nodes backed by Caviar's SQLite personal finance tables (`finance_*`).

## `ledger_record_document`
- **Inputs**: `vendor`, `invoice_date` (`YYYY-MM-DD`, defaults to today UTC), `amount_eur`, `external_id`, `create_provisional` (default `true`; set `false` for month-end consolidated receipts), `category_id`, `essentiality`, `archive_pdf` (default `true`).
- **Behavior**: Copies workspace `*.pdf` files permanently to `<data_dir>/documents/`, records `finance_documents` (deduplicating on `external_id`), auto-reconciles with an existing matching bank entry within ±5 days, or creates a `provisional` ledger entry.
- **Outputs**: `{ document_id, ledger_entry_id, deduplicated, reconciled, match_status, amount_cents, invoice_date, year_month }`.

## `ledger_classify`
- **Inputs**: `entry_id` (optional — omits to batch-classify unclassified entries), `model` (optional OpenRouter model override), `limit` (default `25`).
- **Behavior**: Runs the 3-tier waterfall: `finance_rules` → confirmed manual merchant memory → OpenRouter AI (flags `needs_review = true` if confidence `< 0.80`).
- **Outputs**: `{ classified_count, needs_review_count }`.

## `budget_check`
- **Inputs**: `year_month` (`YYYY-MM`, defaults to current UTC month).
- **Behavior**: Evaluates all enabled monthly EUR budgets, records newly crossed thresholds in `finance_budget_alerts` (deduplicated per month), and formats an HTML Telegram alert.
- **Outputs**: `{ year_month, has_alerts, alert_count, alerts, non_essential_eur, essential_eur, message_html }`.
