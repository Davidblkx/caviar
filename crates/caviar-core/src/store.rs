//! Storage port trait and domain records consumed by the workflow engine.
//!
//! Concrete persistence (SQLite via `sqlx`) is implemented in `caviar-storage`.

use async_trait::async_trait;
use caviar_protocol::{
    HistoryStatus, JobId, JobStatus, NodeTraceEntry, TriggerRunStatus, WorkflowDefinition,
};
use serde_json::Value as JsonValue;
use thiserror::Error;

/// Errors returned by [`WorkflowStore`] implementations.
#[derive(Debug, Error)]
pub enum StoreError {
    #[error("storage query failed: {0}")]
    Backend(String),

    #[error("invalid stored data: {0}")]
    CorruptData(String),

    #[error("job '{0}' not found")]
    JobNotFound(JobId),

    #[error("workflow '{0}' not found")]
    WorkflowNotFound(String),

    #[error("workflow '{0}' already exists")]
    WorkflowAlreadyExists(String),
}

/// Active durable job stored in `queue_jobs`.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueJob {
    pub id: JobId,
    pub workflow_id: String,
    pub topic: String,
    pub workflow_name: String,
    pub step_index: usize,
    pub current_node_id: String,
    pub status: JobStatus,
    pub attempt: u32,
    pub max_attempts: u32,
    pub next_run_at_ms: i64,
    pub trigger_source: String,
    pub metadata: JsonValue,
    pub node_trace: Vec<NodeTraceEntry>,
    pub last_error: Option<String>,
    pub input_request: Option<JsonValue>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Input parameters required to enqueue a new job atomically.
#[derive(Debug, Clone)]
pub struct NewQueueJob {
    pub id: JobId,
    pub workflow_id: String,
    pub topic: String,
    pub workflow_name: String,
    pub current_node_id: String,
    pub max_attempts: u32,
    pub next_run_at_ms: i64,
    pub trigger_source: String,
    pub external_id: Option<String>,
    pub metadata: JsonValue,
    pub created_at_ms: i64,
}

/// Terminal job audit record stored in `job_history`.
#[derive(Debug, Clone, PartialEq)]
pub struct JobHistoryEntry {
    pub id: JobId,
    pub workflow_id: String,
    pub topic: String,
    pub workflow_name: String,
    pub status: HistoryStatus,
    pub trigger_source: String,
    pub summary: JsonValue,
    pub node_trace: Vec<NodeTraceEntry>,
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
}

/// Persistent cursor and health status for a registered trigger.
#[derive(Debug, Clone, PartialEq)]
pub struct TriggerStateRecord {
    pub trigger_id: String,
    pub cursor: JsonValue,
    pub last_run_at_ms: Option<i64>,
    pub last_status: TriggerRunStatus,
    pub last_error: Option<String>,
}

/// Persistence contract required by [`crate::WorkflowEngine`] and [`crate::TriggerScheduler`].
#[async_trait]
pub trait WorkflowStore: Send + Sync {
    /// Resets any jobs left in `running` state after an unclean shutdown back to `pending`.
    async fn recover_in_flight_jobs(&self, now_ms: i64) -> Result<u64, StoreError>;

    /// Returns `true` if `(trigger_id, external_id)` has already been processed.
    async fn has_processed_event(
        &self,
        trigger_id: &str,
        external_id: &str,
    ) -> Result<bool, StoreError>;

    /// Atomically enqueues a new job (and records `external_id` in `processed_events` if set).
    ///
    /// Returns `Ok(true)` if the job was inserted, or `Ok(false)` if `external_id` was
    /// already recorded as processed (deduplicated).
    async fn enqueue_job(&self, job: NewQueueJob) -> Result<bool, StoreError>;

    /// Atomically claims the oldest due `pending` or `waiting_retry` job and transitions
    /// it to `running`.
    async fn acquire_next_due_job(&self, now_ms: i64) -> Result<Option<QueueJob>, StoreError>;

