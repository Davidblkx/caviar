-- Nested folders for visually organizing workflows. References between workflows
-- (for_each, invoke_workflow) remain by workflow id. Deleting a folder moves its workflows
-- and subfolders to its parent in application code; ON DELETE SET NULL is a fallback.

CREATE TABLE workflow_folders (
    id         TEXT PRIMARY KEY NOT NULL,
    name       TEXT NOT NULL,
    parent_id  TEXT REFERENCES workflow_folders (id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_workflow_folders_parent ON workflow_folders (parent_id);

ALTER TABLE workflows
    ADD COLUMN folder_id TEXT REFERENCES workflow_folders (id) ON DELETE SET NULL;

CREATE INDEX idx_workflows_folder ON workflows (folder_id);
