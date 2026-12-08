-- Interactive Studio debug jobs: allow `debug_paused` status and persist per-job
-- debug options/state in `debug_state_json` (NULL for all normal production jobs).
-- No foreign key references `jobs`, so recreating the table to widen its status CHECK
-- constraint is lossless and safe.

CREATE TABLE jobs_new (
    id                      TEXT PRIMARY KEY NOT NULL,
    workflow_id             TEXT NOT NULL,
    workflow_name           TEXT NOT NULL,
    workflow_snapshot_json  TEXT NOT NULL,
    trigger_kind            TEXT NOT NULL CHECK (trigger_kind IN ('manual', 'cron', 'event')),
    trigger_source          TEXT NOT NULL DEFAULT '',
    correlation_id          TEXT NOT NULL,
    event_depth             INTEGER NOT NULL DEFAULT 0 CHECK (event_depth >= 0),
    ancestor_workflows_json TEXT NOT NULL DEFAULT '[]',
    status                  TEXT NOT NULL CHECK (status IN (
                                'ready', 'running', 'waiting_user',
                                'waiting_retry', 'waiting_time', 'debug_paused', 'failed')),
    current_node_id         TEXT NOT NULL,
    attempt                 INTEGER NOT NULL DEFAULT 0 CHECK (attempt >= 0),
    next_run_at             TEXT,
    input_json              TEXT NOT NULL DEFAULT '{}',
    results_json            TEXT NOT NULL DEFAULT '{}',
    trace_json              TEXT NOT NULL DEFAULT '[]',
    waiting_prompt_json     TEXT,
    resume_payload_json     TEXT,
    last_error              TEXT,
    debug_state_json        TEXT,
    created_at              TEXT NOT NULL,
    updated_at              TEXT NOT NULL
);

INSERT INTO jobs_new (
    id, workflow_id, workflow_name, workflow_snapshot_json, trigger_kind,
    trigger_source, correlation_id, event_depth, ancestor_workflows_json,
    status, current_node_id, attempt, next_run_at, input_json, results_json,
    trace_json, waiting_prompt_json, resume_payload_json, last_error,
    debug_state_json, created_at, updated_at
)
SELECT
    id, workflow_id, workflow_name, workflow_snapshot_json, trigger_kind,
    trigger_source, correlation_id, event_depth, ancestor_workflows_json,
    status, current_node_id, attempt, next_run_at, input_json, results_json,
    trace_json, waiting_prompt_json, resume_payload_json, last_error,
    NULL, created_at, updated_at
FROM jobs;

DROP TABLE jobs;
ALTER TABLE jobs_new RENAME TO jobs;

CREATE INDEX idx_jobs_status_next_run_at ON jobs (status, next_run_at);
CREATE INDEX idx_jobs_correlation_id ON jobs (correlation_id);
CREATE INDEX idx_jobs_workflow_id ON jobs (workflow_id);
