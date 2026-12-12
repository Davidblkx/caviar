//! Transactional event dispatch: events become jobs of subscribed workflows in the same
//! SQLite transaction as the change that emitted them, so neither can exist without the
//! other.
//!
//! Two guards stop event storms: a chain may be at most `engine.max_event_depth` hops
//! deep, and a workflow never starts from an event emitted by its own lineage (the
//! emitting job's workflow and the workflows of the jobs that led to it), which stops
//! self-triggering workflows and cycles such as A → B → A. Sibling fan-out is allowed: one
//! job emitting 50 `custom.row` events starts 50 jobs of each subscribed workflow.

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

/// The job that emitted an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventOrigin {
    pub correlation_id: Uuid,
    pub event_depth: u32,
    /// Workflows of the chain, root first, ending with the emitting job's own workflow.
    /// Spawned jobs inherit it as their ancestors.
    pub lineage: Vec<Uuid>,
}

impl EventOrigin {
    /// Origin of events emitted by a job of `workflow_id` with the given ancestors.
    pub fn from_job(
        correlation_id: Uuid,
        event_depth: u32,
        ancestors: &[Uuid],
        workflow_id: Uuid,
    ) -> Self {
        let mut lineage = ancestors.to_vec();
        lineage.push(workflow_id);
        Self {
            correlation_id,
            event_depth,
            lineage,
        }
    }
}

/// A job created by event dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnedJob {
    pub job_id: Uuid,
    pub workflow_id: Uuid,
}

/// Where a new job sits in an event chain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobLineage {
    /// `None` starts a new chain whose correlation id is the job's own id.
    pub correlation_id: Option<Uuid>,
    pub event_depth: u32,
    /// Workflows of the chain that led to the job, root first.
    pub ancestor_workflow_ids: Vec<Uuid>,
}

impl JobLineage {
    /// A manual or cron job, starting its own chain.
    pub fn root() -> Self {
        Self::default()
    }
}

/// Builds a `ready` job for `workflow` starting at `entry_node_id`.
pub fn new_job(
    workflow: &WorkflowRecord,
    entry_node_id: String,
    trigger_kind: TriggerKind,
    trigger_source: String,
    lineage: JobLineage,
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
        correlation_id: lineage.correlation_id.unwrap_or(id),
        event_depth: lineage.event_depth,
        entry_node_id,
        input_json: serde_json::to_string(input)?,
        ancestor_workflow_ids: lineage.ancestor_workflow_ids,
        debug_state_json: None,
        parent: None,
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
        parent: Option<&EventOrigin>,
    ) -> Result<Vec<SpawnedJob>, EngineError> {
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
            let lineage = parent.map_or(&[][..], |p| p.lineage.as_slice());
            for row in workflows::list_active_by_event(conn, &event.name).await? {
                if lineage.contains(&row.id) {
                    tracing::info!(
                        event = %event.name,
                        workflow_id = %row.id,
                        %correlation_id,
                        "workflow is part of the chain that emitted this event; skipping to \
                         prevent a loop"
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
                    JobLineage {
                        correlation_id: Some(correlation_id),
                        event_depth: next_depth,
                        ancestor_workflow_ids: lineage.to_vec(),
                    },
                    &event.data,
                )?;
                JobRepo::insert_in_tx(conn, &job).await?;
                spawned.push(SpawnedJob {
                    job_id: job.id,
                    workflow_id: job.workflow_id,
                });
            }
        }
        Ok(spawned)
    }

    /// Wakes the worker loop (the wake-up is kept if the worker is busy).
    pub fn notify_worker(&self) {
        self.notify.notify_one();
    }
}
