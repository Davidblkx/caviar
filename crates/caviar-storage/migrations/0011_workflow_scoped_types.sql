-- Optional workflow ownership for Complex Types.
-- NULL = global type (may live in `type_folders` and be shared across workflows).
-- Non-NULL = local to one workflow (cannot have a `folder_id`; deleted with the workflow).

ALTER TABLE custom_types
    ADD COLUMN workflow_id TEXT REFERENCES workflows (id) ON DELETE CASCADE;

CREATE INDEX idx_custom_types_workflow ON custom_types (workflow_id);
