# M1.1 — SQLite WAL Pool & Complete v1.0 Schema Migrations

## Goal
Implement the `caviar-storage` SQLite connection pool (WAL mode, foreign keys ON, busy timeout) and write the complete v1.0 SQL migrations covering auth, stored files, workflows, jobs, history, deduplication, finance, provider mappings, and packages.

## Prerequisites
- M0.4

## Files to Create / Modify
- **Modify**: `crates/caviar-storage/Cargo.toml`, `crates/caviar-storage/src/lib.rs`
- **Create**:
  - `crates/caviar-storage/src/db.rs`
  - `crates/caviar-storage/migrations/0001_initial_schema.sql`
  - `crates/caviar-storage/tests/migrations_test.rs`

## Detailed Specification

1. **Database Pool (`crates/caviar-storage/src/db.rs`)**:
   - `pub async fn connect_sqlite(db_path: &Path) -> Result<SqlitePool, StorageError>`
     - Creates parent directory if missing.
     - Configures `SqliteConnectOptions`:
       - `create_if_missing(true)`
       - `journal_mode(SqliteJournalMode::Wal)`
       - `foreign_keys(true)`
       - `busy_timeout(Duration::from_secs(5))`
       - `synchronous(SqliteSynchronous::Normal)`
     - Runs `sqlx::migrate!("./migrations").run(&pool).await`.
   - `pub async fn connect_in_memory() -> Result<SqlitePool, StorageError>` (uses `sqlite::memory:` with `max_connections(1)` and runs migrations — for fast isolated unit/integration tests).

