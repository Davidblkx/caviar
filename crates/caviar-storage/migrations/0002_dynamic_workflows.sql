-- Dynamic DB-backed workflow definitions (v0.2.0).

CREATE TABLE IF NOT EXISTS workflows (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    version INTEGER NOT NULL DEFAULT 1,
    trigger_type TEXT NOT NULL,
    trigger_schedule_secs INTEGER,
    trigger_config_json TEXT NOT NULL DEFAULT '{}',
    steps_json TEXT NOT NULL DEFAULT '[]',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

ALTER TABLE queue_jobs ADD COLUMN workflow_id TEXT NOT NULL DEFAULT '';
UPDATE queue_jobs SET workflow_id = topic WHERE workflow_id = '';

ALTER TABLE job_history ADD COLUMN workflow_id TEXT NOT NULL DEFAULT '';
UPDATE job_history SET workflow_id = topic WHERE workflow_id = '';

CREATE INDEX IF NOT EXISTS idx_job_history_workflow_id
    ON job_history (workflow_id, finished_at DESC);
