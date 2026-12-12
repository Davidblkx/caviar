//! `jobs` (live work queue) and `job_history` (finished jobs).
//!
//! Functions ending in `_in_tx` take a connection so the caller can commit a job change
//! together with events it dispatched (and, later, domain mutations) atomically.

use caviar_protocol::jobs::{HistoryStatus, JobStatus, TriggerKind};
use chrono::{DateTime, Utc};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::time::{fmt_ts, now, parse_opt_ts, parse_ts, parse_uuid};
use crate::{SqlitePool, StorageError};

/// Link from a `for_each` child job to the parent step that spawned it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildLink {
    pub parent_job_id: Uuid,
    /// The parent's `for_each` node.
    pub parent_node_id: String,
    /// Position of the element this child handles.
    pub item_index: i64,
    /// One spawn of the step (a retry of the step spawns a new batch).
    pub batch_id: Uuid,
}

/// State of a child job, for collecting a batch.
#[derive(Debug, Clone, PartialEq)]
pub enum ChildState {
    /// Still queued, running or waiting.
    Active,
    /// Archived as completed with this output (JSON).
    Completed(String),
    /// Failed (in the dead-letter queue or archived) with this error.
    Failed(String),
    /// Archived as cancelled.
    Cancelled(String),
}

/// A child job for listing (`GET /jobs/{id}/children`).
#[derive(Debug, Clone, PartialEq)]
pub struct ChildSummary {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub link: ChildLink,
    pub status: String,
    pub live: bool,
    pub last_error: Option<String>,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

/// One child job of a batch.
#[derive(Debug, Clone, PartialEq)]
pub struct ChildRecord {
    pub id: Uuid,
    pub item_index: i64,
    pub state: ChildState,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewJob {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub workflow_snapshot_json: String,
    pub trigger_kind: TriggerKind,
    pub trigger_source: String,
    pub correlation_id: Uuid,
    pub event_depth: u32,
    pub entry_node_id: String,
    pub input_json: String,
    /// Workflows of the event chain that led here (root first, excluding this one).
    pub ancestor_workflow_ids: Vec<Uuid>,
    /// Present only for interactive Studio debug jobs (`None` for production jobs).
    pub debug_state_json: Option<String>,
    /// Set for `for_each` child jobs.
    pub parent: Option<ChildLink>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JobRecord {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub workflow_snapshot_json: String,
    pub trigger_kind: TriggerKind,
    pub trigger_source: String,
    pub correlation_id: Uuid,
    pub event_depth: u32,
    pub ancestor_workflow_ids: Vec<Uuid>,
    pub status: JobStatus,
    pub current_node_id: String,
    pub attempt: u32,
    pub next_run_at: Option<DateTime<Utc>>,
    pub input_json: String,
    pub results_json: String,
    pub trace_json: String,
    pub waiting_prompt_json: Option<String>,
    pub resume_payload_json: Option<String>,
    pub last_error: Option<String>,
    pub debug_state_json: Option<String>,
    /// Set for `for_each` child jobs.
    pub parent: Option<ChildLink>,
    /// While `waiting_children`: the batch of child jobs this job waits for.
    pub child_batch_id: Option<Uuid>,
    /// While `waiting_children`: `fail_fast` or `collect_all`.
    pub child_error_policy: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl JobRecord {
    /// True when this job is an interactive Studio debug session (never archived to history).
    pub fn is_debug(&self) -> bool {
        self.debug_state_json.is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRecord {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub trigger_kind: TriggerKind,
    pub trigger_source: String,
    pub correlation_id: Uuid,
    pub status: HistoryStatus,
    pub input_json: String,
    pub output_json: String,
    pub trace_json: String,
    /// The workflow graph the job ran (`{}` for jobs archived before it was kept).
    pub workflow_snapshot_json: String,
    /// Node id → last `{ branch, value }` (`{}` for jobs archived before it was kept).
    pub results_json: String,
    pub last_error: Option<String>,
    /// Set for `for_each` child jobs.
    pub parent: Option<ChildLink>,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct JobFilter {
    pub status: Option<JobStatus>,
    pub workflow_id: Option<Uuid>,
    pub limit: Option<u32>,
    pub offset: u32,
}

#[derive(Debug, Clone, Default)]
pub struct HistoryFilter {
    pub status: Option<HistoryStatus>,
    pub workflow_id: Option<Uuid>,
    pub limit: Option<u32>,
    pub offset: u32,
}

const DEFAULT_PAGE: u32 = 50;
const MAX_PAGE: u32 = 500;

const JOB_COLUMNS: &str = "id, workflow_id, workflow_name, workflow_snapshot_json, trigger_kind, \
    trigger_source, correlation_id, event_depth, ancestor_workflows_json, status, current_node_id, \
    attempt, next_run_at, \
    input_json, results_json, trace_json, waiting_prompt_json, resume_payload_json, last_error, \
    debug_state_json, parent_job_id, parent_node_id, item_index, parent_batch_id, child_batch_id, \
    child_error_policy, created_at, updated_at";

const HISTORY_COLUMNS: &str = "id, workflow_id, workflow_name, trigger_kind, trigger_source, \
    correlation_id, status, input_json, output_json, trace_json, workflow_snapshot_json, results_json, \
    last_error, parent_job_id, parent_node_id, item_index, parent_batch_id, started_at, finished_at";

fn parse_enum<T: std::str::FromStr<Err = String>>(
    column: &'static str,
    value: &str,
) -> Result<T, StorageError> {
    value.parse().map_err(|e| StorageError::corrupt(column, e))
}

fn non_negative(column: &'static str, value: i64) -> Result<u32, StorageError> {
    u32::try_from(value).map_err(|e| StorageError::corrupt(column, e))
}

fn opt_uuid(column: &'static str, value: Option<String>) -> Result<Option<Uuid>, StorageError> {
    value.map(|v| parse_uuid(column, &v)).transpose()
}

fn child_link_from_row(
    row: &SqliteRow,
    table: &'static str,
) -> Result<Option<ChildLink>, StorageError> {
    let parent_job_id = opt_uuid(table, row.try_get("parent_job_id")?)?;
    let batch_id = opt_uuid(table, row.try_get("parent_batch_id")?)?;
    Ok(match (parent_job_id, batch_id) {
        (Some(parent_job_id), Some(batch_id)) => Some(ChildLink {
            parent_job_id,
            parent_node_id: row
                .try_get::<Option<String>, _>("parent_node_id")?
                .unwrap_or_default(),
            item_index: row.try_get::<Option<i64>, _>("item_index")?.unwrap_or(0),
            batch_id,
        }),
        _ => None,
    })
}

fn job_from_row(row: &SqliteRow) -> Result<JobRecord, StorageError> {
    Ok(JobRecord {
        id: parse_uuid("jobs.id", row.try_get("id")?)?,
        workflow_id: parse_uuid("jobs.workflow_id", row.try_get("workflow_id")?)?,
        workflow_name: row.try_get("workflow_name")?,
        workflow_snapshot_json: row.try_get("workflow_snapshot_json")?,
        trigger_kind: parse_enum("jobs.trigger_kind", row.try_get("trigger_kind")?)?,
        trigger_source: row.try_get("trigger_source")?,
        correlation_id: parse_uuid("jobs.correlation_id", row.try_get("correlation_id")?)?,
        event_depth: non_negative("jobs.event_depth", row.try_get("event_depth")?)?,
        ancestor_workflow_ids: serde_json::from_str(row.try_get("ancestor_workflows_json")?)
            .map_err(|e| StorageError::corrupt("jobs.ancestor_workflows_json", e))?,
        status: parse_enum("jobs.status", row.try_get("status")?)?,
        current_node_id: row.try_get("current_node_id")?,
        attempt: non_negative("jobs.attempt", row.try_get("attempt")?)?,
        next_run_at: parse_opt_ts("jobs.next_run_at", row.try_get("next_run_at")?)?,
        input_json: row.try_get("input_json")?,
        results_json: row.try_get("results_json")?,
        trace_json: row.try_get("trace_json")?,
        waiting_prompt_json: row.try_get("waiting_prompt_json")?,
        resume_payload_json: row.try_get("resume_payload_json")?,
        last_error: row.try_get("last_error")?,
        debug_state_json: row.try_get("debug_state_json")?,
        parent: child_link_from_row(row, "jobs.parent_job_id")?,
        child_batch_id: opt_uuid("jobs.child_batch_id", row.try_get("child_batch_id")?)?,
        child_error_policy: row.try_get("child_error_policy")?,
        created_at: parse_ts("jobs.created_at", row.try_get("created_at")?)?,
        updated_at: parse_ts("jobs.updated_at", row.try_get("updated_at")?)?,
    })
}

fn history_from_row(row: &SqliteRow) -> Result<HistoryRecord, StorageError> {
    Ok(HistoryRecord {
        id: parse_uuid("job_history.id", row.try_get("id")?)?,
        workflow_id: parse_uuid("job_history.workflow_id", row.try_get("workflow_id")?)?,
        workflow_name: row.try_get("workflow_name")?,
        trigger_kind: parse_enum("job_history.trigger_kind", row.try_get("trigger_kind")?)?,
        trigger_source: row.try_get("trigger_source")?,
        correlation_id: parse_uuid("job_history.correlation_id", row.try_get("correlation_id")?)?,
        status: parse_enum("job_history.status", row.try_get("status")?)?,
        input_json: row.try_get("input_json")?,
        output_json: row.try_get("output_json")?,
        trace_json: row.try_get("trace_json")?,
        workflow_snapshot_json: row.try_get("workflow_snapshot_json")?,
        results_json: row.try_get("results_json")?,
        last_error: row.try_get("last_error")?,
        parent: child_link_from_row(row, "job_history.parent_job_id")?,
        started_at: parse_ts("job_history.started_at", row.try_get("started_at")?)?,
        finished_at: parse_ts("job_history.finished_at", row.try_get("finished_at")?)?,
    })
}

fn page(limit: Option<u32>) -> i64 {
    i64::from(limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE))
}

#[derive(Debug, Clone)]
pub struct JobRepo {
    pool: SqlitePool,
}

impl JobRepo {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    // ----- inside a caller's transaction -----

    /// Inserts a `ready` job starting at its entry node.
    pub async fn insert_in_tx(
        conn: &mut SqliteConnection,
        job: &NewJob,
    ) -> Result<(), StorageError> {
        let ts = fmt_ts(now());
        sqlx::query(
            "INSERT INTO jobs (id, workflow_id, workflow_name, workflow_snapshot_json, trigger_kind,
                               trigger_source, correlation_id, event_depth, ancestor_workflows_json,
                               status, current_node_id, attempt, input_json, debug_state_json,
                               parent_job_id, parent_node_id, item_index, parent_batch_id,
                               created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'ready', ?, 0, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(job.id.to_string())
        .bind(job.workflow_id.to_string())
        .bind(&job.workflow_name)
        .bind(&job.workflow_snapshot_json)
        .bind(job.trigger_kind.as_str())
        .bind(&job.trigger_source)
        .bind(job.correlation_id.to_string())
        .bind(i64::from(job.event_depth))
        .bind(
            serde_json::to_string(&job.ancestor_workflow_ids)
                .map_err(|e| StorageError::corrupt("jobs.ancestor_workflows_json", e))?,
        )
        .bind(&job.entry_node_id)
        .bind(&job.input_json)
        .bind(&job.debug_state_json)
        .bind(job.parent.as_ref().map(|p| p.parent_job_id.to_string()))
        .bind(job.parent.as_ref().map(|p| p.parent_node_id.as_str()))
        .bind(job.parent.as_ref().map(|p| p.item_index))
        .bind(job.parent.as_ref().map(|p| p.batch_id.to_string()))
        .bind(&ts)
        .bind(&ts)
        .execute(&mut *conn)
        .await?;
        Ok(())
    }

    /// Moves a running job to `next_node_id` as a fresh `ready` step. Clears any retry,
    /// prompt and resume state. Like every step-result write, it only applies while the
    /// job is still `running` (returns `false` if it was cancelled meanwhile).
    pub async fn update_step_in_tx(
        conn: &mut SqliteConnection,
        id: Uuid,
        next_node_id: &str,
        results_json: &str,
        trace_json: &str,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'ready', current_node_id = ?, attempt = 0, next_run_at = NULL,
                    results_json = ?, trace_json = ?, waiting_prompt_json = NULL, child_batch_id = NULL, child_error_policy = NULL,
                    resume_payload_json = NULL, last_error = NULL, updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(next_node_id)
        .bind(results_json)
        .bind(trace_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Advances a running debug job while also persisting its updated `debug_state_json`.
    pub async fn update_debug_step_in_tx(
        conn: &mut SqliteConnection,
        id: Uuid,
        next_node_id: &str,
        results_json: &str,
        trace_json: &str,
        debug_state_json: &str,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'ready', current_node_id = ?, attempt = 0, next_run_at = NULL,
                    results_json = ?, trace_json = ?, debug_state_json = ?, child_batch_id = NULL, child_error_policy = NULL,
                    waiting_prompt_json = NULL, resume_payload_json = NULL, last_error = NULL,
                    updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(next_node_id)
        .bind(results_json)
        .bind(trace_json)
        .bind(debug_state_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Pauses a running debug job at `paused_node_id` so the Studio can inspect its output
    /// before continuing.
    pub async fn set_debug_paused_in_tx(
        conn: &mut SqliteConnection,
        id: Uuid,
        paused_node_id: &str,
        results_json: &str,
        trace_json: &str,
        debug_state_json: &str,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'debug_paused', current_node_id = ?, attempt = 0, child_batch_id = NULL, child_error_policy = NULL,
                    next_run_at = NULL, results_json = ?, trace_json = ?, debug_state_json = ?,
                    waiting_prompt_json = NULL, resume_payload_json = NULL, last_error = NULL,
                    updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(paused_node_id)
        .bind(results_json)
        .bind(trace_json)
        .bind(debug_state_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Pauses a job for a person. The previous resume payload is consumed.
    pub async fn set_waiting_user_in_tx(
        conn: &mut SqliteConnection,
        id: Uuid,
        prompt_json: &str,
        trace_json: &str,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'waiting_user', waiting_prompt_json = ?, trace_json = ?,
                    resume_payload_json = NULL, attempt = 0, next_run_at = NULL, last_error = NULL,
                    updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(prompt_json)
        .bind(trace_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Moves a job to the dead-letter queue.
    pub async fn set_failed_in_tx(
        conn: &mut SqliteConnection,
        id: Uuid,
        last_error: &str,
        trace_json: &str,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'failed', last_error = ?, trace_json = ?, next_run_at = NULL, child_batch_id = NULL, child_error_policy = NULL,
                    resume_payload_json = NULL, updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(last_error)
        .bind(trace_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Marks a running debug job as `failed` while persisting its updated `debug_state_json`.
    pub async fn set_debug_failed_in_tx(
        conn: &mut SqliteConnection,
        id: Uuid,
        last_error: &str,
        trace_json: &str,
        debug_state_json: &str,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'failed', last_error = ?, trace_json = ?,
                    debug_state_json = ?, child_batch_id = NULL, child_error_policy = NULL, next_run_at = NULL, resume_payload_json = NULL,
                    updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(last_error)
        .bind(trace_json)
        .bind(debug_state_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Copies a job into `job_history` with its final state and deletes it from `jobs`,
    /// only if it is currently `from_status`. Returns whether it was archived.
    pub async fn archive_to_history_in_tx(
        conn: &mut SqliteConnection,
        id: Uuid,
        from_status: JobStatus,
        final_status: HistoryStatus,
        output_json: &str,
        trace_json: &str,
        last_error: Option<&str>,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "INSERT INTO job_history (id, workflow_id, workflow_name, trigger_kind, trigger_source,
                                      correlation_id, status, input_json, output_json, trace_json,
                                      workflow_snapshot_json, results_json,
                                      last_error, parent_job_id, parent_node_id, item_index,
                                      parent_batch_id, started_at, finished_at)
             SELECT id, workflow_id, workflow_name, trigger_kind, trigger_source, correlation_id,
                    ?, input_json, ?, ?, workflow_snapshot_json, results_json, ?,
                    parent_job_id, parent_node_id, item_index, parent_batch_id, created_at, ?
             FROM jobs WHERE id = ? AND status = ?",
        )
        .bind(final_status.as_str())
        .bind(output_json)
        .bind(trace_json)
        .bind(last_error)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .bind(from_status.as_str())
        .execute(&mut *conn)
        .await?;
        if res.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query("DELETE FROM jobs WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *conn)
            .await?;
        Ok(true)
    }

    /// Reads a job inside a transaction.
    pub async fn get_in_tx(
        conn: &mut SqliteConnection,
        id: Uuid,
    ) -> Result<Option<JobRecord>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {JOB_COLUMNS} FROM jobs WHERE id = ?"
        )))
        .bind(id.to_string())
        .fetch_optional(&mut *conn)
        .await?;
        row.map(|r| job_from_row(&r)).transpose()
    }

    /// Parks a running job until the child batch `batch_id` is done.
    pub async fn set_waiting_children_in_tx(
        conn: &mut SqliteConnection,
        id: Uuid,
        batch_id: Uuid,
        error_policy: &str,
        trace_json: &str,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'waiting_children', child_batch_id = ?,
                    child_error_policy = ?, trace_json = ?, attempt = 0, next_run_at = NULL,
                    resume_payload_json = NULL, waiting_prompt_json = NULL, last_error = NULL,
                    updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(batch_id.to_string())
        .bind(error_policy)
        .bind(trace_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Makes a parent waiting for `batch_id` runnable again (its step then collects the
    /// children). `false` if it is not waiting for that batch.
    pub async fn requeue_parent_in_tx(
        conn: &mut SqliteConnection,
        id: Uuid,
        batch_id: Uuid,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'ready', updated_at = ?
             WHERE id = ? AND status = 'waiting_children' AND child_batch_id = ?",
        )
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .bind(batch_id.to_string())
        .execute(&mut *conn)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Every child of a batch, live or archived, by `item_index`.
    pub async fn list_children_in_tx(
        conn: &mut SqliteConnection,
        parent_job_id: Uuid,
        batch_id: Uuid,
    ) -> Result<Vec<ChildRecord>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, item_index, status, NULL AS output_json, last_error FROM jobs
              WHERE parent_job_id = ?1 AND parent_batch_id = ?2
             UNION ALL
             SELECT id, item_index, status, output_json, last_error FROM job_history
              WHERE parent_job_id = ?1 AND parent_batch_id = ?2
             ORDER BY item_index, id",
        )
        .bind(parent_job_id.to_string())
        .bind(batch_id.to_string())
        .fetch_all(&mut *conn)
        .await?;
        rows.iter()
            .map(|row| {
                let status: String = row.try_get("status")?;
                let error = || -> Result<String, StorageError> {
                    Ok(row
                        .try_get::<Option<String>, _>("last_error")?
                        .unwrap_or_else(|| status.clone()))
                };
                let state = match status.as_str() {
                    "completed" => ChildState::Completed(
                        row.try_get::<Option<String>, _>("output_json")?
                            .unwrap_or_else(|| "null".into()),
                    ),
                    "failed" => ChildState::Failed(error()?),
                    "cancelled" => ChildState::Cancelled(error()?),
                    _ => ChildState::Active,
                };
                Ok(ChildRecord {
                    id: parse_uuid("jobs.id", row.try_get("id")?)?,
                    item_index: row.try_get::<Option<i64>, _>("item_index")?.unwrap_or(0),
                    state,
                })
            })
            .collect()
    }

    /// Live child jobs of `parent_job_id` that have not failed (optionally of one batch).
    pub async fn active_children_in_tx(
        conn: &mut SqliteConnection,
        parent_job_id: Uuid,
        batch_id: Option<Uuid>,
    ) -> Result<Vec<JobRecord>, StorageError> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {JOB_COLUMNS} FROM jobs
             WHERE parent_job_id = ?1 AND status != 'failed'
               AND (?2 IS NULL OR parent_batch_id = ?2)
             ORDER BY item_index, id"
        )))
        .bind(parent_job_id.to_string())
        .bind(batch_id.map(|b| b.to_string()))
        .fetch_all(&mut *conn)
        .await?;
        rows.iter().map(job_from_row).collect()
    }

    // ----- standalone -----

    /// Inserts a job and returns it as stored; the read shares the insert's
    /// transaction, so a worker cannot claim or finish the job in between.
    pub async fn insert(&self, job: &NewJob) -> Result<JobRecord, StorageError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        Self::insert_in_tx(&mut tx, job).await?;
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {JOB_COLUMNS} FROM jobs WHERE id = ?"
        )))
        .bind(job.id.to_string())
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        job_from_row(&row)
    }

    /// Crash recovery: jobs left `running` by a previous process run their step again.
    pub async fn reset_running_to_ready(&self) -> Result<u64, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'ready', next_run_at = NULL, updated_at = ?
             WHERE status = 'running'",
        )
        .bind(fmt_ts(now()))
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected())
    }

    /// Atomically claims the next runnable job (oldest first): `ready`, or
    /// `waiting_retry`/`waiting_time` whose `next_run_at` has passed.
    pub async fn claim_next_ready(
        &self,
        at: DateTime<Utc>,
    ) -> Result<Option<JobRecord>, StorageError> {
        let at = fmt_ts(at);
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE jobs SET status = 'running', next_run_at = NULL, updated_at = ?1
             WHERE id = (
                 SELECT id FROM jobs
                 WHERE status = 'ready'
                    OR (status IN ('waiting_retry', 'waiting_time') AND next_run_at <= ?1)
                 ORDER BY COALESCE(next_run_at, updated_at), id
                 LIMIT 1)
             RETURNING {JOB_COLUMNS}"
        )))
        .bind(at)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| job_from_row(&r)).transpose()
    }