2. **Schema (`crates/caviar-storage/migrations/0001_initial_schema.sql`)**:
   Define all tables from `project_v1.md` Section 9 with strict `CHECK` constraints, `FOREIGN KEY`s, and indexes:
   - **Auth & Files**:
     - `sessions (id TEXT PK, token_hash TEXT UNIQUE NOT NULL, expires_at TEXT NOT NULL, last_used_at TEXT NOT NULL, user_agent TEXT, created_at TEXT NOT NULL)`
     - `api_tokens (id TEXT PK, name TEXT NOT NULL, scope TEXT NOT NULL CHECK (scope IN ('read_only', 'trigger', 'full')), token_prefix TEXT NOT NULL, token_hash TEXT UNIQUE NOT NULL, expires_at TEXT, revoked_at TEXT, last_used_at TEXT, created_at TEXT NOT NULL)`
     - `stored_files (id TEXT PK, rel_path TEXT UNIQUE NOT NULL, original_filename TEXT NOT NULL, mime_type TEXT NOT NULL, size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0), sha256 TEXT NOT NULL, created_at TEXT NOT NULL)`
   - **Workflow Engine**:
     - `workflows (id TEXT PK, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', status TEXT NOT NULL CHECK (status IN ('active', 'inactive', 'invalid')), validation_errors_json TEXT, cron TEXT, subscribed_events_json TEXT NOT NULL DEFAULT '[]', definition_json TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)`
     - `jobs (id TEXT PK, workflow_id TEXT NOT NULL, workflow_name TEXT NOT NULL, workflow_snapshot_json TEXT NOT NULL, trigger_kind TEXT NOT NULL CHECK (trigger_kind IN ('manual', 'cron', 'event')), trigger_source TEXT NOT NULL DEFAULT '', correlation_id TEXT NOT NULL, event_depth INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL CHECK (status IN ('ready', 'running', 'waiting_user', 'waiting_retry', 'waiting_time', 'failed')), current_node_id TEXT NOT NULL, attempt INTEGER NOT NULL DEFAULT 0, next_run_at TEXT, input_json TEXT NOT NULL DEFAULT '{}', results_json TEXT NOT NULL DEFAULT '{}', trace_json TEXT NOT NULL DEFAULT '[]', waiting_prompt_json TEXT, resume_payload_json TEXT, last_error TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)`
       - Index on `(status, next_run_at)` for fast worker polling.
       - Index on `(correlation_id)` and `(workflow_id)`.
     - `job_history (id TEXT PK, workflow_id TEXT NOT NULL, workflow_name TEXT NOT NULL, trigger_kind TEXT NOT NULL, trigger_source TEXT NOT NULL DEFAULT '', correlation_id TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('completed', 'failed', 'cancelled')), input_json TEXT NOT NULL, output_json TEXT NOT NULL DEFAULT 'null', trace_json TEXT NOT NULL DEFAULT '[]', last_error TEXT, started_at TEXT NOT NULL, finished_at TEXT NOT NULL)`
       - Index on `(finished_at DESC)` and `(workflow_id, finished_at DESC)`.
     - `dedup_keys (scope TEXT NOT NULL, key TEXT NOT NULL, metadata_json TEXT, created_at TEXT NOT NULL, expires_at TEXT, PRIMARY KEY (scope, key))`
   - **Personal Finance**:
     - `users (id TEXT PK, name TEXT UNIQUE NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)`
     - `categories (id TEXT PK, name TEXT UNIQUE NOT NULL, color TEXT, icon TEXT, created_at TEXT NOT NULL)`
     - `provider_category_mappings (id TEXT PK, provider_pattern TEXT UNIQUE NOT NULL, match_mode TEXT NOT NULL CHECK (match_mode IN ('exact', 'contains')), category_id TEXT NOT NULL REFERENCES categories(id) ON DELETE CASCADE, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)`
     - `budgets (id TEXT PK, name TEXT NOT NULL, amount_cents INTEGER NOT NULL CHECK (amount_cents >= 0), currency TEXT NOT NULL DEFAULT 'EUR', frequency TEXT NOT NULL CHECK (frequency IN ('daily', 'weekly', 'monthly', 'yearly')), user_id TEXT REFERENCES users(id) ON DELETE SET NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)`
     - `budget_categories (budget_id TEXT NOT NULL REFERENCES budgets(id) ON DELETE CASCADE, category_id TEXT NOT NULL REFERENCES categories(id) ON DELETE CASCADE, PRIMARY KEY (budget_id, category_id))`
     - `accounts (id TEXT PK, name TEXT NOT NULL, user_id TEXT REFERENCES users(id) ON DELETE SET NULL, bank TEXT NOT NULL DEFAULT '', currency TEXT NOT NULL DEFAULT 'EUR', iban TEXT, bic TEXT, swift TEXT, account_number TEXT, last_sync TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)`
     - `credit_cards (id TEXT PK, name TEXT NOT NULL, user_id TEXT REFERENCES users(id) ON DELETE SET NULL, account_id TEXT REFERENCES accounts(id) ON DELETE SET NULL, provider TEXT NOT NULL DEFAULT '', last4 TEXT, valid_until TEXT, physical INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)`
     - `invoices (id TEXT PK, provider TEXT NOT NULL, reference TEXT, description TEXT, amount_cents INTEGER NOT NULL CHECK (amount_cents >= 0), currency TEXT NOT NULL DEFAULT 'EUR', invoice_date TEXT NOT NULL, due_date TEXT NOT NULL, paid_at TEXT, status TEXT NOT NULL CHECK (status IN ('unpaid', 'partially_paid', 'paid', 'overdue', 'cancelled')), category_id TEXT REFERENCES categories(id) ON DELETE SET NULL, user_id TEXT REFERENCES users(id) ON DELETE SET NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)`
       - Index on `(status, due_date)`.
     - `invoice_files (invoice_id TEXT NOT NULL REFERENCES invoices(id) ON DELETE CASCADE, file_id TEXT NOT NULL REFERENCES stored_files(id) ON DELETE CASCADE, PRIMARY KEY (invoice_id, file_id))`
     - `ledger_rows (id TEXT PK, kind TEXT NOT NULL CHECK (kind IN ('expense', 'income')), amount_cents INTEGER NOT NULL CHECK (amount_cents >= 0), currency TEXT NOT NULL DEFAULT 'EUR', date TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', merchant TEXT, notes TEXT, account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE RESTRICT, credit_card_id TEXT REFERENCES credit_cards(id) ON DELETE SET NULL, category_id TEXT REFERENCES categories(id) ON DELETE SET NULL, user_id TEXT REFERENCES users(id) ON DELETE SET NULL, external_fingerprint TEXT, excluded_from_budget INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)`
       - Partial unique index: `CREATE UNIQUE INDEX idx_ledger_account_fingerprint ON ledger_rows(account_id, external_fingerprint) WHERE external_fingerprint IS NOT NULL;`
       - Index on `(date DESC)` and `(category_id, date)`.
     - `invoice_ledger_links (invoice_id TEXT NOT NULL REFERENCES invoices(id) ON DELETE CASCADE, ledger_row_id TEXT NOT NULL REFERENCES ledger_rows(id) ON DELETE CASCADE, allocated_cents INTEGER NOT NULL CHECK (allocated_cents > 0), created_at TEXT NOT NULL, PRIMARY KEY (invoice_id, ledger_row_id))`
   - **Packages**:
     - `packages (id TEXT PK, description TEXT NOT NULL, provider TEXT NOT NULL, tracking_id TEXT, url TEXT, status TEXT NOT NULL CHECK (status IN ('ordered', 'shipped', 'in_transit', 'out_for_delivery', 'delivered', 'cancelled')), invoice_id TEXT REFERENCES invoices(id) ON DELETE SET NULL, user_id TEXT REFERENCES users(id) ON DELETE SET NULL, expected_delivery TEXT, delivered_at TEXT, notes TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)`
       - Index on `(status, updated_at DESC)`.

## Edge Cases & Gotchas
- Do NOT put a foreign key from `jobs.workflow_id` to `workflows(id)` with `ON DELETE CASCADE` without thought — omitting FK on `jobs.workflow_id` (or using `ON DELETE SET NULL`? Actually `workflow_id` is informational since `workflow_snapshot_json` is self-contained!) lets you delete a workflow without losing history or crashing active jobs. Leaving `jobs.workflow_id` and `job_history.workflow_id` as plain indexed `TEXT` is clean and safe.
- Ensure `sqlx::query` (non-macro) or properly prepared queries work without requiring an offline `.sqlx/` cache in CI. **Prefer runtime `sqlx::query(...)` / `sqlx::query_as(...)` across `caviar-storage`** so CI never fails on missing `DATABASE_URL` at compile time.

## Tests Required
- `migrations_test.rs`:
  1. `connect_sqlite` on a `TempDir` enables WAL mode and `PRAGMA foreign_keys == 1`.
  2. All tables exist and `CHECK` constraints reject invalid enum values / negative `amount_cents`.
  3. Partial unique index on `(account_id, external_fingerprint)` rejects duplicate non-null fingerprints on the same account, allows multiple `NULL` fingerprints, and allows same fingerprint on different accounts.
  4. `ON DELETE CASCADE` on `provider_category_mappings` deletes mapping when its category is deleted.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M1.1** in `work/index.md`.
