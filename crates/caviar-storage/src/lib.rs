//! SQLite persistence layer for Caviar (`queue_jobs`, `job_history`,
//! `trigger_state`, `processed_events`, and authentication tables).

pub mod auth;
mod finance;
mod workflows;

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

pub use auth::{ApiTokenRecord, SessionRecord};

use async_trait::async_trait;
use caviar_core::{
    JobHistoryEntry, NewQueueJob, QueueJob, StoreError, TriggerStateRecord, WorkflowStore,
};
use caviar_protocol::{
    HistoryStatus, JobId, JobStatus, NodeTraceEntry, TriggerRunStatus, WorkflowDefinition,
};
use serde_json::Value as JsonValue;
use sqlx::Row;
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteRow,
    SqliteSynchronous,
};
use thiserror::Error;

/// Errors returned while opening or migrating the SQLite database.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("failed to create database parent directory '{path}': {source}")]
    CreateDir {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("SQLite database error: {0}")]
    Sqlx(#[from] sqlx::Error),

    #[error("SQLite migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

/// SQLite-backed implementation of [`WorkflowStore`].
#[derive(Debug, Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
}

impl SqliteStore {
    /// Opens (or creates) a file-backed SQLite database in WAL mode and runs migrations.
    pub async fn connect(db_path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|source| StorageError::CreateDir {
                path: parent.to_path_buf(),
                source,
            })?;
        }

        let options = SqliteConnectOptions::new()
            .filename(db_path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await?;

        sqlx::migrate!("./migrations").run(&pool).await?;
        tracing::info!(path = %db_path.display(), "SQLite store initialized");

        Ok(Self { pool })
    }

    /// Opens an in-memory SQLite database and runs all migrations (ideal for tests).
    pub async fn connect_in_memory() -> Result<Self, StorageError> {
        let options = SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));

        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;

        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    /// Exposes the underlying [`SqlitePool`] for future repositories and integration tests.
    #[must_use]
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Lists historical job executions with optional `topic` and `status` filters.
    pub async fn list_history_filtered(
        &self,
        topic: Option<&str>,
        status: Option<HistoryStatus>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<JobHistoryEntry>, StoreError> {
        let status_str = status.map(HistoryStatus::as_str);
        let rows = sqlx::query(
            "SELECT
                 id, workflow_id, topic, workflow_name, status, trigger_source,
                 summary_json, node_trace_json, started_at, finished_at
             FROM job_history
             WHERE (?1 IS NULL OR topic = ?1 OR workflow_id = ?1)
               AND (?2 IS NULL OR status = ?2)
             ORDER BY finished_at DESC, id DESC
             LIMIT ?3 OFFSET ?4",
        )
        .bind(topic)
        .bind(status_str)
        .bind(i64::from(limit))
        .bind(i64::from(offset))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_history_row).collect()
    }
}

#[async_trait]
impl WorkflowStore for SqliteStore {
    async fn recover_in_flight_jobs(&self, now_ms: i64) -> Result<u64, StoreError> {
        let result = sqlx::query(
            "UPDATE queue_jobs
             SET status = ?1, next_run_at = ?2, updated_at = ?2
             WHERE status = ?3",
        )
        .bind(JobStatus::Pending.as_str())
        .bind(now_ms)
        .bind(JobStatus::Running.as_str())
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(result.rows_affected())
    }

