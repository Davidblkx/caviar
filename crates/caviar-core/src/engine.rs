//! Tokio workflow execution engine, job worker loop, and trigger scheduler.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use caviar_protocol::{JobId, JobStatus, NodeTraceEntry, TriggerRunStatus, WorkflowDefinition};
use serde_json::{Map, Value as JsonValue};
use thiserror::Error;
use tokio::sync::{Notify, Semaphore};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

use crate::catalog::{NodeCatalog, TriggerCatalog};
use crate::config::WorkerConfig;
use crate::store::{NewQueueJob, QueueJob, StoreError, TriggerStateRecord, WorkflowStore};
use crate::template::{TemplateContext, evaluate_when, resolve_value};
use crate::workflow::{
    NodeContext, NodeOutcome, RetryPolicy, Trigger, TriggerError, TriggerKind, TriggerReport,
    WorkflowRegistry,
};
use crate::workspace::{WorkspaceDraft, WorkspaceError, WorkspaceHandle, WorkspaceManager};

/// Errors produced by the workflow engine runtime.
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("storage error: {0}")]
    Store(#[from] StoreError),

    #[error("workspace error: {0}")]
    Workspace(#[from] WorkspaceError),
}

/// Returns the current wall-clock timestamp in Unix epoch milliseconds.
#[must_use]
pub fn now_epoch_ms() -> i64 {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

/// Context passed to [`Trigger::run`] and [`crate::TriggerHandler::run`] for
/// deduplication, cursor persistence, and atomic job emission.
pub struct TriggerContext {
    trigger_id: String,
    workflow: Option<WorkflowDefinition>,
    store: Arc<dyn WorkflowStore>,
    registry: Arc<WorkflowRegistry>,
    workspaces: Arc<WorkspaceManager>,
    enqueue_notify: Arc<Notify>,
}

impl TriggerContext {
    /// Returns the ID of the currently executing trigger (for dynamic DB workflows,
    /// this is the owning `workflow.id`).
    #[must_use]
    pub fn trigger_id(&self) -> &str {
        &self.trigger_id
    }

    /// Returns the owning dynamic workflow ID, if this trigger belongs to a DB workflow.
    #[must_use]
    pub fn workflow_id(&self) -> Option<&str> {
        self.workflow.as_ref().map(|wf| wf.id.as_str())
    }

    /// Loads the trigger's persisted JSON cursor (or `{}` if none exists yet).
    pub async fn get_cursor(&self) -> Result<JsonValue, StoreError> {
        Ok(self
            .store
            .get_trigger_state(&self.trigger_id)
            .await?
            .map(|state| state.cursor)
            .unwrap_or_else(|| JsonValue::Object(Map::new())))
    }

    /// Persists an updated JSON cursor for this trigger without clobbering status fields.
    pub async fn save_cursor(&self, cursor: JsonValue) -> Result<(), StoreError> {
        let existing = self.store.get_trigger_state(&self.trigger_id).await?;
        let state = match existing {
            Some(mut state) => {
                state.cursor = cursor;
                state
            }
            None => TriggerStateRecord {
                trigger_id: self.trigger_id.clone(),
                cursor,
                last_run_at_ms: None,
                last_status: TriggerRunStatus::Idle,
                last_error: None,
            },
        };
        self.store.upsert_trigger_state(&state).await
    }

    /// Returns `true` if `external_id` was already processed by this trigger.
    pub async fn has_processed(&self, external_id: &str) -> Result<bool, StoreError> {
        self.store
            .has_processed_event(&self.trigger_id, external_id)
            .await
    }

    /// Allocates a new UUID v7 job draft for the owning dynamic workflow, writes
    /// `trigger_output` to `trigger.json` inside the isolated workspace, and returns
    /// a [`JobDraft`] ready for any binary attachments and [`JobDraft::commit`].
    pub async fn create_job_for_workflow(
        &self,
        external_id: Option<String>,
        trigger_output: JsonValue,
    ) -> Result<JobDraft<'_>, TriggerError> {
        let workflow = self.workflow.as_ref().ok_or_else(|| {
            TriggerError::Execution(
                "create_job_for_workflow called without an associated dynamic workflow".to_string(),
            )
        })?;

        let job_id = JobId::new();
        let workspace_draft = self.workspaces.create_draft(job_id).await?;
        workspace_draft
            .handle()
            .write_trigger_output(&trigger_output)
            .await?;

        let (current_node_id, max_attempts) = match workflow.steps.first() {
            Some(first_step) => (
                first_step.id.clone(),
                RetryPolicy::from_step_policy(first_step.retry_policy.as_ref()).max_attempts,
            ),
            None => (String::new(), 1),
        };

        Ok(JobDraft {
            ctx: self,
            job_id,
            workflow_id: workflow.id.clone(),
            topic: workflow.id.clone(),
            workflow_name: workflow.name.clone(),
            current_node_id,
            max_attempts,
            external_id,
            metadata: trigger_output,
            workspace_draft,
        })
    }

    /// Allocates a new UUID v7 job draft and its isolated workspace directory for a
    /// legacy topic-routed workflow.
    ///
    /// Call [`JobDraft::commit`] once all initial workspace files have been written.
    /// Dropping an uncommitted draft deletes the temporary workspace directory.
    pub async fn create_job(
        &self,
        topic: impl Into<String>,
        external_id: Option<String>,
        metadata: JsonValue,
    ) -> Result<JobDraft<'_>, TriggerError> {
        let job_id = JobId::new();
        let topic = topic.into();
        let workspace_draft = self.workspaces.create_draft(job_id).await?;

        let (workflow_name, current_node_id, max_attempts) =
            match self.registry.get_by_topic(&topic) {
                Some(workflow) => {
                    let first_step = &workflow.steps[0];
                    (
                        workflow.name.clone(),
                        first_step.node.id().to_string(),
                        first_step.retry_policy.max_attempts,
                    )
                }
                None => (String::new(), String::new(), 1),
            };

        Ok(JobDraft {
            ctx: self,
            job_id,
            workflow_id: topic.clone(),
            topic,
            workflow_name,
            current_node_id,
            max_attempts,
            external_id,
            metadata,
            workspace_draft,
        })
    }
}

