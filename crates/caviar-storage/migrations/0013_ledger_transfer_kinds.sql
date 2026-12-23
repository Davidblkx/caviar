-- no-transaction
-- Ledger rows gain `transfer_out` and `transfer_in` kinds for moving money between
-- own accounts (e.g. paying a credit card bill) without counting in budgets or totals.
-- Existing rows keep their kind (`expense` / `income`).
--
-- SQLite cannot alter a CHECK constraint, so `ledger_rows` is rebuilt with foreign keys
-- temporarily disabled so `invoice_ledger_links (ON DELETE CASCADE)` rows are preserved.

PRAGMA foreign_keys = OFF;

BEGIN IMMEDIATE;

CREATE TABLE ledger_rows_new (
    id                   TEXT PRIMARY KEY NOT NULL,
    kind                 TEXT NOT NULL CHECK (kind IN ('expense', 'income', 'transfer_out', 'transfer_in')),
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

INSERT INTO ledger_rows_new (
    id, kind, amount_cents, currency, date, description, merchant, notes,
    account_id, credit_card_id, category_id, user_id, external_fingerprint,
    excluded_from_budget, created_at, updated_at
)
SELECT
    id, kind, amount_cents, currency, date, description, merchant, notes,
    account_id, credit_card_id, category_id, user_id, external_fingerprint,
    excluded_from_budget, created_at, updated_at
FROM ledger_rows;

DROP TABLE ledger_rows;
ALTER TABLE ledger_rows_new RENAME TO ledger_rows;

CREATE UNIQUE INDEX idx_ledger_account_fingerprint
    ON ledger_rows (account_id, external_fingerprint)
    WHERE external_fingerprint IS NOT NULL;
CREATE INDEX idx_ledger_date ON ledger_rows (date DESC);
CREATE INDEX idx_ledger_category_date ON ledger_rows (category_id, date);

COMMIT;

PRAGMA foreign_keys = ON;