    /// Earliest `next_run_at` among jobs waiting for a retry or a timer.
    pub async fn next_due_at(&self) -> Result<Option<DateTime<Utc>>, StorageError> {
        let next: Option<String> = sqlx::query_scalar(
            "SELECT MIN(next_run_at) FROM jobs
             WHERE status IN ('waiting_retry', 'waiting_time') AND next_run_at IS NOT NULL",
        )
        .fetch_one(&self.pool)
        .await?;
        parse_opt_ts("jobs.next_run_at", next)
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<JobRecord>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {JOB_COLUMNS} FROM jobs WHERE id = ?"
        )))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| job_from_row(&r)).transpose()
    }

    /// Operational jobs, newest first. Debug sessions are excluded.
    pub async fn list(&self, filter: &JobFilter) -> Result<Vec<JobRecord>, StorageError> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {JOB_COLUMNS} FROM jobs
             WHERE debug_state_json IS NULL
               AND (?1 IS NULL OR status = ?1) AND (?2 IS NULL OR workflow_id = ?2)
             ORDER BY created_at DESC, id DESC
             LIMIT ?3 OFFSET ?4"
        )))
        .bind(filter.status.map(|s| s.as_str()))
        .bind(filter.workflow_id.map(|id| id.to_string()))
        .bind(page(filter.limit))
        .bind(i64::from(filter.offset))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(job_from_row).collect()
    }

    /// Ids of every job still in `jobs` (their workspaces must not be swept).
    pub async fn list_ids(&self) -> Result<Vec<Uuid>, StorageError> {
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM jobs")
            .fetch_all(&self.pool)
            .await?;
        ids.into_iter()
            .map(|id| parse_uuid("jobs.id", &id))
            .collect()
    }

    /// Operational jobs waiting for a person (excludes Studio debug sessions).
    pub async fn count_waiting_user(&self) -> Result<i64, StorageError> {
        Ok(sqlx::query_scalar(
            "SELECT COUNT(*) FROM jobs WHERE status = 'waiting_user' AND debug_state_json IS NULL",
        )
        .fetch_one(&self.pool)
        .await?)
    }

    /// Resumes a paused (or failed) debug job with optional hot-swapped workflow snapshot,
    /// updated results (e.g. cleared for rerun), and updated debug state.
    pub async fn advance_debug_job(
        &self,
        id: Uuid,
        next_node_id: &str,
        snapshot_json: &str,
        results_json: &str,
        debug_state_json: &str,
    ) -> Result<Option<JobRecord>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE jobs SET status = 'ready', current_node_id = ?, workflow_snapshot_json = ?, child_batch_id = NULL, child_error_policy = NULL,
                    results_json = ?, debug_state_json = ?, attempt = 0, next_run_at = NULL,
                    waiting_prompt_json = NULL, resume_payload_json = NULL, last_error = NULL,
                    updated_at = ?
             WHERE id = ? AND debug_state_json IS NOT NULL
               AND status IN ('debug_paused', 'failed')
             RETURNING {JOB_COLUMNS}"
        )))
        .bind(next_node_id)
        .bind(snapshot_json)
        .bind(results_json)
        .bind(debug_state_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| job_from_row(&r)).transpose()
    }

    /// Removes a debug job directly without writing to `job_history`.
    pub async fn delete_debug_job(&self, id: Uuid) -> Result<bool, StorageError> {
        let res = sqlx::query("DELETE FROM jobs WHERE id = ? AND debug_state_json IS NOT NULL")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Deletes abandoned debug jobs older than `before` and returns their ids for workspace cleanup.
    pub async fn delete_stale_debug_jobs(
        &self,
        before: DateTime<Utc>,
    ) -> Result<Vec<Uuid>, StorageError> {
        let ids: Vec<String> = sqlx::query_scalar(
            "DELETE FROM jobs
             WHERE debug_state_json IS NOT NULL AND updated_at < ?
             RETURNING id",
        )
        .bind(fmt_ts(before))
        .fetch_all(&self.pool)
        .await?;
        ids.into_iter()
            .map(|id| parse_uuid("jobs.id", &id))
            .collect()
    }

    /// Schedules another attempt of the current step.
    pub async fn set_waiting_retry(
        &self,
        id: Uuid,
        attempt: u32,
        next_run_at: DateTime<Utc>,
        last_error: &str,
        trace_json: &str,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'waiting_retry', attempt = ?, next_run_at = ?, last_error = ?,
                    trace_json = ?, updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(i64::from(attempt))
        .bind(fmt_ts(next_run_at))
        .bind(last_error)
        .bind(trace_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Sleeps until `wake_at`, then continues at `next_node_id`.
    pub async fn set_waiting_time(
        &self,
        id: Uuid,
        wake_at: DateTime<Utc>,
        next_node_id: &str,
        results_json: &str,
        trace_json: &str,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'waiting_time', next_run_at = ?, current_node_id = ?,
                    results_json = ?, trace_json = ?, attempt = 0, resume_payload_json = NULL,
                    waiting_prompt_json = NULL, last_error = NULL, updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(fmt_ts(wake_at))
        .bind(next_node_id)
        .bind(results_json)
        .bind(trace_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Hands a person's response to a `waiting_user` job and makes it runnable. `false` if
    /// the job is not waiting for a person.
    pub async fn resume_waiting_user(
        &self,
        id: Uuid,
        resume_payload_json: &str,
    ) -> Result<Option<JobRecord>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE jobs SET status = 'ready', resume_payload_json = ?, waiting_prompt_json = NULL,
                    updated_at = ?
             WHERE id = ? AND status = 'waiting_user'
             RETURNING {JOB_COLUMNS}"
        )))
        .bind(resume_payload_json)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| job_from_row(&r)).transpose()
    }

    /// DLQ retry from the failed step with the job's original snapshot.
    pub async fn retry_failed_step(&self, id: Uuid) -> Result<Option<JobRecord>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE jobs SET status = 'ready', attempt = 0, last_error = NULL, next_run_at = NULL,
                    updated_at = ?
             WHERE id = ? AND status = 'failed'
             RETURNING {JOB_COLUMNS}"
        )))
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| job_from_row(&r)).transpose()
    }

    /// DLQ retry from the entry node of the workflow's latest definition.
    pub async fn restart_failed_on_latest(
        &self,
        id: Uuid,
        workflow_name: &str,
        latest_snapshot_json: &str,
        entry_node_id: &str,
    ) -> Result<Option<JobRecord>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE jobs SET status = 'ready', workflow_name = ?, workflow_snapshot_json = ?, child_batch_id = NULL, child_error_policy = NULL,
                    current_node_id = ?, results_json = '{{}}', trace_json = '[]', attempt = 0,
                    last_error = NULL, next_run_at = NULL, waiting_prompt_json = NULL,
                    resume_payload_json = NULL, updated_at = ?
             WHERE id = ? AND status = 'failed'
             RETURNING {JOB_COLUMNS}"
        )))
        .bind(workflow_name)
        .bind(latest_snapshot_json)
        .bind(entry_node_id)
        .bind(fmt_ts(now()))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| job_from_row(&r)).transpose()
    }

    pub async fn archive_to_history(
        &self,
        id: Uuid,
        from_status: JobStatus,
        final_status: HistoryStatus,
        output_json: &str,
        trace_json: &str,
        last_error: Option<&str>,
    ) -> Result<bool, StorageError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        let done = Self::archive_to_history_in_tx(
            &mut tx,
            id,
            from_status,
            final_status,
            output_json,
            trace_json,
            last_error,
        )
        .await?;
        tx.commit().await?;
        Ok(done)
    }

    /// Every child job of `parent_job_id`, live or archived: newest batch first, then by
    /// `item_index`.
    pub async fn list_children(
        &self,
        parent_job_id: Uuid,
    ) -> Result<Vec<ChildSummary>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, workflow_id, workflow_name, parent_job_id, parent_node_id, item_index,
                    parent_batch_id, status, 1 AS live, last_error, created_at AS started_at,
                    CASE WHEN status = 'failed' THEN updated_at ELSE NULL END AS finished_at
               FROM jobs WHERE parent_job_id = ?1
             UNION ALL
             SELECT id, workflow_id, workflow_name, parent_job_id, parent_node_id, item_index,
                    parent_batch_id, status, 0 AS live, last_error, started_at, finished_at
               FROM job_history WHERE parent_job_id = ?1
             ORDER BY parent_batch_id DESC, item_index, id",
        )
        .bind(parent_job_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .filter_map(|row| match child_link_from_row(row, "jobs.parent_job_id") {
                Ok(Some(link)) => Some(Ok((row, link))),
                Ok(None) => None,
                Err(e) => Some(Err(e)),
            })
            .map(|r| {
                let (row, link) = r?;
                Ok(ChildSummary {
                    id: parse_uuid("jobs.id", row.try_get("id")?)?,
                    workflow_id: parse_uuid("jobs.workflow_id", row.try_get("workflow_id")?)?,
                    workflow_name: row.try_get("workflow_name")?,
                    link,
                    status: row.try_get("status")?,
                    live: row.try_get::<i64, _>("live")? == 1,
                    last_error: row.try_get("last_error")?,
                    started_at: parse_ts("jobs.created_at", row.try_get("started_at")?)?,
                    finished_at: parse_opt_ts(
                        "job_history.finished_at",
                        row.try_get("finished_at")?,
                    )?,
                })
            })
            .collect()
    }

    /// Newest first.
    pub async fn list_history(
        &self,
        filter: &HistoryFilter,
    ) -> Result<Vec<HistoryRecord>, StorageError> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {HISTORY_COLUMNS} FROM job_history
             WHERE (?1 IS NULL OR status = ?1) AND (?2 IS NULL OR workflow_id = ?2)
             ORDER BY finished_at DESC, id DESC
             LIMIT ?3 OFFSET ?4"
        )))
        .bind(filter.status.map(|s| s.as_str()))
        .bind(filter.workflow_id.map(|id| id.to_string()))
        .bind(page(filter.limit))
        .bind(i64::from(filter.offset))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(history_from_row).collect()
    }

    pub async fn get_history(&self, id: Uuid) -> Result<Option<HistoryRecord>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {HISTORY_COLUMNS} FROM job_history WHERE id = ?"
        )))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| history_from_row(&r)).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect_in_memory;
    use chrono::Duration;

    fn new_job(workflow_id: Uuid, correlation_id: Uuid) -> NewJob {
        NewJob {
            id: Uuid::now_v7(),
            workflow_id,
            workflow_name: "wf".into(),
            workflow_snapshot_json: "{}".into(),
            trigger_kind: TriggerKind::Manual,
            trigger_source: String::new(),
            correlation_id,
            event_depth: 0,
            entry_node_id: "a".into(),
            input_json: r#"{"x":1}"#.into(),
            ancestor_workflow_ids: Vec::new(),
            debug_state_json: None,
            parent: None,
        }
    }

    async fn conn(repo: &JobRepo) -> sqlx::pool::PoolConnection<sqlx::Sqlite> {
        repo.pool().acquire().await.unwrap()
    }

    #[tokio::test]
    async fn lifecycle() {
        let repo = JobRepo::new(connect_in_memory().await.unwrap());
        let (wf, corr) = (Uuid::now_v7(), Uuid::now_v7());
        let mut job = new_job(wf, corr);
        let ancestors = vec![Uuid::now_v7(), Uuid::now_v7()];
        job.ancestor_workflow_ids = ancestors.clone();
        repo.insert(&job).await.unwrap();

        // Step-result writes only apply to running jobs.
        assert!(
            !JobRepo::update_step_in_tx(&mut *conn(&repo).await, job.id, "b", "{}", "[]")
                .await
                .unwrap()
        );

        let claimed = repo.claim_next_ready(now()).await.unwrap().unwrap();
        assert_eq!((claimed.id, claimed.status), (job.id, JobStatus::Running));
        assert_eq!(claimed.current_node_id, "a");
        assert_eq!(claimed.ancestor_workflow_ids, ancestors);
        assert!(repo.claim_next_ready(now()).await.unwrap().is_none());

        // Retry in the future is not claimable yet.
        let later = now() + Duration::seconds(60);
        assert!(
            repo.set_waiting_retry(job.id, 1, later, "boom", "[]")
                .await
                .unwrap()
        );
        assert!(
            !repo
                .set_waiting_retry(job.id, 2, later, "boom", "[]")
                .await
                .unwrap()
        );
        assert!(repo.claim_next_ready(now()).await.unwrap().is_none());
        assert_eq!(repo.next_due_at().await.unwrap(), Some(later));
        let retried = repo.claim_next_ready(later).await.unwrap().unwrap();
        assert_eq!((retried.attempt, retried.next_run_at), (1, None));
        assert_eq!(retried.last_error.as_deref(), Some("boom"));

        assert!(
            JobRepo::update_step_in_tx(&mut *conn(&repo).await, job.id, "b", r#"{"a":{}}"#, "[1]")
                .await
                .unwrap()
        );
        let stepped = repo.get(job.id).await.unwrap().unwrap();
        assert_eq!((stepped.status, stepped.attempt), (JobStatus::Ready, 0));
        assert_eq!(
            (stepped.current_node_id.as_str(), stepped.last_error),
            ("b", None)
        );

        // Waiting for a person: resume only works from waiting_user.
        repo.claim_next_ready(now()).await.unwrap().unwrap();
        assert!(
            repo.resume_waiting_user(job.id, "{}")
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            JobRepo::set_waiting_user_in_tx(
                &mut *conn(&repo).await,
                job.id,
                r#"{"title":"t"}"#,
                "[]"
            )
            .await
            .unwrap()
        );
        assert_eq!(repo.count_waiting_user().await.unwrap(), 1);
        assert!(
            !JobRepo::set_failed_in_tx(&mut *conn(&repo).await, job.id, "late", "[]")
                .await
                .unwrap()
        );
        let resumed = repo
            .resume_waiting_user(job.id, r#"{"ok":true}"#)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(resumed, repo.get(job.id).await.unwrap().unwrap());
        assert_eq!(resumed.status, JobStatus::Ready);
        assert_eq!(
            resumed.resume_payload_json.as_deref(),
            Some(r#"{"ok":true}"#)
        );

        // Failure, DLQ retries.
        repo.claim_next_ready(now()).await.unwrap().unwrap();
        assert!(
            JobRepo::set_failed_in_tx(&mut *conn(&repo).await, job.id, "dead", "[]")
                .await
                .unwrap()
        );
        let retried = repo.retry_failed_step(job.id).await.unwrap().unwrap();
        assert_eq!((retried.status, retried.attempt), (JobStatus::Ready, 0));
        assert!(repo.retry_failed_step(job.id).await.unwrap().is_none());
        repo.claim_next_ready(now()).await.unwrap().unwrap();
        JobRepo::set_failed_in_tx(&mut *conn(&repo).await, job.id, "dead", "[]")
            .await
            .unwrap();
        let restarted = repo
            .restart_failed_on_latest(job.id, "wf v2", "{\"v\":2}", "start")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(restarted, repo.get(job.id).await.unwrap().unwrap());
        assert_eq!(restarted.current_node_id, "start");
        assert_eq!(
            (
                restarted.results_json.as_str(),
                restarted.trace_json.as_str()
            ),
            ("{}", "[]")
        );
        assert_eq!(restarted.workflow_name, "wf v2");

        // Crash recovery.
        repo.claim_next_ready(now()).await.unwrap().unwrap();
        assert_eq!(repo.reset_running_to_ready().await.unwrap(), 1);

        // Archiving checks the expected status.
        assert!(
            !repo
                .archive_to_history(
                    job.id,
                    JobStatus::Running,
                    HistoryStatus::Completed,
                    "42",
                    "[]",
                    None
                )
                .await
                .unwrap()
        );
        assert!(
            repo.archive_to_history(
                job.id,
                JobStatus::Ready,
                HistoryStatus::Cancelled,
                "42",
                "[\"t\"]",
                Some("stop")
            )
            .await
            .unwrap()
        );
        assert!(repo.get(job.id).await.unwrap().is_none());
        let hist = repo.get_history(job.id).await.unwrap().unwrap();
        assert_eq!(hist.status, HistoryStatus::Cancelled);
        assert_eq!(
            (hist.output_json.as_str(), hist.input_json.as_str()),
            ("42", r#"{"x":1}"#)
        );
        assert_eq!(hist.last_error.as_deref(), Some("stop"));
        assert_eq!(hist.started_at, claimed.created_at);
        assert_eq!(
            repo.list_history(&HistoryFilter {
                workflow_id: Some(wf),
                ..Default::default()
            })
            .await
            .unwrap()
            .len(),
            1
        );
    }

    #[tokio::test]
    async fn list_filters_and_ordering() {
        let repo = JobRepo::new(connect_in_memory().await.unwrap());
        let wf = Uuid::now_v7();
        let a = new_job(wf, Uuid::now_v7());
        let b = new_job(Uuid::now_v7(), Uuid::now_v7());
        repo.insert(&a).await.unwrap();
        repo.insert(&b).await.unwrap();

        let all = repo.list(&JobFilter::default()).await.unwrap();
        assert_eq!(all.iter().map(|j| j.id).collect::<Vec<_>>(), [b.id, a.id]);
        let by_wf = repo
            .list(&JobFilter {
                workflow_id: Some(wf),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(by_wf.len(), 1);
        let running = repo
            .list(&JobFilter {
                status: Some(JobStatus::Running),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(running.is_empty());
        let paged = repo
            .list(&JobFilter {
                limit: Some(1),
                offset: 1,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(paged[0].id, a.id);
        assert_eq!(repo.list_ids().await.unwrap().len(), 2);

        // The oldest ready job is claimed first.
        assert_eq!(
            repo.claim_next_ready(now()).await.unwrap().unwrap().id,
            a.id
        );
    }
}
