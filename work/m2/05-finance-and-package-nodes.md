# M2.5 — Built-in Finance & Package Nodes + End-to-End Pipeline Tests

## Goal
Implement the 8 **Finance** nodes and 3 **Package** nodes in `caviar-nodes`, wire `register_all_nodes`, and prove the full system works end-to-end with realistic multi-workflow integration tests (Email Invoice Triage & Bank CSV Import).

## Prerequisites
- M2.1, M2.2, M2.3, M2.4

## Files to Create / Modify
- **Modify**: `crates/caviar-nodes/src/lib.rs`, `crates/caviar-server/src/main.rs` (register all built-in nodes on boot!)
- **Create**:
  - `crates/caviar-nodes/src/finance.rs`
  - `crates/caviar-nodes/src/packages.rs`
  - `crates/caviar-nodes/tests/e2e_workflows.rs`

## Detailed Specification

1. **Finance Nodes (`crates/caviar-nodes/src/finance.rs`)**:
   All mutating nodes accept optional `emit_events: Bool` (default `true`).
   - **`finance_create_invoice`**:
     - Inputs: `provider` (`String`, required), `amount_cents` (`Int`, required), `invoice_date` (`String` YYYY-MM-DD or ISO, optional -> today), `due_date` (`String`, optional -> `invoice_date`), `currency` (`String`, optional -> config default), `reference` (`String`, optional), `description` (`String`, optional), `category_id` (`String` UUID, optional — auto-resolved via `provider_category_mappings` if omitted!), `user_id` (`String` UUID, optional), `file_ids` (`Array<String>`, optional), `emit_events` (`Bool`, default `true`).
     - Branches: `ok` (outputs created `InvoiceDto` as `RRValue`).
   - **`finance_update_invoice`**:
     - Inputs: `id` (`String` UUID, required) + optional updatable fields (`provider`, `amount_cents`, `due_date`, `status`, `category_id`, `user_id`, `description`, `reference`, `emit_events`).
     - Branches: `ok`, `not_found`.
   - **`finance_find_invoices`**:
     - Inputs: optional filters (`status`, `provider`, `user_id`, `category_id`, `due_before`, `due_after`, `min_amount_cents`, `max_amount_cents`).
     - Branches: `ok` (`{ invoices: Array, count: Int }`), `empty`.
   - **`finance_consolidate_invoice`**:
     - Inputs:
       - Mode 1 (Pay & create ledger row): `invoice_id`, `account_id`, `credit_card_id?`, `date?`, `amount_cents?`, `description?`.
       - Mode 2 (Match existing ledger row): `invoice_ids: Array<String>` (or `invoice_id`), `ledger_row_id`, `allocations?` (optional explicit amounts; defaults to each invoice's remaining amount).
     - Branches: `ok` (`{ invoices: Array, ledger_row_id }`).
   - **`finance_create_ledger_row`**:
     - Inputs: `kind` (`String`: `"expense"` | `"income"`, required), `amount_cents` (`Int`, required), `account_id` (`String` UUID, required), `date` (`String`, required), `description` (`String`, required), `merchant` (`String`, optional), `notes` (`String`, optional), `currency` (`String`, optional), `credit_card_id` (`String`, optional), `category_id` (`String`, optional — auto-resolved via `provider_category_mappings` if omitted!), `user_id` (`String`, optional), `external_fingerprint` (`String`, optional), `excluded_from_budget` (`Bool`, default `false`), `emit_events` (`Bool`, default `true`).
     - Branches: `created` (outputs `LedgerRowDto`), `duplicate` (when `external_fingerprint` already exists for `account_id`).
   - **`finance_find_ledger_rows`**:
     - Inputs: optional filters (`account_id`, `credit_card_id`, `category_id`, `user_id`, `kind`, `date_from`, `date_to`, `limit`).
     - Branches: `ok` (`{ rows: Array, count: Int, total_cents: Int }`), `empty`.
   - **`finance_lookup_category`**:
     - Inputs: `provider` (`String`, required).
     - Branches: `matched` (`{ category_id, category_name, provider_pattern, match_mode }`), `unmatched` (`{ provider }`).
   - **`finance_budget_status`**:
     - Inputs: optional `budget_id` (`String` UUID), optional `user_id` (`String` UUID), optional `threshold_percent` (`Float`, e.g. `80.0` to populate `over_threshold` array).
     - Branches: `ok` (`{ budgets: Array<BudgetStatusDto>, over_threshold: Array<BudgetStatusDto>, has_alerts: Bool }`).

2. **Package Nodes (`crates/caviar-nodes/src/packages.rs`)**:
   - **`package_create`**:
     - Inputs: `description` (`String`, required), `provider` (`String`, required), `tracking_id?`, `url?`, `status?` (default `"ordered"`), `invoice_id?`, `user_id?`, `expected_delivery?`, `notes?`, `emit_events?`.
     - Branches: `ok` (outputs `PackageDto`).
   - **`package_update`**:
     - Inputs: `id` (`String` UUID, required) + optional fields (`description`, `provider`, `tracking_id`, `url`, `status`, `expected_delivery`, `delivered_at`, `notes`, `emit_events`).
     - Branches: `ok`, `not_found`.
   - **`package_find`**:
     - Inputs: optional `status`, `active_only`, `tracking_id`, `provider`, `invoice_id`, `user_id`.
     - Branches: `ok` (`{ packages: Array, count: Int }`), `empty`.

3. **Full Registry (`crates/caviar-nodes/src/lib.rs`)**:
   - `pub fn build_default_registry() -> NodeRegistry` registering all 28 v1.0 starter nodes and verify zero duplicate keys.
   - Update `caviar-server/src/main.rs` to use `build_default_registry()` and pass `registry.collect_config_schemas()` combined with `core_config_schema()` into `ConfigStore::load_or_init`.

## Tests Required
- `crates/caviar-nodes/tests/e2e_workflows.rs` (real SQLite + real Engine + `wiremock` for Sidecar, OpenRouter, Telegram):
  1. **End-to-End Email Invoice Pipeline (2 chained workflows)**:
     - Workflow 1 (`poll_emails`): `proton_mail_reader` → `deduplicate` (array mode on `message_id`) → `emit_event` (`custom.email_received`, `split_array: true`).
     - Workflow 2 (`process_invoice`, subscribed to `custom.email_received`): `proton_mail_download` → `pdf_reader` → `openrouter` (`expect_json: true`) → `backup` → `finance_create_invoice` (auto-maps category from `provider_category_mappings`!) → `telegram`.
     - Assert: running Workflow 1 twice only creates **1** invoice (dedup works!), stored PDF exists in `stored_files`, category was auto-mapped, Telegram received 1 message, and both jobs archived cleanly to `job_history`.
  2. **End-to-End Bank CSV Import + Consolidation + Budget Alert**:
     - Workflow (`import_csv`): `csv_reader` → `emit_event` (`custom.csv_row`, `split_array: true`) → Workflow 2: `finance_lookup_category` (`matched` skips `openrouter`, `unmatched` calls `openrouter`) → `finance_create_ledger_row` (with `external_fingerprint`) → `finance_budget_status` → `switch` (`$has_alerts == true`) → `telegram`.
     - Assert: re-running same CSV routes to `duplicate`, budget alert triggers Telegram once threshold is exceeded.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M2.5** in `work/index.md`.