/// Uncommitted job + workspace created by a trigger.
pub struct JobDraft<'a> {
    ctx: &'a TriggerContext,
    job_id: JobId,
    workflow_id: String,
    topic: String,
    workflow_name: String,
    current_node_id: String,
    max_attempts: u32,
    external_id: Option<String>,
    metadata: JsonValue,
    workspace_draft: WorkspaceDraft,
}

impl JobDraft<'_> {
    /// Returns the UUID v7 assigned to this job.
    #[must_use]
    pub const fn job_id(&self) -> JobId {
        self.job_id
    }

    /// Borrows the draft workspace handle for writing initial payload files.
    #[must_use]
    pub const fn workspace(&self) -> &WorkspaceHandle {
        self.workspace_draft.handle()
    }

    /// Atomically persists the job (and optional deduplication key) in SQLite and wakes
    /// the worker loop.
    ///
    /// Returns `Ok(Some(job_id))` if enqueued, or `Ok(None)` if deduplicated (in which case
    /// the draft workspace is automatically removed).
    pub async fn commit(self) -> Result<Option<JobId>, TriggerError> {
        let now = now_epoch_ms();
        let new_job = NewQueueJob {
            id: self.job_id,
            workflow_id: self.workflow_id,
            topic: self.topic,
            workflow_name: self.workflow_name,
            current_node_id: self.current_node_id,
            max_attempts: self.max_attempts,
            next_run_at_ms: now,
            trigger_source: self.ctx.trigger_id.clone(),
            external_id: self.external_id,
            metadata: self.metadata,
            created_at_ms: now,
        };

        let inserted = self.ctx.store.enqueue_job(new_job).await?;
        if inserted {
            let _handle = self.workspace_draft.commit();
            self.ctx.enqueue_notify.notify_one();
            Ok(Some(self.job_id))
        } else {
            // Dropping `workspace_draft` cleans up the unused directory.
            drop(self.workspace_draft);
            Ok(None)
        }
    }
}

/// Executes queued workflow jobs with bounded concurrency, retries, and crash recovery.
#[derive(Clone)]
pub struct WorkflowEngine {
    store: Arc<dyn WorkflowStore>,
    registry: Arc<WorkflowRegistry>,
    node_catalog: Arc<NodeCatalog>,
    workspaces: Arc<WorkspaceManager>,
    enqueue_notify: Arc<Notify>,
    worker_config: WorkerConfig,
}

impl WorkflowEngine {
    /// Creates a new workflow engine instance backed by a legacy static [`WorkflowRegistry`].
    #[must_use]
    pub fn new(
        store: Arc<dyn WorkflowStore>,
        registry: Arc<WorkflowRegistry>,
        workspaces: Arc<WorkspaceManager>,
        worker_config: WorkerConfig,
    ) -> Self {
        Self {
            store,
            registry,
            node_catalog: Arc::new(NodeCatalog::new()),
            workspaces,
            enqueue_notify: Arc::new(Notify::new()),
            worker_config,
        }
    }

    /// Creates a new workflow engine instance executing DB-backed dynamic workflows
    /// via a stateless [`NodeCatalog`].
    #[must_use]
    pub fn new_dynamic(
        store: Arc<dyn WorkflowStore>,
        node_catalog: Arc<NodeCatalog>,
        workspaces: Arc<WorkspaceManager>,
        worker_config: WorkerConfig,
    ) -> Self {
        Self {
            store,
            registry: Arc::new(WorkflowRegistry::new()),
            node_catalog,
            workspaces,
            enqueue_notify: Arc::new(Notify::new()),
            worker_config,
        }
    }

    /// Attaches a [`NodeCatalog`] for dynamic workflow execution alongside any static registry.
    #[must_use]
    pub fn with_node_catalog(mut self, node_catalog: Arc<NodeCatalog>) -> Self {
        self.node_catalog = node_catalog;
        self
    }

    /// Returns the shared notification handle used to wake the worker immediately when
    /// new jobs are enqueued.
    #[must_use]
    pub fn enqueue_notify(&self) -> Arc<Notify> {
        Arc::clone(&self.enqueue_notify)
    }

    /// Recovers any jobs left in `running` state after an unclean shutdown.
    pub async fn recover_on_startup(&self) -> Result<u64, EngineError> {
        let recovered = self.store.recover_in_flight_jobs(now_epoch_ms()).await?;
        if recovered > 0 {
            tracing::warn!(
                recovered,
                "recovered in-flight jobs left running from previous process"
            );
            self.enqueue_notify.notify_waiters();
        }
        Ok(recovered)
    }

