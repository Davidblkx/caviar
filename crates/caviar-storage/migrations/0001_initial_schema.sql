-- Caviar v1.0 initial schema.
-- Conventions: UUID v7 TEXT primary keys, ISO-8601 UTC TEXT timestamps,
-- money as non-negative INTEGER minor units (amount_cents).

------------------------------------------------------------------------------
-- Auth & files
------------------------------------------------------------------------------

CREATE TABLE sessions (
    id           TEXT PRIMARY KEY NOT NULL,
    token_hash   TEXT NOT NULL UNIQUE,
    expires_at   TEXT NOT NULL,
    last_used_at TEXT NOT NULL,
    user_agent   TEXT,
    created_at   TEXT NOT NULL
);
CREATE INDEX idx_sessions_expires_at ON sessions (expires_at);

CREATE TABLE api_tokens (
    id           TEXT PRIMARY KEY NOT NULL,
    name         TEXT NOT NULL,
    scope        TEXT NOT NULL CHECK (scope IN ('read_only', 'trigger', 'full')),
    token_prefix TEXT NOT NULL,
    token_hash   TEXT NOT NULL UNIQUE,
    expires_at   TEXT,
    revoked_at   TEXT,
    last_used_at TEXT,
    created_at   TEXT NOT NULL
);

CREATE TABLE stored_files (
    id                TEXT PRIMARY KEY NOT NULL,
    rel_path          TEXT NOT NULL UNIQUE,
    original_filename TEXT NOT NULL,
    mime_type         TEXT NOT NULL,
    size_bytes        INTEGER NOT NULL CHECK (size_bytes >= 0),
    sha256            TEXT NOT NULL,
    created_at        TEXT NOT NULL
);

------------------------------------------------------------------------------
-- Workflow engine
------------------------------------------------------------------------------

CREATE TABLE workflows (
    id                     TEXT PRIMARY KEY NOT NULL,
    name                   TEXT NOT NULL,
    description            TEXT NOT NULL DEFAULT '',
    status                 TEXT NOT NULL CHECK (status IN ('active', 'inactive', 'invalid')),
    validation_errors_json TEXT,
    cron                   TEXT,
    subscribed_events_json TEXT NOT NULL DEFAULT '[]',
    definition_json        TEXT NOT NULL,
    created_at             TEXT NOT NULL,
    updated_at             TEXT NOT NULL
);
CREATE INDEX idx_workflows_status ON workflows (status);

-- workflow_id is intentionally not a foreign key: every job carries a self-contained
-- workflow snapshot, so deleting a workflow must not delete or break its jobs/history.
CREATE TABLE jobs (
    id                     TEXT PRIMARY KEY NOT NULL,
    workflow_id            TEXT NOT NULL,
    workflow_name          TEXT NOT NULL,
    workflow_snapshot_json TEXT NOT NULL,
    trigger_kind           TEXT NOT NULL CHECK (trigger_kind IN ('manual', 'cron', 'event')),
    trigger_source         TEXT NOT NULL DEFAULT '',
    correlation_id         TEXT NOT NULL,
    event_depth            INTEGER NOT NULL DEFAULT 0 CHECK (event_depth >= 0),
    status                 TEXT NOT NULL CHECK (status IN (
                               'ready', 'running', 'waiting_user',
                               'waiting_retry', 'waiting_time', 'failed')),
    current_node_id        TEXT NOT NULL,
    attempt                INTEGER NOT NULL DEFAULT 0 CHECK (attempt >= 0),
    next_run_at            TEXT,
    input_json             TEXT NOT NULL DEFAULT '{}',
    results_json           TEXT NOT NULL DEFAULT '{}',
    trace_json             TEXT NOT NULL DEFAULT '[]',
    waiting_prompt_json    TEXT,
    resume_payload_json    TEXT,
    last_error             TEXT,
    created_at             TEXT NOT NULL,
    updated_at             TEXT NOT NULL
);
CREATE INDEX idx_jobs_status_next_run_at ON jobs (status, next_run_at);
CREATE INDEX idx_jobs_correlation_id ON jobs (correlation_id);
CREATE INDEX idx_jobs_workflow_id ON jobs (workflow_id);

