-- Initial Caviar SQLite schema (Milestone 1).

CREATE TABLE IF NOT EXISTS queue_jobs (
    id TEXT PRIMARY KEY NOT NULL,
    topic TEXT NOT NULL,
    workflow_name TEXT NOT NULL,
    step_index INTEGER NOT NULL DEFAULT 0,
    current_node_id TEXT NOT NULL,
    status TEXT NOT NULL,
    attempt INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL DEFAULT 5,
    next_run_at INTEGER NOT NULL,
    trigger_source TEXT NOT NULL,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    node_trace_json TEXT NOT NULL DEFAULT '[]',
    last_error TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_queue_jobs_status_next_run
    ON queue_jobs (status, next_run_at, id);

CREATE TABLE IF NOT EXISTS job_history (
    id TEXT PRIMARY KEY NOT NULL,
    topic TEXT NOT NULL,
    workflow_name TEXT NOT NULL,
    status TEXT NOT NULL,
    trigger_source TEXT NOT NULL,
    summary_json TEXT NOT NULL DEFAULT '{}',
    node_trace_json TEXT NOT NULL DEFAULT '[]',
    started_at INTEGER NOT NULL,
    finished_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_job_history_finished_at
    ON job_history (finished_at DESC);

CREATE INDEX IF NOT EXISTS idx_job_history_topic
    ON job_history (topic, finished_at DESC);

CREATE TABLE IF NOT EXISTS trigger_state (
    trigger_id TEXT PRIMARY KEY NOT NULL,
    cursor_json TEXT NOT NULL DEFAULT '{}',
    last_run_at INTEGER,
    last_status TEXT NOT NULL DEFAULT 'idle',
    last_error TEXT
);

CREATE TABLE IF NOT EXISTS processed_events (
    trigger_id TEXT NOT NULL,
    external_id TEXT NOT NULL,
    job_id TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (trigger_id, external_id)
);

CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL,
    user_agent TEXT,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_sessions_expires_at
    ON sessions (expires_at);

CREATE TABLE IF NOT EXISTS api_tokens (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    token_prefix TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at INTEGER,
    revoked_at INTEGER,
    last_used_at INTEGER,
    created_at INTEGER NOT NULL
);
