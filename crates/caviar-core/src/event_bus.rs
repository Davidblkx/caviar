//! Transactional event dispatch: events become jobs of subscribed workflows in the same
//! SQLite transaction as the change that emitted them, so neither can exist without the
//! other.
//!
//! Two guards stop event storms: a chain may be at most `engine.max_event_depth` hops
//! deep, and a workflow runs at most once per correlation id (the id shared by every job
//! descending from one root trigger), which also stops self-triggering workflows.

use std::sync::Arc;

use caviar_protocol::jobs::TriggerKind;
use caviar_protocol::workflows::ValidationIssue;
use caviar_storage::jobs::{JobRepo, NewJob};
use caviar_storage::{StorageError, workflows};
use rr_value::RRValue;
use sqlx::SqliteConnection;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::config::ConfigStore;
use crate::node::EmittedEvent;
use crate::workflow::{WorkflowRecord, resolve_entry};

pub const DEFAULT_MAX_EVENT_DEPTH: u32 = 5;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("job {0} not found")]
    JobNotFound(Uuid),
    #[error("workflow {0} not found")]
    WorkflowNotFound(Uuid),
    #[error("{0}")]
    InvalidState(String),
    #[error("workflow is invalid: {}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))]
    InvalidWorkflow(Vec<ValidationIssue>),
}

impl From<sqlx::Error> for EngineError {
    fn from(e: sqlx::Error) -> Self {
        Self::Storage(e.into())
    }
}

/// The job (or root trigger) that emitted an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventOrigin {
    pub correlation_id: Uuid,
    pub event_depth: u32,
    pub source_workflow_id: Option<Uuid>,
}

/// Builds a `ready` job for `workflow` starting at `entry_node_id`.
pub fn new_job(
    workflow: &WorkflowRecord,
    entry_node_id: String,
    trigger_kind: TriggerKind,
    trigger_source: String,
    correlation_id: Option<Uuid>,
    event_depth: u32,
    input: &RRValue,
) -> Result<NewJob, serde_json::Error> {
    let id = Uuid::now_v7();
    Ok(NewJob {
        id,
        workflow_id: workflow.id,
        workflow_name: workflow.name.clone(),
        workflow_snapshot_json: serde_json::to_string(&workflow.definition)?,
        trigger_kind,
        trigger_source,
        // A root job starts its own correlation chain.
        correlation_id: correlation_id.unwrap_or(id),
        event_depth,
        entry_node_id,
        input_json: serde_json::to_string(input)?,
    })
}

#[derive(Debug, Clone)]
pub struct EventDispatcher {
    config: Arc<ConfigStore>,
    notify: Arc<Notify>,
}

impl EventDispatcher {
    pub fn new(config: Arc<ConfigStore>, notify: Arc<Notify>) -> Self {
        Self { config, notify }
    }

    /// Creates jobs for every active workflow subscribed to each event, inside `conn`'s
    /// transaction. Guarded chains are skipped with a log line, never an error. Call
    /// [`notify_worker`](Self::notify_worker) once the transaction commits.
    pub async fn dispatch_in_tx(
        &self,
        conn: &mut SqliteConnection,
        events: &[EmittedEvent],
        parent: Option<EventOrigin>,
    ) -> Result<Vec<Uuid>, EngineError> {
        if events.is_empty() {
            return Ok(Vec::new());
        }
        let next_depth = parent.map_or(0, |p| p.event_depth.saturating_add(1));
        let max_depth = self
            .config
            .get_i64("engine.max_event_depth")
            .await
            .and_then(|d| u32::try_from(d).ok())
            .unwrap_or(DEFAULT_MAX_EVENT_DEPTH);
        if next_depth > max_depth {
            tracing::warn!(
                events = ?events.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
                correlation_id = ?parent.map(|p| p.correlation_id),
                depth = next_depth,
                max_depth,
                "event chain too deep; not starting subscribed workflows"
            );
            return Ok(Vec::new());
        }

        let mut spawned = Vec::new();
        for event in events {
            // Without a parent each event roots its own chain.
            let correlation_id = parent.map_or_else(Uuid::now_v7, |p| p.correlation_id);
            for row in workflows::list_active_by_event(conn, &event.name).await? {
                if JobRepo::has_run_in_correlation(conn, correlation_id, row.id).await? {
                    tracing::info!(
                        event = %event.name,
                        workflow_id = %row.id,
                        %correlation_id,
                        "workflow already ran in this event chain; skipping to prevent a loop"
                    );
                    continue;
                }
                let workflow_id = row.id;
                let record = match WorkflowRecord::from_row(row) {
                    Ok(record) => record,
                    Err(e) => {
                        tracing::error!(%workflow_id, error = %e, "unreadable workflow definition");
                        continue;
                    }
                };
                let entry = match resolve_entry(&record.definition) {
                    Ok(entry) => entry,
                    Err(issue) => {
                        tracing::error!(%workflow_id, %issue, "active workflow has no entry node");
                        continue;
                    }
                };
                let job = new_job(
                    &record,
                    entry,
                    TriggerKind::Event,
                    event.name.clone(),
                    Some(correlation_id),
                    next_depth,
                    &event.data,
                )?;
                JobRepo::insert_in_tx(conn, &job).await?;
                spawned.push(job.id);
            }
        }
        Ok(spawned)
    }

    /// Wakes the worker loop (the wake-up is kept if the worker is busy).
    pub fn notify_worker(&self) {
        self.notify.notify_one();
    }
}
