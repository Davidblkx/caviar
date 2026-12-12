-- Global Complex Types ("structs"): named field lists reusable across workflows, used as a
-- workflow's input type, a node's output type, or an LLM structured-output schema.
-- `fields_json` is a JSON array of `TypeFieldSpec`; nested struct references
-- (`{"kind": "struct", "type_id": ...}`) live inside it and are checked by caviar-core.
-- `name` is UNIQUE, which already gives it an index.

CREATE TABLE custom_types (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL DEFAULT '',
    fields_json TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

ALTER TABLE workflows
    ADD COLUMN input_type_id TEXT REFERENCES custom_types (id) ON DELETE SET NULL;
