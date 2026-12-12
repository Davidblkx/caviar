-- `for_each` sub-jobs: a parent job waits in `waiting_children` while one child job per
-- array element runs its sub-workflow (`trigger_kind = 'sub_job'`).
--
-- Child side (jobs and job_history): `parent_job_id`, `parent_node_id` (the `for_each`
-- node), `item_index`, and `parent_batch_id`, which tells one spawn apart from a later
-- retry of the same step. `parent_job_id` is plain TEXT with an index (like
-- `correlation_id`), so archiving or dismissing a parent never trips a foreign key.
--
-- Parent side (jobs only): `child_batch_id` is the batch it waits for and
-- `child_error_policy` is `fail_fast` or `collect_all`; both are cleared when the step
-- moves on.
--
-- No foreign key references `jobs` or `job_history`, so rebuilding them to widen their
-- CHECK constraints is lossless.

CREATE TABLE jobs_new (
    id                      TEXT PRIMARY KEY NOT NULL,
    workflow_id             TEXT NOT NULL,
    workflow_name           TEXT NOT NULL,
    workflow_snapshot_json  TEXT NOT NULL,
    trigger_kind            TEXT NOT NULL CHECK (trigger_kind IN ('manual', 'cron', 'event', 'sub_job')),
    trigger_source          TEXT NOT NULL DEFAULT '',
    correlation_id          TEXT NOT NULL,
    event_depth             INTEGER NOT NULL DEFAULT 0 CHECK (event_depth >= 0),
    ancestor_workflows_json TEXT NOT NULL DEFAULT '[]',
    status                  TEXT NOT NULL CHECK (status IN (
                                'ready', 'running', 'waiting_user', 'waiting_retry',
                                'waiting_time', 'waiting_children', 'debug_paused', 'failed')),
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
    parent_job_id           TEXT,
    parent_node_id          TEXT,
    item_index              INTEGER,
    parent_batch_id         TEXT,
    child_batch_id          TEXT,
    child_error_policy      TEXT CHECK (child_error_policy IN ('fail_fast', 'collect_all')),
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
    debug_state_json, created_at, updated_at
FROM jobs;

DROP TABLE jobs;
ALTER TABLE jobs_new RENAME TO jobs;

CREATE INDEX idx_jobs_status_next_run_at ON jobs (status, next_run_at);
CREATE INDEX idx_jobs_correlation_id ON jobs (correlation_id);
CREATE INDEX idx_jobs_workflow_id ON jobs (workflow_id);
CREATE INDEX idx_jobs_parent ON jobs (parent_job_id, parent_node_id);

CREATE TABLE job_history_new (
    id                     TEXT PRIMARY KEY NOT NULL,
    workflow_id            TEXT NOT NULL,
    workflow_name          TEXT NOT NULL,
    trigger_kind           TEXT NOT NULL CHECK (trigger_kind IN ('manual', 'cron', 'event', 'sub_job')),
    trigger_source         TEXT NOT NULL DEFAULT '',
    correlation_id         TEXT NOT NULL,
    status                 TEXT NOT NULL CHECK (status IN ('completed', 'failed', 'cancelled')),
    input_json             TEXT NOT NULL,
    output_json            TEXT NOT NULL DEFAULT 'null',
    trace_json             TEXT NOT NULL DEFAULT '[]',
    last_error             TEXT,
    started_at             TEXT NOT NULL,
    finished_at            TEXT NOT NULL,
    workflow_snapshot_json TEXT NOT NULL DEFAULT '{}',
    results_json           TEXT NOT NULL DEFAULT '{}',
    parent_job_id          TEXT,
    parent_node_id         TEXT,
    item_index             INTEGER,
    parent_batch_id        TEXT
);

INSERT INTO job_history_new (
    id, workflow_id, workflow_name, trigger_kind, trigger_source, correlation_id, status,
    input_json, output_json, trace_json, last_error, started_at, finished_at,
    workflow_snapshot_json, results_json
)
SELECT
    id, workflow_id, workflow_name, trigger_kind, trigger_source, correlation_id, status,
    input_json, output_json, trace_json, last_error, started_at, finished_at,
    workflow_snapshot_json, results_json
FROM job_history;

DROP TABLE job_history;
ALTER TABLE job_history_new RENAME TO job_history;

CREATE INDEX idx_job_history_finished_at ON job_history (finished_at DESC);
CREATE INDEX idx_job_history_workflow_finished ON job_history (workflow_id, finished_at DESC);
CREATE INDEX idx_job_history_correlation_id ON job_history (correlation_id);
CREATE INDEX idx_job_history_parent ON job_history (parent_job_id, parent_node_id);