    /// Claims and executes a single due job if one is available.
    ///
    /// Returns `Ok(true)` if a job was processed or `Ok(false)` if the queue had no due jobs.
    pub async fn process_one_due_job(&self) -> Result<bool, EngineError> {
        let Some(job) = self.store.acquire_next_due_job(now_epoch_ms()).await? else {
            return Ok(false);
        };
        self.execute_job(job).await?;
        Ok(true)
    }

    /// Runs the durable worker loop until `cancel` is triggered, then drains in-flight
    /// jobs gracefully up to `worker_config.shutdown_timeout_secs`.
    pub async fn run_worker(&self, cancel: CancellationToken) -> Result<(), EngineError> {
        self.recover_on_startup().await?;

        let concurrency = self.worker_config.max_concurrent_jobs.max(1);
        let semaphore = Arc::new(Semaphore::new(concurrency));
        let poll_interval = Duration::from_secs(self.worker_config.poll_interval_secs.max(1));
        let mut join_set: JoinSet<Result<(), EngineError>> = JoinSet::new();

        tracing::info!(
            max_concurrent_jobs = concurrency,
            poll_interval_secs = poll_interval.as_secs(),
            "workflow worker loop started"
        );

        loop {
            while let Some(res) = join_set.try_join_next() {
                log_task_result(res);
            }

            if cancel.is_cancelled() {
                break;
            }

            let permit = tokio::select! {
                () = cancel.cancelled() => break,
                permit = Arc::clone(&semaphore).acquire_owned() => {
                    match permit {
                        Ok(permit) => permit,
                        Err(_) => break,
                    }
                }
            };

            match self.store.acquire_next_due_job(now_epoch_ms()).await {
                Ok(Some(job)) => {
                    let engine = self.clone();
                    join_set.spawn(async move {
                        let _permit = permit;
                        engine.execute_job(job).await
                    });
                }
                Ok(None) => {
                    drop(permit);
                    tokio::select! {
                        () = cancel.cancelled() => break,
                        () = self.enqueue_notify.notified() => {}
                        () = tokio::time::sleep(poll_interval) => {}
                        Some(res) = join_set.join_next(), if !join_set.is_empty() => {
                            log_task_result(res);
                        }
                    }
                }
                Err(err) => {
                    drop(permit);
                    tracing::error!(%err, "failed to poll due jobs from store");
                    tokio::select! {
                        () = cancel.cancelled() => break,
                        () = tokio::time::sleep(poll_interval) => {}
                    }
                }
            }
        }

        let shutdown_timeout = Duration::from_secs(self.worker_config.shutdown_timeout_secs.max(1));
        if !join_set.is_empty() {
            tracing::info!(
                in_flight = join_set.len(),
                timeout_secs = shutdown_timeout.as_secs(),
                "draining in-flight workflow jobs before shutdown"
            );
            let drain = async {
                while let Some(res) = join_set.join_next().await {
                    log_task_result(res);
                }
            };
            if tokio::time::timeout(shutdown_timeout, drain).await.is_err() {
                tracing::warn!(
                    remaining = join_set.len(),
                    "shutdown timeout elapsed; aborting remaining job tasks"
                );
                join_set.abort_all();
            }
        }

        tracing::info!("workflow worker loop stopped");
        Ok(())
    }

