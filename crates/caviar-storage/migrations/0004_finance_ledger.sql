-- Personal Expense Ledger, Bank CSV Imports, Documents, Rules & Budgets (v0.3.0).

CREATE TABLE IF NOT EXISTS finance_accounts (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    account_type TEXT NOT NULL DEFAULT 'checking',
    institution TEXT NOT NULL DEFAULT '',
    currency TEXT NOT NULL DEFAULT 'EUR',
    csv_profile_json TEXT,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS finance_categories (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    default_essentiality TEXT NOT NULL DEFAULT 'non_essential',
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS finance_rules (
    id TEXT PRIMARY KEY NOT NULL,
    priority INTEGER NOT NULL DEFAULT 100,
    match_field TEXT NOT NULL DEFAULT 'raw_description',
    match_type TEXT NOT NULL DEFAULT 'contains',
    pattern TEXT NOT NULL,
    merchant_override TEXT,
    category_id TEXT REFERENCES finance_categories(id) ON DELETE SET NULL,
    essentiality TEXT,
    kind_override TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_finance_rules_priority
    ON finance_rules (enabled, priority ASC);

CREATE TABLE IF NOT EXISTS finance_ledger_entries (
    id TEXT PRIMARY KEY NOT NULL,
    entry_date TEXT NOT NULL,
    amount_cents INTEGER NOT NULL,
    currency TEXT NOT NULL DEFAULT 'EUR',
    kind TEXT NOT NULL DEFAULT 'expense',
    account_id TEXT REFERENCES finance_accounts(id) ON DELETE SET NULL,
    merchant_name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    category_id TEXT REFERENCES finance_categories(id) ON DELETE SET NULL,
    essentiality TEXT NOT NULL DEFAULT 'non_essential',
    status TEXT NOT NULL DEFAULT 'posted',
    classification_source TEXT NOT NULL DEFAULT 'unclassified',
    classification_confidence REAL,
    classification_reason TEXT,
    needs_review INTEGER NOT NULL DEFAULT 0,
    notes TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_finance_entries_date
    ON finance_ledger_entries (entry_date DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_finance_entries_status_amount
    ON finance_ledger_entries (status, amount_cents, entry_date);
CREATE INDEX IF NOT EXISTS idx_finance_entries_review
    ON finance_ledger_entries (needs_review, entry_date DESC);

CREATE TABLE IF NOT EXISTS finance_documents (
    id TEXT PRIMARY KEY NOT NULL,
    job_id TEXT,
    source TEXT NOT NULL DEFAULT 'email',
    external_id TEXT UNIQUE,
    vendor TEXT NOT NULL,
    invoice_date TEXT NOT NULL,
    amount_cents INTEGER NOT NULL,
    currency TEXT NOT NULL DEFAULT 'EUR',
    extracted_json TEXT NOT NULL DEFAULT '{}',
    artifact_path TEXT,
    ledger_entry_id TEXT REFERENCES finance_ledger_entries(id) ON DELETE SET NULL,
    match_status TEXT NOT NULL DEFAULT 'unmatched',
    match_confidence REAL,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_finance_documents_match
    ON finance_documents (match_status, amount_cents, invoice_date);
CREATE INDEX IF NOT EXISTS idx_finance_documents_entry
    ON finance_documents (ledger_entry_id);

CREATE TABLE IF NOT EXISTS finance_bank_imports (
    id TEXT PRIMARY KEY NOT NULL,
    account_id TEXT NOT NULL REFERENCES finance_accounts(id) ON DELETE CASCADE,
    filename TEXT NOT NULL,
    row_count INTEGER NOT NULL DEFAULT 0,
    imported_count INTEGER NOT NULL DEFAULT 0,
    duplicate_count INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS finance_bank_rows (
    id TEXT PRIMARY KEY NOT NULL,
    import_id TEXT NOT NULL REFERENCES finance_bank_imports(id) ON DELETE CASCADE,
    account_id TEXT NOT NULL REFERENCES finance_accounts(id) ON DELETE CASCADE,
    tx_date TEXT NOT NULL,
    amount_cents INTEGER NOT NULL,
    raw_description TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    ledger_entry_id TEXT REFERENCES finance_ledger_entries(id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    UNIQUE(account_id, fingerprint)
);

CREATE TABLE IF NOT EXISTS finance_budgets (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    scope_type TEXT NOT NULL,
    scope_value TEXT NOT NULL,
    monthly_limit_cents INTEGER NOT NULL,
    warn_threshold_pct INTEGER NOT NULL DEFAULT 80,
    alert_threshold_pct INTEGER NOT NULL DEFAULT 100,
    enabled INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS finance_budget_alerts (
    budget_id TEXT NOT NULL REFERENCES finance_budgets(id) ON DELETE CASCADE,
    year_month TEXT NOT NULL,
    threshold_pct INTEGER NOT NULL,
    spent_cents INTEGER NOT NULL,
    sent_at INTEGER NOT NULL,
    PRIMARY KEY (budget_id, year_month, threshold_pct)
);

-- Seed sensible personal-finance default categories (EUR).
INSERT OR IGNORE INTO finance_categories (id, name, default_essentiality, sort_order) VALUES
    ('housing_utilities',   'Housing & Utilities',     'essential',     10),
    ('groceries',           'Groceries',               'essential',     20),
    ('ev_transport',        'EV Charging & Transport', 'essential',     30),
    ('health',              'Health & Pharmacy',       'essential',     40),
    ('insurance_taxes',     'Insurance & Taxes',       'essential',     50),
    ('phone_internet',      'Phone & Internet',        'essential',     60),
    ('dining_out',          'Dining Out & Cafes',      'non_essential', 110),
    ('shopping',            'Shopping',                'non_essential', 120),
    ('entertainment',       'Entertainment',           'non_essential', 130),
    ('subscriptions',       'Subscriptions',           'non_essential', 140),
    ('travel',              'Travel & Leisure',        'non_essential', 150),
    ('other_non_essential', 'Other Non-Essential',     'non_essential', 190),
    ('income',              'Salary & Income',         'excluded',      200),
    ('transfer',            'Internal Transfer',       'excluded',      210),
    ('savings',             'Savings & Investments',   'excluded',      220);