    /// Advances a running job to the next node step (`status = pending`, `attempt = 0`).
    async fn advance_job_step(
        &self,
        job_id: JobId,
        next_step_index: usize,
        next_node_id: &str,
        next_max_attempts: u32,
        trace: &[NodeTraceEntry],
        now_ms: i64,
    ) -> Result<(), StoreError>;

    /// Schedules a transient retry for the current node (`status = waiting_retry`).
    async fn schedule_job_retry(
        &self,
        job_id: JobId,
        attempt: u32,
        next_run_at_ms: i64,
        last_error: &str,
        trace: &[NodeTraceEntry],
        now_ms: i64,
    ) -> Result<(), StoreError>;

    /// Moves a job to `waiting_input`, saving the structured human prompt and preserving workspace.
    async fn mark_job_waiting_input(
        &self,
        job_id: JobId,
        input_request: &JsonValue,
        trace: &[NodeTraceEntry],
        now_ms: i64,
    ) -> Result<(), StoreError>;

    /// Moves a job to `dead_letter`, preserving its workspace for operator inspection.
    async fn mark_job_dead_letter(
        &self,
        job_id: JobId,
        last_error: &str,
        trace: &[NodeTraceEntry],
        now_ms: i64,
    ) -> Result<(), StoreError>;

    /// Atomically writes a completed `job_history` record and deletes the `queue_jobs` row.
    async fn complete_job(
        &self,
        job: &QueueJob,
        summary: &JsonValue,
        trace: &[NodeTraceEntry],
        finished_at_ms: i64,
    ) -> Result<(), StoreError>;

    /// Resets a `dead_letter` job back to `pending` (`attempt = 0`) for manual retry.
    async fn retry_dead_letter_job(&self, job_id: JobId, now_ms: i64) -> Result<bool, StoreError>;

    /// Cancels a queued job, recording a `cancelled` entry in `job_history` and removing
    /// it from `queue_jobs`.
    async fn cancel_job(
        &self,
        job_id: JobId,
        reason: &str,
        finished_at_ms: i64,
    ) -> Result<bool, StoreError>;

    /// Fetches a single active job by ID.
    async fn get_job(&self, job_id: JobId) -> Result<Option<QueueJob>, StoreError>;

    /// Lists all active jobs in `queue_jobs`.
    async fn list_queue_jobs(&self) -> Result<Vec<QueueJob>, StoreError>;

    /// Lists historical job executions ordered newest-first.
    async fn list_history(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<JobHistoryEntry>, StoreError>;

    /// Fetches persisted state for a trigger.
    async fn get_trigger_state(
        &self,
        trigger_id: &str,
    ) -> Result<Option<TriggerStateRecord>, StoreError>;

    /// Inserts or updates persisted state for a trigger.
    async fn upsert_trigger_state(&self, state: &TriggerStateRecord) -> Result<(), StoreError>;

    /// Lists persisted state for all triggers.
    async fn list_trigger_states(&self) -> Result<Vec<TriggerStateRecord>, StoreError>;

    /// Lists all dynamic workflow definitions ordered by `id ASC`.
    async fn list_workflows(&self) -> Result<Vec<WorkflowDefinition>, StoreError>;

    /// Fetches a single dynamic workflow definition by `workflow_id`.
    async fn get_workflow(
        &self,
        workflow_id: &str,
    ) -> Result<Option<WorkflowDefinition>, StoreError>;

    /// Inserts a new dynamic workflow definition (`version = 1`).
    async fn create_workflow(
        &self,
        workflow: &WorkflowDefinition,
    ) -> Result<WorkflowDefinition, StoreError>;

    /// Updates an existing dynamic workflow definition, incrementing `version`.
    async fn update_workflow(
        &self,
        workflow: &WorkflowDefinition,
    ) -> Result<WorkflowDefinition, StoreError>;

    /// Deletes a dynamic workflow definition by ID. Returns `true` if a row was deleted.
    async fn delete_workflow(&self, workflow_id: &str) -> Result<bool, StoreError>;
}