    async fn execute_job(&self, job: QueueJob) -> Result<(), EngineError> {
        let lookup_id = if job.workflow_id.is_empty() {
            job.topic.as_str()
        } else {
            job.workflow_id.as_str()
        };

        if let Some(workflow_def) = self.store.get_workflow(lookup_id).await? {
            return self.execute_dynamic_job(job, workflow_def).await;
        }

        let Some(workflow) = self.registry.get_by_topic(&job.topic) else {
            let reason = format!("no workflow registered for '{lookup_id}'");
            tracing::warn!(job_id = %job.id, workflow_id = %lookup_id, "{reason}");
            self.store
                .mark_job_dead_letter(job.id, &reason, &job.node_trace, now_epoch_ms())
                .await?;
            return Ok(());
        };

        let Some(step) = workflow.steps.get(job.step_index) else {
            tracing::warn!(
                job_id = %job.id,
                step_index = job.step_index,
                "job step_index exceeds workflow length; completing job"
            );
            self.store
                .complete_job(
                    &job,
                    &JsonValue::Object(Map::new()),
                    &job.node_trace,
                    now_epoch_ms(),
                )
                .await?;
            return Ok(());
        };

        let workspace = self.workspaces.open(job.id).await?;
        let ctx = NodeContext {
            job_id: job.id,
            topic: job.topic.clone(),
            workflow_name: workflow.name.clone(),
            step_index: job.step_index,
            attempt: job.attempt,
            metadata: job.metadata.clone(),
            workspace,
        };

        let started = Instant::now();
        let outcome = step.node.execute(&ctx).await;
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let finished_at_ms = now_epoch_ms();

        let (outcome_label, trace_error) = outcome_trace_fields(&outcome);

        let mut trace = job.node_trace.clone();
        trace.push(NodeTraceEntry {
            node_id: step.node.id().to_string(),
            step_index: job.step_index,
            attempt: job.attempt + 1,
            outcome: outcome_label.to_string(),
            duration_ms,
            error: trace_error,
            finished_at_ms,
        });

        match outcome {
            NodeOutcome::Continue | NodeOutcome::ContinueWithOutput { .. } => {
                let next_index = job.step_index + 1;
                if let Some(next_step) = workflow.steps.get(next_index) {
                    self.store
                        .advance_job_step(
                            job.id,
                            next_index,
                            next_step.node.id(),
                            next_step.retry_policy.max_attempts,
                            &trace,
                            finished_at_ms,
                        )
                        .await?;
                    self.enqueue_notify.notify_one();
                } else {
                    self.store
                        .complete_job(&job, &JsonValue::Object(Map::new()), &trace, finished_at_ms)
                        .await?;
                }
            }
            NodeOutcome::Retry { reason, after } => {
                let next_attempt = job.attempt + 1;
                let max_attempts = job.max_attempts.max(1);
                if next_attempt >= max_attempts {
                    let exhausted = format!(
                        "max attempts ({max_attempts}) exhausted on node '{}': {reason}",
                        step.node.id()
                    );
                    tracing::error!(job_id = %job.id, "{exhausted}");
                    self.store
                        .mark_job_dead_letter(job.id, &exhausted, &trace, finished_at_ms)
                        .await?;
                } else {
                    let delay =
                        after.unwrap_or_else(|| step.retry_policy.delay_for_attempt(next_attempt));
                    let delay_ms = i64::try_from(delay.as_millis()).unwrap_or(i64::MAX);
                    let next_run_at_ms = finished_at_ms.saturating_add(delay_ms);
                    tracing::warn!(
                        job_id = %job.id,
                        node_id = step.node.id(),
                        attempt = next_attempt,
                        max_attempts,
                        delay_ms,
                        reason = %reason,
                        "scheduling transient retry"
                    );
                    self.store
                        .schedule_job_retry(
                            job.id,
                            next_attempt,
                            next_run_at_ms,
                            &reason,
                            &trace,
                            finished_at_ms,
                        )
                        .await?;
                }
            }
            NodeOutcome::WaitForInput { request } => {
                self.store
                    .mark_job_waiting_input(job.id, &request, &trace, finished_at_ms)
                    .await?;
            }
            NodeOutcome::FailPermanent { reason } => {
                tracing::error!(
                    job_id = %job.id,
                    node_id = step.node.id(),
                    reason = %reason,
                    "node failed permanently; moving job to dead_letter"
                );
                self.store
                    .mark_job_dead_letter(job.id, &reason, &trace, finished_at_ms)
                    .await?;
            }
            NodeOutcome::Complete { summary } => {
                self.store
                    .complete_job(&job, &summary, &trace, finished_at_ms)
                    .await?;
            }
        }

        Ok(())
    }

