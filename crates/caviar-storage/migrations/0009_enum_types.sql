-- Reusable standalone Enum types next to Struct types in `custom_types`. Existing rows are
-- structs.

ALTER TABLE custom_types
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'struct' CHECK (kind IN ('struct', 'enum'));

-- JSON array of `{ "value", "description" }` (enums only).
ALTER TABLE custom_types
    ADD COLUMN enum_values_json TEXT NOT NULL DEFAULT '[]';
