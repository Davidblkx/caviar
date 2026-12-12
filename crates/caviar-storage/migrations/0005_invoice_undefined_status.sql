-- no-transaction
-- Invoices gain the `undefined` status: the default for new invoices until a ledger
-- statement is linked (then `paid` / `partially_paid`) or the user sets `unpaid` by hand.
-- Existing rows keep their status.
--
-- SQLite cannot alter a CHECK constraint, so the table is rebuilt. `invoice_files`,
-- `invoice_ledger_links` and `packages` reference `invoices (id)` with ON DELETE
-- CASCADE / SET NULL: dropping the old table with foreign keys enforced would delete or
-- detach those rows. `PRAGMA foreign_keys` is a no-op inside a transaction, hence
-- `no-transaction` above and the explicit transaction below (the documented SQLite
-- table-rebuild procedure).

PRAGMA foreign_keys = OFF;

BEGIN IMMEDIATE;

CREATE TABLE invoices_new (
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
                     'undefined', 'unpaid', 'partially_paid', 'paid', 'overdue', 'cancelled')),
    category_id  TEXT REFERENCES categories (id) ON DELETE SET NULL,
    user_id      TEXT REFERENCES users (id) ON DELETE SET NULL,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);

INSERT INTO invoices_new (
    id, provider, reference, description, amount_cents, currency, invoice_date,
    due_date, paid_at, status, category_id, user_id, created_at, updated_at
)
SELECT
    id, provider, reference, description, amount_cents, currency, invoice_date,
    due_date, paid_at, status, category_id, user_id, created_at, updated_at
FROM invoices;

DROP TABLE invoices;
ALTER TABLE invoices_new RENAME TO invoices;

CREATE INDEX idx_invoices_status_due_date ON invoices (status, due_date);

COMMIT;

PRAGMA foreign_keys = ON;