    async fn execute_dynamic_job(
        &self,
        job: QueueJob,
        workflow: WorkflowDefinition,
    ) -> Result<(), EngineError> {
        let Some(step) = workflow.steps.get(job.step_index) else {
            tracing::warn!(
                job_id = %job.id,
                workflow_id = %workflow.id,
                step_index = job.step_index,
                "job step_index exceeds workflow length; completing job"
            );
            self.store
                .complete_job(
                    &job,
                    &JsonValue::Object(Map::new()),
                    &job.node_trace,
                    now_epoch_ms(),
                )
                .await?;
            return Ok(());
        };

        let workspace = self.workspaces.open(job.id).await?;
        let trigger_output = workspace
            .read_trigger_output()
            .await?
            .unwrap_or_else(|| job.metadata.clone());
        let step_outputs = workspace.read_all_step_outputs().await?;
        let template_ctx = TemplateContext {
            trigger: trigger_output,
            steps: step_outputs,
            job: serde_json::json!({
                "id": job.id.to_string(),
                "workflow_id": workflow.id,
                "workflow_name": workflow.name,
                "step_index": job.step_index,
                "attempt": job.attempt,
            }),
        };

        // 1. Optional `when` conditional guard.
        if let Some(when_expr) = &step.when {
            match evaluate_when(when_expr, &template_ctx) {
                Ok(false) => {
                    let finished_at_ms = now_epoch_ms();
                    let mut trace = job.node_trace.clone();
                    trace.push(NodeTraceEntry {
                        node_id: step.id.clone(),
                        step_index: job.step_index,
                        attempt: job.attempt + 1,
                        outcome: "skipped".to_string(),
                        duration_ms: 0,
                        error: None,
                        finished_at_ms,
                    });
                    self.advance_or_complete_dynamic(
                        &job,
                        &workflow,
                        &trace,
                        JsonValue::Object(Map::new()),
                        finished_at_ms,
                    )
                    .await?;
                    return Ok(());
                }
                Ok(true) => {}
                Err(err) => {
                    let reason = format!("invalid `when` condition on step '{}': {err}", step.id);
                    let finished_at_ms = now_epoch_ms();
                    let mut trace = job.node_trace.clone();
                    trace.push(NodeTraceEntry {
                        node_id: step.id.clone(),
                        step_index: job.step_index,
                        attempt: job.attempt + 1,
                        outcome: "fail_permanent".to_string(),
                        duration_ms: 0,
                        error: Some(reason.clone()),
                        finished_at_ms,
                    });
                    self.store
                        .mark_job_dead_letter(job.id, &reason, &trace, finished_at_ms)
                        .await?;
                    return Ok(());
                }
            }
        }

        // 2. Resolve handler & templated config.
        let started = Instant::now();
        let outcome = match self.node_catalog.get(&step.node_type) {
            None => NodeOutcome::FailPermanent {
                reason: format!(
                    "step '{}' references unregistered node type '{}'",
                    step.id, step.node_type
                ),
            },
            Some(handler) => match resolve_value(&step.config, &template_ctx) {
                Err(err) => NodeOutcome::FailPermanent {
                    reason: format!("template error in step '{}': {err}", step.id),
                },
                Ok(resolved_config) => {
                    let ctx = NodeContext {
                        job_id: job.id,
                        topic: workflow.id.clone(),
                        workflow_name: workflow.name.clone(),
                        step_index: job.step_index,
                        attempt: job.attempt,
                        metadata: job.metadata.clone(),
                        workspace: workspace.clone(),
                    };
                    handler.execute(&ctx, &resolved_config).await
                }
            },
        };
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let finished_at_ms = now_epoch_ms();

        let (outcome_label, trace_error) = outcome_trace_fields(&outcome);
        let mut trace = job.node_trace.clone();
        trace.push(NodeTraceEntry {
            node_id: step.id.clone(),
            step_index: job.step_index,
            attempt: job.attempt + 1,
            outcome: outcome_label.to_string(),
            duration_ms,
            error: trace_error,
            finished_at_ms,
        });

        let retry_policy = RetryPolicy::from_step_policy(step.retry_policy.as_ref());

        match outcome {
            NodeOutcome::Continue => {
                self.advance_or_complete_dynamic(
                    &job,
                    &workflow,
                    &trace,
                    JsonValue::Object(Map::new()),
                    finished_at_ms,
                )
                .await?;
            }
            NodeOutcome::ContinueWithOutput { output } => {
                workspace.write_step_output(&step.id, &output).await?;
                self.advance_or_complete_dynamic(&job, &workflow, &trace, output, finished_at_ms)
                    .await?;
            }
            NodeOutcome::Retry { reason, after } => {
                let next_attempt = job.attempt + 1;
                let max_attempts = retry_policy.max_attempts.max(1);
                if next_attempt >= max_attempts {
                    let exhausted = format!(
                        "max attempts ({max_attempts}) exhausted on step '{}': {reason}",
                        step.id
                    );
                    tracing::error!(job_id = %job.id, workflow_id = %workflow.id, "{exhausted}");
                    self.store
                        .mark_job_dead_letter(job.id, &exhausted, &trace, finished_at_ms)
                        .await?;
                } else {
                    let delay =
                        after.unwrap_or_else(|| retry_policy.delay_for_attempt(next_attempt));
                    let delay_ms = i64::try_from(delay.as_millis()).unwrap_or(i64::MAX);
                    let next_run_at_ms = finished_at_ms.saturating_add(delay_ms);
                    tracing::warn!(
                        job_id = %job.id,
                        workflow_id = %workflow.id,
                        step_id = %step.id,
                        attempt = next_attempt,
                        max_attempts,
                        delay_ms,
                        reason = %reason,
                        "scheduling transient retry"
                    );
                    self.store
                        .schedule_job_retry(
                            job.id,
                            next_attempt,
                            next_run_at_ms,
                            &reason,
                            &trace,
                            finished_at_ms,
                        )
                        .await?;
                }
            }
            NodeOutcome::WaitForInput { request } => {
                tracing::info!(
                    job_id = %job.id,
                    workflow_id = %workflow.id,
                    step_id = %step.id,
                    "step paused waiting for human input"
                );
                self.store
                    .mark_job_waiting_input(job.id, &request, &trace, finished_at_ms)
                    .await?;
            }
            NodeOutcome::FailPermanent { reason } => {
                tracing::error!(
                    job_id = %job.id,
                    workflow_id = %workflow.id,
                    step_id = %step.id,
                    reason = %reason,
                    "step failed permanently; moving job to dead_letter"
                );
                self.store
                    .mark_job_dead_letter(job.id, &reason, &trace, finished_at_ms)
                    .await?;
            }
            NodeOutcome::Complete { summary } => {
                self.store
                    .complete_job(&job, &summary, &trace, finished_at_ms)
                    .await?;
            }
        }

        Ok(())
    }

    async fn advance_or_complete_dynamic(
        &self,
        job: &QueueJob,
        workflow: &WorkflowDefinition,
        trace: &[NodeTraceEntry],
        fallback_summary: JsonValue,
        finished_at_ms: i64,
    ) -> Result<(), EngineError> {
        let next_index = job.step_index + 1;
        if let Some(next_step) = workflow.steps.get(next_index) {
            let next_max_attempts =
                RetryPolicy::from_step_policy(next_step.retry_policy.as_ref()).max_attempts;
            self.store
                .advance_job_step(
                    job.id,
                    next_index,
                    &next_step.id,
                    next_max_attempts,
                    trace,
                    finished_at_ms,
                )
                .await?;
            self.enqueue_notify.notify_one();
        } else {
            self.store
                .complete_job(job, &fallback_summary, trace, finished_at_ms)
                .await?;
        }
        Ok(())
    }
}