CREATE TABLE job_history (
    id             TEXT PRIMARY KEY NOT NULL,
    workflow_id    TEXT NOT NULL,
    workflow_name  TEXT NOT NULL,
    trigger_kind   TEXT NOT NULL CHECK (trigger_kind IN ('manual', 'cron', 'event')),
    trigger_source TEXT NOT NULL DEFAULT '',
    correlation_id TEXT NOT NULL,
    status         TEXT NOT NULL CHECK (status IN ('completed', 'failed', 'cancelled')),
    input_json     TEXT NOT NULL,
    output_json    TEXT NOT NULL DEFAULT 'null',
    trace_json     TEXT NOT NULL DEFAULT '[]',
    last_error     TEXT,
    started_at     TEXT NOT NULL,
    finished_at    TEXT NOT NULL
);
CREATE INDEX idx_job_history_finished_at ON job_history (finished_at DESC);
CREATE INDEX idx_job_history_workflow_finished ON job_history (workflow_id, finished_at DESC);
CREATE INDEX idx_job_history_correlation_id ON job_history (correlation_id);

CREATE TABLE dedup_keys (
    scope         TEXT NOT NULL,
    key           TEXT NOT NULL,
    metadata_json TEXT,
    created_at    TEXT NOT NULL,
    expires_at    TEXT,
    PRIMARY KEY (scope, key)
);

------------------------------------------------------------------------------
-- Personal finance
------------------------------------------------------------------------------