    async fn has_processed_event(
        &self,
        trigger_id: &str,
        external_id: &str,
    ) -> Result<bool, StoreError> {
        let row = sqlx::query(
            "SELECT 1 FROM processed_events WHERE trigger_id = ?1 AND external_id = ?2 LIMIT 1",
        )
        .bind(trigger_id)
        .bind(external_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(row.is_some())
    }

    async fn enqueue_job(&self, job: NewQueueJob) -> Result<bool, StoreError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        let job_id_str = job.id.to_string();

        if let Some(external_id) = &job.external_id {
            let dedup = sqlx::query(
                "INSERT OR IGNORE INTO processed_events (trigger_id, external_id, job_id, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(&job.trigger_source)
            .bind(external_id)
            .bind(&job_id_str)
            .bind(job.created_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;

            if dedup.rows_affected() == 0 {
                tx.rollback().await.map_err(map_sqlx_err)?;
                return Ok(false);
            }
        }

        let metadata_json = serialize_json(&job.metadata)?;
        let max_attempts = i64::from(job.max_attempts);
        let workflow_id = if job.workflow_id.is_empty() {
            &job.topic
        } else {
            &job.workflow_id
        };

        sqlx::query(
            "INSERT INTO queue_jobs (
                id, workflow_id, topic, workflow_name, step_index, current_node_id, status,
                attempt, max_attempts, next_run_at, trigger_source, metadata_json,
                node_trace_json, last_error, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, 0, ?7, ?8, ?9, ?10, '[]', NULL, ?11, ?11)",
        )
        .bind(&job_id_str)
        .bind(workflow_id)
        .bind(&job.topic)
        .bind(&job.workflow_name)
        .bind(&job.current_node_id)
        .bind(JobStatus::Pending.as_str())
        .bind(max_attempts)
        .bind(job.next_run_at_ms)
        .bind(&job.trigger_source)
        .bind(&metadata_json)
        .bind(job.created_at_ms)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(true)
    }

    async fn acquire_next_due_job(&self, now_ms: i64) -> Result<Option<QueueJob>, StoreError> {
        let row = sqlx::query(
            "UPDATE queue_jobs
             SET status = ?1, updated_at = ?2
             WHERE id = (
                 SELECT id FROM queue_jobs
                 WHERE status IN (?3, ?4) AND next_run_at <= ?2
                 ORDER BY next_run_at ASC, id ASC
                 LIMIT 1
             )
             RETURNING
                 id, workflow_id, topic, workflow_name, step_index, current_node_id, status,
                 attempt, max_attempts, next_run_at, trigger_source, metadata_json,
                 node_trace_json, last_error, input_request_json, created_at, updated_at",
        )
        .bind(JobStatus::Running.as_str())
        .bind(now_ms)
        .bind(JobStatus::Pending.as_str())
        .bind(JobStatus::WaitingRetry.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.map(parse_queue_job_row).transpose()
    }

    async fn advance_job_step(
        &self,
        job_id: JobId,
        next_step_index: usize,
        next_node_id: &str,
        next_max_attempts: u32,
        trace: &[NodeTraceEntry],
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let step_index = i64::try_from(next_step_index)
            .map_err(|_| StoreError::CorruptData("step_index overflow".to_string()))?;
        let trace_json = serialize_json(trace)?;

        let result = sqlx::query(
            "UPDATE queue_jobs
             SET step_index = ?1,
                 current_node_id = ?2,
                 status = ?3,
                 attempt = 0,
                 max_attempts = ?4,
                 next_run_at = ?5,
                 node_trace_json = ?6,
                 last_error = NULL,
                 input_request_json = NULL,
                 updated_at = ?5
             WHERE id = ?7",
        )
        .bind(step_index)
        .bind(next_node_id)
        .bind(JobStatus::Pending.as_str())
        .bind(i64::from(next_max_attempts))
        .bind(now_ms)
        .bind(&trace_json)
        .bind(job_id.to_string())
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        if result.rows_affected() == 0 {
            return Err(StoreError::JobNotFound(job_id));
        }
        Ok(())
    }

    async fn schedule_job_retry(
        &self,
        job_id: JobId,
        attempt: u32,
        next_run_at_ms: i64,
        last_error: &str,
        trace: &[NodeTraceEntry],
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let trace_json = serialize_json(trace)?;

        let result = sqlx::query(
            "UPDATE queue_jobs
             SET status = ?1,
                 attempt = ?2,
                 next_run_at = ?3,
                 last_error = ?4,
                 node_trace_json = ?5,
                 updated_at = ?6
             WHERE id = ?7",
        )
        .bind(JobStatus::WaitingRetry.as_str())
        .bind(i64::from(attempt))
        .bind(next_run_at_ms)
        .bind(last_error)
        .bind(&trace_json)
        .bind(now_ms)
        .bind(job_id.to_string())
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        if result.rows_affected() == 0 {
            return Err(StoreError::JobNotFound(job_id));
        }
        Ok(())
    }

    async fn mark_job_waiting_input(
        &self,
        job_id: JobId,
        input_request: &JsonValue,
        trace: &[NodeTraceEntry],
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let request_json = serialize_json(input_request)?;
        let trace_json = serialize_json(trace)?;

        let result = sqlx::query(
            "UPDATE queue_jobs
             SET status = ?1,
                 input_request_json = ?2,
                 node_trace_json = ?3,
                 last_error = NULL,
                 updated_at = ?4
             WHERE id = ?5",
        )
        .bind(JobStatus::WaitingInput.as_str())
        .bind(&request_json)
        .bind(&trace_json)
        .bind(now_ms)
        .bind(job_id.to_string())
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        if result.rows_affected() == 0 {
            return Err(StoreError::JobNotFound(job_id));
        }
        Ok(())
    }

    async fn mark_job_dead_letter(
        &self,
        job_id: JobId,
        last_error: &str,
        trace: &[NodeTraceEntry],
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let trace_json = serialize_json(trace)?;

        let result = sqlx::query(
            "UPDATE queue_jobs
             SET status = ?1,
                 last_error = ?2,
                 node_trace_json = ?3,
                 updated_at = ?4
             WHERE id = ?5",
        )
        .bind(JobStatus::DeadLetter.as_str())
        .bind(last_error)
        .bind(&trace_json)
        .bind(now_ms)
        .bind(job_id.to_string())
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        if result.rows_affected() == 0 {
            return Err(StoreError::JobNotFound(job_id));
        }
        Ok(())
    }

    async fn complete_job(
        &self,
        job: &QueueJob,
        summary: &JsonValue,
        trace: &[NodeTraceEntry],
        finished_at_ms: i64,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        let summary_json = serialize_json(summary)?;
        let trace_json = serialize_json(trace)?;
        let id_str = job.id.to_string();

        let workflow_id = if job.workflow_id.is_empty() {
            &job.topic
        } else {
            &job.workflow_id
        };

        sqlx::query(
            "INSERT INTO job_history (
                id, workflow_id, topic, workflow_name, status, trigger_source,
                summary_json, node_trace_json, started_at, finished_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )
        .bind(&id_str)
        .bind(workflow_id)
        .bind(&job.topic)
        .bind(&job.workflow_name)
        .bind(HistoryStatus::Completed.as_str())
        .bind(&job.trigger_source)
        .bind(&summary_json)
        .bind(&trace_json)
        .bind(job.created_at_ms)
        .bind(finished_at_ms)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        sqlx::query("DELETE FROM queue_jobs WHERE id = ?1")
            .bind(&id_str)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;

        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    async fn retry_dead_letter_job(&self, job_id: JobId, now_ms: i64) -> Result<bool, StoreError> {
        let result = sqlx::query(
            "UPDATE queue_jobs
             SET status = ?1,
                 attempt = 0,
                 next_run_at = ?2,
                 last_error = NULL,
                 input_request_json = NULL,
                 updated_at = ?2
             WHERE id = ?3 AND status = ?4",
        )
        .bind(JobStatus::Pending.as_str())
        .bind(now_ms)
        .bind(job_id.to_string())
        .bind(JobStatus::DeadLetter.as_str())
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(result.rows_affected() > 0)
    }

    async fn cancel_job(
        &self,
        job_id: JobId,
        reason: &str,
        finished_at_ms: i64,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        let id_str = job_id.to_string();

        let existing = sqlx::query(
            "SELECT
                 id, workflow_id, topic, workflow_name, step_index, current_node_id, status,
                 attempt, max_attempts, next_run_at, trigger_source, metadata_json,
                 node_trace_json, last_error, input_request_json, created_at, updated_at
             FROM queue_jobs WHERE id = ?1",
        )
        .bind(&id_str)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        let Some(row) = existing else {
            tx.rollback().await.map_err(map_sqlx_err)?;
            return Ok(false);
        };

        let job = parse_queue_job_row(row)?;
        let summary_json = serialize_json(&serde_json::json!({ "reason": reason }))?;
        let trace_json = serialize_json(&job.node_trace)?;
        let workflow_id = if job.workflow_id.is_empty() {
            &job.topic
        } else {
            &job.workflow_id
        };

        sqlx::query(
            "INSERT INTO job_history (
                id, workflow_id, topic, workflow_name, status, trigger_source,
                summary_json, node_trace_json, started_at, finished_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )
        .bind(&id_str)
        .bind(workflow_id)
        .bind(&job.topic)
        .bind(&job.workflow_name)
        .bind(HistoryStatus::Cancelled.as_str())
        .bind(&job.trigger_source)
        .bind(&summary_json)
        .bind(&trace_json)
        .bind(job.created_at_ms)
        .bind(finished_at_ms)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        sqlx::query("DELETE FROM queue_jobs WHERE id = ?1")
            .bind(&id_str)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;

        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(true)
    }

    async fn get_job(&self, job_id: JobId) -> Result<Option<QueueJob>, StoreError> {
        let row = sqlx::query(
            "SELECT
                 id, workflow_id, topic, workflow_name, step_index, current_node_id, status,
                 attempt, max_attempts, next_run_at, trigger_source, metadata_json,
                 node_trace_json, last_error, input_request_json, created_at, updated_at
             FROM queue_jobs WHERE id = ?1",
        )
        .bind(job_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.map(parse_queue_job_row).transpose()
    }

    async fn list_queue_jobs(&self) -> Result<Vec<QueueJob>, StoreError> {
        let rows = sqlx::query(
            "SELECT
                 id, workflow_id, topic, workflow_name, step_index, current_node_id, status,
                 attempt, max_attempts, next_run_at, trigger_source, metadata_json,
                 node_trace_json, last_error, input_request_json, created_at, updated_at
             FROM queue_jobs
             ORDER BY created_at DESC, id DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_queue_job_row).collect()
    }

    async fn list_history(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<JobHistoryEntry>, StoreError> {
        let rows = sqlx::query(
            "SELECT
                 id, workflow_id, topic, workflow_name, status, trigger_source,
                 summary_json, node_trace_json, started_at, finished_at
             FROM job_history
             ORDER BY finished_at DESC, id DESC
             LIMIT ?1 OFFSET ?2",
        )
        .bind(i64::from(limit))
        .bind(i64::from(offset))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_history_row).collect()
    }

    async fn get_trigger_state(
        &self,
        trigger_id: &str,
    ) -> Result<Option<TriggerStateRecord>, StoreError> {
        let row = sqlx::query(
            "SELECT trigger_id, cursor_json, last_run_at, last_status, last_error
             FROM trigger_state WHERE trigger_id = ?1",
        )
        .bind(trigger_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.map(parse_trigger_state_row).transpose()
    }

    async fn upsert_trigger_state(&self, state: &TriggerStateRecord) -> Result<(), StoreError> {
        let cursor_json = serialize_json(&state.cursor)?;

        sqlx::query(
            "INSERT INTO trigger_state (trigger_id, cursor_json, last_run_at, last_status, last_error)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(trigger_id) DO UPDATE SET
                 cursor_json = excluded.cursor_json,
                 last_run_at = excluded.last_run_at,
                 last_status = excluded.last_status,
                 last_error = excluded.last_error",
        )
        .bind(&state.trigger_id)
        .bind(&cursor_json)
        .bind(state.last_run_at_ms)
        .bind(state.last_status.as_str())
        .bind(&state.last_error)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(())
    }

    async fn list_trigger_states(&self) -> Result<Vec<TriggerStateRecord>, StoreError> {
        let rows = sqlx::query(
            "SELECT trigger_id, cursor_json, last_run_at, last_status, last_error
             FROM trigger_state
             ORDER BY trigger_id ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_trigger_state_row).collect()
    }

    async fn list_workflows(&self) -> Result<Vec<WorkflowDefinition>, StoreError> {
        workflows::list_workflows(&self.pool).await
    }

    async fn get_workflow(
        &self,
        workflow_id: &str,
    ) -> Result<Option<WorkflowDefinition>, StoreError> {
        workflows::get_workflow(&self.pool, workflow_id).await
    }

    async fn create_workflow(
        &self,
        workflow: &WorkflowDefinition,
    ) -> Result<WorkflowDefinition, StoreError> {
        workflows::create_workflow(&self.pool, workflow).await
    }

    async fn update_workflow(
        &self,
        workflow: &WorkflowDefinition,
    ) -> Result<WorkflowDefinition, StoreError> {
        workflows::update_workflow(&self.pool, workflow).await
    }

    async fn delete_workflow(&self, workflow_id: &str) -> Result<bool, StoreError> {
        workflows::delete_workflow(&self.pool, workflow_id).await
    }
}

pub(crate) fn map_sqlx_err(err: sqlx::Error) -> StoreError {
    StoreError::Backend(err.to_string())
}

pub(crate) fn serialize_json<T: serde::Serialize + ?Sized>(
    value: &T,
) -> Result<String, StoreError> {
    serde_json::to_string(value).map_err(|err| StoreError::CorruptData(err.to_string()))
}

fn parse_queue_job_row(row: SqliteRow) -> Result<QueueJob, StoreError> {
    let id_str: String = row.try_get("id").map_err(map_sqlx_err)?;
    let id = JobId::from_str(&id_str)
        .map_err(|err| StoreError::CorruptData(format!("invalid job id '{id_str}': {err}")))?;

    let status_str: String = row.try_get("status").map_err(map_sqlx_err)?;
    let status = JobStatus::from_str(&status_str).map_err(StoreError::CorruptData)?;

    let step_index_raw: i64 = row.try_get("step_index").map_err(map_sqlx_err)?;
    let step_index = usize::try_from(step_index_raw)
        .map_err(|_| StoreError::CorruptData(format!("negative step_index {step_index_raw}")))?;

    let attempt_raw: i64 = row.try_get("attempt").map_err(map_sqlx_err)?;
    let attempt = u32::try_from(attempt_raw)
        .map_err(|_| StoreError::CorruptData(format!("invalid attempt {attempt_raw}")))?;

    let max_attempts_raw: i64 = row.try_get("max_attempts").map_err(map_sqlx_err)?;
    let max_attempts = u32::try_from(max_attempts_raw)
        .map_err(|_| StoreError::CorruptData(format!("invalid max_attempts {max_attempts_raw}")))?;

    let metadata_str: String = row.try_get("metadata_json").map_err(map_sqlx_err)?;
    let metadata: JsonValue = serde_json::from_str(&metadata_str)
        .map_err(|err| StoreError::CorruptData(format!("invalid metadata_json: {err}")))?;

    let trace_str: String = row.try_get("node_trace_json").map_err(map_sqlx_err)?;
    let node_trace: Vec<NodeTraceEntry> = serde_json::from_str(&trace_str)
        .map_err(|err| StoreError::CorruptData(format!("invalid node_trace_json: {err}")))?;

    let topic: String = row.try_get("topic").map_err(map_sqlx_err)?;
    let workflow_id: String = row.try_get("workflow_id").map_err(map_sqlx_err)?;
    let workflow_id = if workflow_id.is_empty() {
        topic.clone()
    } else {
        workflow_id
    };

    let input_request_raw: Option<String> =
        row.try_get("input_request_json").map_err(map_sqlx_err)?;
    let input_request = match input_request_raw {
        Some(raw) if !raw.trim().is_empty() => Some(serde_json::from_str(&raw).map_err(|err| {
            StoreError::CorruptData(format!("invalid input_request_json: {err}"))
        })?),
        _ => None,
    };

    Ok(QueueJob {
        id,
        workflow_id,
        topic,
        workflow_name: row.try_get("workflow_name").map_err(map_sqlx_err)?,
        step_index,
        current_node_id: row.try_get("current_node_id").map_err(map_sqlx_err)?,
        status,
        attempt,
        max_attempts,
        next_run_at_ms: row.try_get("next_run_at").map_err(map_sqlx_err)?,
        trigger_source: row.try_get("trigger_source").map_err(map_sqlx_err)?,
        metadata,
        node_trace,
        last_error: row.try_get("last_error").map_err(map_sqlx_err)?,
        input_request,
        created_at_ms: row.try_get("created_at").map_err(map_sqlx_err)?,
        updated_at_ms: row.try_get("updated_at").map_err(map_sqlx_err)?,
    })
}

fn parse_history_row(row: SqliteRow) -> Result<JobHistoryEntry, StoreError> {
    let id_str: String = row.try_get("id").map_err(map_sqlx_err)?;
    let id = JobId::from_str(&id_str)
        .map_err(|err| StoreError::CorruptData(format!("invalid history id '{id_str}': {err}")))?;

    let status_str: String = row.try_get("status").map_err(map_sqlx_err)?;
    let status = HistoryStatus::from_str(&status_str).map_err(StoreError::CorruptData)?;

    let summary_str: String = row.try_get("summary_json").map_err(map_sqlx_err)?;
    let summary: JsonValue = serde_json::from_str(&summary_str)
        .map_err(|err| StoreError::CorruptData(format!("invalid summary_json: {err}")))?;

    let trace_str: String = row.try_get("node_trace_json").map_err(map_sqlx_err)?;
    let node_trace: Vec<NodeTraceEntry> = serde_json::from_str(&trace_str)
        .map_err(|err| StoreError::CorruptData(format!("invalid node_trace_json: {err}")))?;

    let topic: String = row.try_get("topic").map_err(map_sqlx_err)?;
    let workflow_id: String = row.try_get("workflow_id").map_err(map_sqlx_err)?;
    let workflow_id = if workflow_id.is_empty() {
        topic.clone()
    } else {
        workflow_id
    };

    Ok(JobHistoryEntry {
        id,
        workflow_id,
        topic,
        workflow_name: row.try_get("workflow_name").map_err(map_sqlx_err)?,
        status,
        trigger_source: row.try_get("trigger_source").map_err(map_sqlx_err)?,
        summary,
        node_trace,
        started_at_ms: row.try_get("started_at").map_err(map_sqlx_err)?,
        finished_at_ms: row.try_get("finished_at").map_err(map_sqlx_err)?,
    })
}

fn parse_trigger_state_row(row: SqliteRow) -> Result<TriggerStateRecord, StoreError> {
    let cursor_str: String = row.try_get("cursor_json").map_err(map_sqlx_err)?;
    let cursor: JsonValue = serde_json::from_str(&cursor_str)
        .map_err(|err| StoreError::CorruptData(format!("invalid cursor_json: {err}")))?;

    let status_str: String = row.try_get("last_status").map_err(map_sqlx_err)?;
    let last_status = TriggerRunStatus::from_str(&status_str).map_err(StoreError::CorruptData)?;

    Ok(TriggerStateRecord {
        trigger_id: row.try_get("trigger_id").map_err(map_sqlx_err)?,
        cursor,
        last_run_at_ms: row.try_get("last_run_at").map_err(map_sqlx_err)?,
        last_status,
        last_error: row.try_get("last_error").map_err(map_sqlx_err)?,
    })
}