fn outcome_trace_fields(outcome: &NodeOutcome) -> (&'static str, Option<String>) {
    match outcome {
        NodeOutcome::Continue | NodeOutcome::ContinueWithOutput { .. } => ("continue", None),
        NodeOutcome::Retry { reason, .. } => ("retry", Some(reason.clone())),
        NodeOutcome::WaitForInput { .. } => ("waiting_input", None),
        NodeOutcome::FailPermanent { reason } => ("fail_permanent", Some(reason.clone())),
        NodeOutcome::Complete { .. } => ("complete", None),
    }
}

/// Errors returned when submitting operator input for a `waiting_input` job.
#[derive(Debug, Error)]
pub enum HumanInputSubmitError {
    #[error("job '{0}' not found")]
    NotFound(JobId),

    #[error("job '{job_id}' is in status '{status}', expected 'waiting_input'")]
    InvalidStatus { job_id: JobId, status: JobStatus },

    #[error("storage error: {0}")]
    Store(#[from] StoreError),

    #[error("workspace error: {0}")]
    Workspace(#[from] WorkspaceError),
}

/// Writes human-submitted output to `steps/<step_id>.json` and resumes a `waiting_input` job
/// to the next workflow step (or completes it if it was the final step).
pub async fn submit_job_human_input(
    store: &dyn WorkflowStore,
    workspaces: &WorkspaceManager,
    enqueue_notify: &Notify,
    job_id: JobId,
    step_output: JsonValue,
) -> Result<Option<QueueJob>, HumanInputSubmitError> {
    let job = store
        .get_job(job_id)
        .await?
        .ok_or(HumanInputSubmitError::NotFound(job_id))?;

    if job.status != JobStatus::WaitingInput {
        return Err(HumanInputSubmitError::InvalidStatus {
            job_id,
            status: job.status,
        });
    }

    let lookup_id = if job.workflow_id.is_empty() {
        job.topic.as_str()
    } else {
        job.workflow_id.as_str()
    };
    let workflow = store.get_workflow(lookup_id).await?;

    let step_id = workflow
        .as_ref()
        .and_then(|wf| wf.steps.get(job.step_index))
        .map(|s| s.id.clone())
        .unwrap_or_else(|| job.current_node_id.clone());

    let workspace = workspaces.open(job_id).await?;
    workspace.write_step_output(&step_id, &step_output).await?;

    let now = now_epoch_ms();
    let mut trace = job.node_trace.clone();
    trace.push(NodeTraceEntry {
        node_id: step_id,
        step_index: job.step_index,
        attempt: job.attempt + 1,
        outcome: "input_submitted".to_string(),
        duration_ms: 0,
        error: None,
        finished_at_ms: now,
    });

    let next_index = job.step_index + 1;
    if let Some(next_step) = workflow.as_ref().and_then(|wf| wf.steps.get(next_index)) {
        let next_max_attempts =
            RetryPolicy::from_step_policy(next_step.retry_policy.as_ref()).max_attempts;
        store
            .advance_job_step(
                job.id,
                next_index,
                &next_step.id,
                next_max_attempts,
                &trace,
                now,
            )
            .await?;
        enqueue_notify.notify_one();
        Ok(store.get_job(job.id).await?)
    } else {
        store.complete_job(&job, &step_output, &trace, now).await?;
        Ok(None)
    }
}

fn log_task_result(res: Result<Result<(), EngineError>, tokio::task::JoinError>) {
    match res {
        Ok(Ok(())) => {}
        Ok(Err(err)) => tracing::error!(%err, "workflow job execution failed"),
        Err(join_err) => tracing::error!(%join_err, "workflow job task panicked or was cancelled"),
    }
}

struct DynamicScheduleEntry {
    trigger_type: String,
    schedule_secs: u64,
    cancel: CancellationToken,
    _handle: JoinHandle<()>,
}

/// Manages periodic and manual execution of registered legacy [`Trigger`]s and
/// live-reloading DB-backed dynamic workflows via [`TriggerCatalog`].
pub struct TriggerScheduler {
    triggers: HashMap<String, Arc<dyn Trigger>>,
    trigger_catalog: Arc<TriggerCatalog>,
    store: Arc<dyn WorkflowStore>,
    registry: Arc<WorkflowRegistry>,
    workspaces: Arc<WorkspaceManager>,
    enqueue_notify: Arc<Notify>,
    dynamic_tasks: Mutex<HashMap<String, DynamicScheduleEntry>>,
    root_cancel: Mutex<Option<CancellationToken>>,
}

impl TriggerScheduler {
    /// Creates a new trigger scheduler backed by a legacy static [`WorkflowRegistry`].
    #[must_use]
    pub fn new(
        store: Arc<dyn WorkflowStore>,
        registry: Arc<WorkflowRegistry>,
        workspaces: Arc<WorkspaceManager>,
        enqueue_notify: Arc<Notify>,
    ) -> Self {
        Self {
            triggers: HashMap::new(),
            trigger_catalog: Arc::new(TriggerCatalog::new()),
            store,
            registry,
            workspaces,
            enqueue_notify,
            dynamic_tasks: Mutex::new(HashMap::new()),
            root_cancel: Mutex::new(None),
        }
    }

    /// Creates a new trigger scheduler for DB-backed dynamic workflows using [`TriggerCatalog`].
    #[must_use]
    pub fn new_dynamic(
        store: Arc<dyn WorkflowStore>,
        trigger_catalog: Arc<TriggerCatalog>,
        workspaces: Arc<WorkspaceManager>,
        enqueue_notify: Arc<Notify>,
    ) -> Self {
        Self {
            triggers: HashMap::new(),
            trigger_catalog,
            store,
            registry: Arc::new(WorkflowRegistry::new()),
            workspaces,
            enqueue_notify,
            dynamic_tasks: Mutex::new(HashMap::new()),
            root_cancel: Mutex::new(None),
        }
    }

    /// Attaches a [`TriggerCatalog`] to an existing scheduler.
    #[must_use]
    pub fn with_trigger_catalog(mut self, trigger_catalog: Arc<TriggerCatalog>) -> Self {
        self.trigger_catalog = trigger_catalog;
        self
    }

    /// Registers a legacy trigger by its unique [`Trigger::id`].
    pub fn register(&mut self, trigger: Arc<dyn Trigger>) {
        self.triggers.insert(trigger.id().to_string(), trigger);
    }

    /// Returns all registered legacy trigger IDs in sorted order.
    #[must_use]
    pub fn trigger_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.triggers.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// Returns `(id, TriggerKind)` descriptors for all registered legacy triggers sorted by ID.
    #[must_use]
    pub fn trigger_descriptors(&self) -> Vec<(String, TriggerKind)> {
        let mut items: Vec<(String, TriggerKind)> = self
            .triggers
            .iter()
            .map(|(id, trigger)| (id.clone(), trigger.kind()))
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        items
    }

    /// Returns the number of currently active dynamic workflow schedule tasks.
    #[must_use]
    pub fn active_dynamic_schedule_count(&self) -> usize {
        self.dynamic_tasks
            .lock()
            .map(|guard| guard.len())
            .unwrap_or(0)
    }

    /// Starts live-reloading background interval tasks for all enabled DB workflows.
    pub async fn start_dynamic_schedules(
        self: &Arc<Self>,
        cancel: CancellationToken,
    ) -> Result<(), StoreError> {
        if let Ok(mut guard) = self.root_cancel.lock() {
            *guard = Some(cancel);
        }
        self.sync_from_store_inner(true).await
    }

    /// Reconciles active background trigger tasks with the current `workflows` table in SQLite.
    ///
    /// - Disabled or deleted workflows have their child cancellation tokens cancelled.
    /// - Newly enabled workflows or workflows whose `trigger_type`/`schedule_secs` changed
    ///   have fresh interval tasks spawned immediately without restarting the server.
    pub async fn sync_from_store(self: &Arc<Self>) -> Result<(), StoreError> {
        self.sync_from_store_inner(false).await
    }

    async fn sync_from_store_inner(
        self: &Arc<Self>,
        poll_immediately: bool,
    ) -> Result<(), StoreError> {
        let root_cancel = self.root_cancel.lock().ok().and_then(|guard| guard.clone());
        let Some(root_cancel) = root_cancel else {
            return Ok(());
        };

        let workflows = self.store.list_workflows().await?;
        let mut desired: HashMap<String, (String, u64)> = HashMap::new();
        for wf in workflows {
            if !wf.enabled {
                continue;
            }
            let Some(secs) = wf.trigger.schedule_secs.filter(|s| *s > 0) else {
                continue;
            };
            if self.trigger_catalog.get(&wf.trigger.trigger_type).is_none() {
                tracing::warn!(
                    workflow_id = %wf.id,
                    trigger_type = %wf.trigger.trigger_type,
                    "skipping schedule for workflow with unknown trigger type"
                );
                continue;
            }
            desired.insert(wf.id, (wf.trigger.trigger_type, secs));
        }

        let mut tasks = self
            .dynamic_tasks
            .lock()
            .map_err(|_| StoreError::Backend("scheduler mutex poisoned".to_string()))?;

        // Cancel removed, disabled, or changed schedule tasks.
        let existing_ids: HashSet<String> = tasks.keys().cloned().collect();
        for wf_id in existing_ids {
            let should_keep = desired.get(&wf_id).zip(tasks.get(&wf_id)).is_some_and(
                |((t_type, secs), entry)| {
                    entry.trigger_type == *t_type && entry.schedule_secs == *secs
                },
            );
            if !should_keep && let Some(entry) = tasks.remove(&wf_id) {
                tracing::info!(workflow_id = %wf_id, "stopping dynamic workflow schedule");
                entry.cancel.cancel();
            }
        }

        // Spawn newly active schedule tasks.
        for (wf_id, (trigger_type, schedule_secs)) in desired {
            if tasks.contains_key(&wf_id) {
                continue;
            }
            let child_cancel = root_cancel.child_token();
            let scheduler = Arc::clone(self);
            let task_wf_id = wf_id.clone();
            let task_token = child_cancel.clone();
            let period = Duration::from_secs(schedule_secs);

            tracing::info!(
                workflow_id = %wf_id,
                %trigger_type,
                schedule_secs,
                "starting dynamic workflow schedule"
            );

            let handle = tokio::spawn(async move {
                let mut ticker = if poll_immediately {
                    tokio::time::interval(period)
                } else {
                    tokio::time::interval_at(tokio::time::Instant::now() + period, period)
                };
                ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

                loop {
                    tokio::select! {
                        () = task_token.cancelled() => {
                            tracing::debug!(workflow_id = %task_wf_id, "dynamic workflow trigger task cancelled");
                            break;
                        }
                        _ = ticker.tick() => {
                            match scheduler.run_workflow_now(&task_wf_id).await {
                                Ok(report) => {
                                    tracing::debug!(
                                        workflow_id = %task_wf_id,
                                        jobs_enqueued = report.jobs_enqueued,
                                        events_skipped = report.events_skipped,
                                        "dynamic workflow trigger poll completed"
                                    );
                                }
                                Err(err) => {
                                    tracing::error!(
                                        workflow_id = %task_wf_id,
                                        %err,
                                        "dynamic workflow trigger poll failed"
                                    );
                                }
                            }
                        }
                    }
                }
            });

            tasks.insert(
                wf_id,
                DynamicScheduleEntry {
                    trigger_type,
                    schedule_secs,
                    cancel: child_cancel,
                    _handle: handle,
                },
            );
        }

        Ok(())
    }

    /// Executes a DB-backed workflow's trigger once immediately and records its
    /// status in `trigger_state` keyed on `workflow_id`.
    pub async fn run_workflow_now(&self, workflow_id: &str) -> Result<TriggerReport, TriggerError> {
        let workflow = self
            .store
            .get_workflow(workflow_id)
            .await?
            .ok_or_else(|| TriggerError::NotFound(workflow_id.to_string()))?;

        let handler = self
            .trigger_catalog
            .get(&workflow.trigger.trigger_type)
            .ok_or_else(|| {
                TriggerError::Execution(format!(
                    "unregistered trigger type '{}' for workflow '{}'",
                    workflow.trigger.trigger_type, workflow.id
                ))
            })?;

        let config = workflow.trigger.config.clone();
        let ctx = TriggerContext {
            trigger_id: workflow.id.clone(),
            workflow: Some(workflow),
            store: Arc::clone(&self.store),
            registry: Arc::clone(&self.registry),
            workspaces: Arc::clone(&self.workspaces),
            enqueue_notify: Arc::clone(&self.enqueue_notify),
        };

        let result = handler.run(&ctx, &config).await;
        self.record_trigger_outcome(workflow_id, &result).await?;
        result
    }

    /// Executes a registered legacy trigger once immediately and persists its run status.
    pub async fn run_trigger_now(&self, trigger_id: &str) -> Result<TriggerReport, TriggerError> {
        let trigger = self
            .triggers
            .get(trigger_id)
            .cloned()
            .ok_or_else(|| TriggerError::NotFound(trigger_id.to_string()))?;

        let ctx = TriggerContext {
            trigger_id: trigger_id.to_string(),
            workflow: None,
            store: Arc::clone(&self.store),
            registry: Arc::clone(&self.registry),
            workspaces: Arc::clone(&self.workspaces),
            enqueue_notify: Arc::clone(&self.enqueue_notify),
        };

        let result = trigger.run(&ctx).await;
        self.record_trigger_outcome(trigger_id, &result).await?;
        result
    }

    async fn record_trigger_outcome(
        &self,
        trigger_id: &str,
        result: &Result<TriggerReport, TriggerError>,
    ) -> Result<(), StoreError> {
        let run_at_ms = now_epoch_ms();
        let existing_cursor = self
            .store
            .get_trigger_state(trigger_id)
            .await?
            .map(|s| s.cursor)
            .unwrap_or_else(|| JsonValue::Object(Map::new()));

        let state = match result {
            Ok(_) => TriggerStateRecord {
                trigger_id: trigger_id.to_string(),
                cursor: existing_cursor,
                last_run_at_ms: Some(run_at_ms),
                last_status: TriggerRunStatus::Ok,
                last_error: None,
            },
            Err(err) => TriggerStateRecord {
                trigger_id: trigger_id.to_string(),
                cursor: existing_cursor,
                last_run_at_ms: Some(run_at_ms),
                last_status: TriggerRunStatus::Error,
                last_error: Some(err.to_string()),
            },
        };
        self.store.upsert_trigger_state(&state).await
    }

    /// Spawns background Tokio tasks for all legacy [`TriggerKind::Interval`] triggers.
    #[must_use]
    pub fn spawn_all(self: &Arc<Self>, cancel: CancellationToken) -> Vec<JoinHandle<()>> {
        let mut handles = Vec::new();

        for (id, trigger) in &self.triggers {
            let TriggerKind::Interval(period) = trigger.kind() else {
                continue;
            };

            let scheduler = Arc::clone(self);
            let trigger_id = id.clone();
            let token = cancel.clone();

            handles.push(tokio::spawn(async move {
                let mut ticker = tokio::time::interval(period.max(Duration::from_millis(50)));
                ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

                loop {
                    tokio::select! {
                        () = token.cancelled() => {
                            tracing::info!(%trigger_id, "trigger task cancelled");
                            break;
                        }
                        _ = ticker.tick() => {
                            match scheduler.run_trigger_now(&trigger_id).await {
                                Ok(report) => {
                                    tracing::debug!(
                                        %trigger_id,
                                        jobs_enqueued = report.jobs_enqueued,
                                        events_skipped = report.events_skipped,
                                        "trigger poll completed"
                                    );
                                }
                                Err(err) => {
                                    tracing::error!(%trigger_id, %err, "trigger poll failed");
                                }
                            }
                        }
                    }
                }
            }));
        }

        handles
    }
}