CREATE TABLE users (
    id         TEXT PRIMARY KEY NOT NULL,
    name       TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE categories (
    id         TEXT PRIMARY KEY NOT NULL,
    name       TEXT NOT NULL UNIQUE,
    color      TEXT,
    icon       TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE provider_category_mappings (
    id               TEXT PRIMARY KEY NOT NULL,
    provider_pattern TEXT NOT NULL UNIQUE,
    match_mode       TEXT NOT NULL CHECK (match_mode IN ('exact', 'contains')),
    category_id      TEXT NOT NULL REFERENCES categories (id) ON DELETE CASCADE,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);
CREATE INDEX idx_provider_mappings_category ON provider_category_mappings (category_id);

CREATE TABLE budgets (
    id           TEXT PRIMARY KEY NOT NULL,
    name         TEXT NOT NULL,
    amount_cents INTEGER NOT NULL CHECK (amount_cents >= 0),
    currency     TEXT NOT NULL DEFAULT 'EUR',
    frequency    TEXT NOT NULL CHECK (frequency IN ('daily', 'weekly', 'monthly', 'yearly')),
    user_id      TEXT REFERENCES users (id) ON DELETE SET NULL,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);

CREATE TABLE budget_categories (
    budget_id   TEXT NOT NULL REFERENCES budgets (id) ON DELETE CASCADE,
    category_id TEXT NOT NULL REFERENCES categories (id) ON DELETE CASCADE,
    PRIMARY KEY (budget_id, category_id)
);
CREATE INDEX idx_budget_categories_category ON budget_categories (category_id);

CREATE TABLE accounts (
    id             TEXT PRIMARY KEY NOT NULL,
    name           TEXT NOT NULL,
    user_id        TEXT REFERENCES users (id) ON DELETE SET NULL,
    bank           TEXT NOT NULL DEFAULT '',
    currency       TEXT NOT NULL DEFAULT 'EUR',
    iban           TEXT,
    bic            TEXT,
    swift          TEXT,
    account_number TEXT,
    last_sync      TEXT,
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);

CREATE TABLE credit_cards (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL,
    user_id     TEXT REFERENCES users (id) ON DELETE SET NULL,
    account_id  TEXT REFERENCES accounts (id) ON DELETE SET NULL,
    provider    TEXT NOT NULL DEFAULT '',
    last4       TEXT,
    valid_until TEXT,
    physical    INTEGER NOT NULL DEFAULT 1 CHECK (physical IN (0, 1)),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE invoices (
    id           TEXT PRIMARY KEY NOT NULL,
    provider     TEXT NOT NULL,
    reference    TEXT,
    description  TEXT,
    amount_cents INTEGER NOT NULL CHECK (amount_cents >= 0),
    currency     TEXT NOT NULL DEFAULT 'EUR',
    invoice_date TEXT NOT NULL,
    due_date     TEXT NOT NULL,
    paid_at      TEXT,
    status       TEXT NOT NULL CHECK (status IN (
                     'unpaid', 'partially_paid', 'paid', 'overdue', 'cancelled')),
    category_id  TEXT REFERENCES categories (id) ON DELETE SET NULL,
    user_id      TEXT REFERENCES users (id) ON DELETE SET NULL,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);
CREATE INDEX idx_invoices_status_due_date ON invoices (status, due_date);

CREATE TABLE invoice_files (
    invoice_id TEXT NOT NULL REFERENCES invoices (id) ON DELETE CASCADE,
    file_id    TEXT NOT NULL REFERENCES stored_files (id) ON DELETE CASCADE,
    PRIMARY KEY (invoice_id, file_id)
);
CREATE INDEX idx_invoice_files_file ON invoice_files (file_id);

CREATE TABLE ledger_rows (
    id                   TEXT PRIMARY KEY NOT NULL,
    kind                 TEXT NOT NULL CHECK (kind IN ('expense', 'income')),
    amount_cents         INTEGER NOT NULL CHECK (amount_cents >= 0),
    currency             TEXT NOT NULL DEFAULT 'EUR',
    date                 TEXT NOT NULL,
    description          TEXT NOT NULL DEFAULT '',
    merchant             TEXT,
    notes                TEXT,
    account_id           TEXT NOT NULL REFERENCES accounts (id) ON DELETE RESTRICT,
    credit_card_id       TEXT REFERENCES credit_cards (id) ON DELETE SET NULL,
    category_id          TEXT REFERENCES categories (id) ON DELETE SET NULL,
    user_id              TEXT REFERENCES users (id) ON DELETE SET NULL,
    external_fingerprint TEXT,
    excluded_from_budget INTEGER NOT NULL DEFAULT 0 CHECK (excluded_from_budget IN (0, 1)),
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL
);
CREATE UNIQUE INDEX idx_ledger_account_fingerprint
    ON ledger_rows (account_id, external_fingerprint)
    WHERE external_fingerprint IS NOT NULL;
CREATE INDEX idx_ledger_date ON ledger_rows (date DESC);
CREATE INDEX idx_ledger_category_date ON ledger_rows (category_id, date);

CREATE TABLE invoice_ledger_links (
    invoice_id      TEXT NOT NULL REFERENCES invoices (id) ON DELETE CASCADE,
    ledger_row_id   TEXT NOT NULL REFERENCES ledger_rows (id) ON DELETE CASCADE,
    allocated_cents INTEGER NOT NULL CHECK (allocated_cents > 0),
    created_at      TEXT NOT NULL,
    PRIMARY KEY (invoice_id, ledger_row_id)
);
CREATE INDEX idx_invoice_ledger_links_ledger ON invoice_ledger_links (ledger_row_id);

------------------------------------------------------------------------------
-- Packages
------------------------------------------------------------------------------

CREATE TABLE packages (
    id                TEXT PRIMARY KEY NOT NULL,
    description       TEXT NOT NULL,
    provider          TEXT NOT NULL,
    tracking_id       TEXT,
    url               TEXT,
    status            TEXT NOT NULL CHECK (status IN (
                          'ordered', 'shipped', 'in_transit',
                          'out_for_delivery', 'delivered', 'cancelled')),
    invoice_id        TEXT REFERENCES invoices (id) ON DELETE SET NULL,
    user_id           TEXT REFERENCES users (id) ON DELETE SET NULL,
    expected_delivery TEXT,
    delivered_at      TEXT,
    notes             TEXT,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);
CREATE INDEX idx_packages_status_updated ON packages (status, updated_at DESC);
