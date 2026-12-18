-- no-transaction
-- Nested folders that organize Complex Types. Type names become unique within a folder
-- (checked by `caviar-core`, ignoring case) instead of globally.
--
-- SQLite cannot drop the UNIQUE constraint of `custom_types.name`, so the table is rebuilt.
-- `workflows.input_type_id` references `custom_types (id)` with ON DELETE SET NULL:
-- dropping the old table with foreign keys enforced would clear every workflow's input
-- type. `PRAGMA foreign_keys` is a no-op inside a transaction, hence `no-transaction`
-- above and the explicit transaction below (as in migration 0005).

PRAGMA foreign_keys = OFF;

BEGIN IMMEDIATE;

CREATE TABLE type_folders (
    id         TEXT PRIMARY KEY NOT NULL,
    name       TEXT NOT NULL,
    parent_id  TEXT REFERENCES type_folders (id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_type_folders_parent ON type_folders (parent_id);

CREATE TABLE custom_types_new (
    id               TEXT PRIMARY KEY NOT NULL,
    name             TEXT NOT NULL,
    description      TEXT NOT NULL DEFAULT '',
    kind             TEXT NOT NULL DEFAULT 'struct' CHECK (kind IN ('struct', 'enum')),
    fields_json      TEXT NOT NULL,
    enum_values_json TEXT NOT NULL DEFAULT '[]',
    folder_id        TEXT REFERENCES type_folders (id) ON DELETE SET NULL,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);

INSERT INTO custom_types_new (
    id, name, description, kind, fields_json, enum_values_json, folder_id, created_at, updated_at
)
SELECT
    id, name, description, kind, fields_json, enum_values_json, NULL, created_at, updated_at
FROM custom_types;

DROP TABLE custom_types;
ALTER TABLE custom_types_new RENAME TO custom_types;

CREATE INDEX idx_custom_types_folder ON custom_types (folder_id);

COMMIT;

PRAGMA foreign_keys = ON;
