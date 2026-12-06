//! Tokio workflow execution engine, job worker loop, and trigger scheduler.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use caviar_protocol::{JobId, NodeTraceEntry, TriggerRunStatus};
use serde_json::{Map, Value as JsonValue};
use thiserror::Error;
use tokio::sync::{Notify, Semaphore};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

use crate::config::WorkerConfig;
use crate::store::{NewQueueJob, QueueJob, StoreError, TriggerStateRecord, WorkflowStore};
use crate::workflow::{
    NodeContext, NodeOutcome, Trigger, TriggerError, TriggerKind, TriggerReport, WorkflowRegistry,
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

/// Context passed to [`Trigger::run`] for deduplication, cursor persistence,
/// and atomic job emission.
pub struct TriggerContext {
    trigger_id: String,
    store: Arc<dyn WorkflowStore>,
    registry: Arc<WorkflowRegistry>,
    workspaces: Arc<WorkspaceManager>,
    enqueue_notify: Arc<Notify>,
}

impl TriggerContext {
    /// Returns the ID of the currently executing trigger.
    #[must_use]
    pub fn trigger_id(&self) -> &str {
        &self.trigger_id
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

    /// Allocates a new UUID v7 job draft and its isolated workspace directory.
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
    workspaces: Arc<WorkspaceManager>,
    enqueue_notify: Arc<Notify>,
    worker_config: WorkerConfig,
}

impl WorkflowEngine {
    /// Creates a new workflow engine instance.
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
            workspaces,
            enqueue_notify: Arc::new(Notify::new()),
            worker_config,
        }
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
        let Some(workflow) = self.registry.get_by_topic(&job.topic) else {
            let reason = format!("no workflow registered for topic '{}'", job.topic);
            tracing::warn!(job_id = %job.id, topic = %job.topic, "{reason}");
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

        let (outcome_label, trace_error) = match &outcome {
            NodeOutcome::Continue | NodeOutcome::ContinueWithOutput { .. } => ("continue", None),
            NodeOutcome::Retry { reason, .. } => ("retry", Some(reason.clone())),
            NodeOutcome::FailPermanent { reason } => ("fail_permanent", Some(reason.clone())),
            NodeOutcome::Complete { .. } => ("complete", None),
        };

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
}

fn log_task_result(res: Result<Result<(), EngineError>, tokio::task::JoinError>) {
    match res {
        Ok(Ok(())) => {}
        Ok(Err(err)) => tracing::error!(%err, "workflow job execution failed"),
        Err(join_err) => tracing::error!(%join_err, "workflow job task panicked or was cancelled"),
    }
}

/// Manages periodic and manual execution of registered [`Trigger`] implementations.
pub struct TriggerScheduler {
    triggers: HashMap<String, Arc<dyn Trigger>>,
    store: Arc<dyn WorkflowStore>,
    registry: Arc<WorkflowRegistry>,
    workspaces: Arc<WorkspaceManager>,
    enqueue_notify: Arc<Notify>,
}

impl TriggerScheduler {
    /// Creates a new trigger scheduler connected to the engine's store and notify channel.
    #[must_use]
    pub fn new(
        store: Arc<dyn WorkflowStore>,
        registry: Arc<WorkflowRegistry>,
        workspaces: Arc<WorkspaceManager>,
        enqueue_notify: Arc<Notify>,
    ) -> Self {
        Self {
            triggers: HashMap::new(),
            store,
            registry,
            workspaces,
            enqueue_notify,
        }
    }

    /// Registers a trigger by its unique [`Trigger::id`].
    pub fn register(&mut self, trigger: Arc<dyn Trigger>) {
        self.triggers.insert(trigger.id().to_string(), trigger);
    }

    /// Returns all registered trigger IDs in sorted order.
    #[must_use]
    pub fn trigger_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.triggers.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// Returns `(id, TriggerKind)` descriptors for all registered triggers sorted by ID.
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

    /// Executes a registered trigger once immediately and persists its run status.
    pub async fn run_trigger_now(&self, trigger_id: &str) -> Result<TriggerReport, TriggerError> {
        let trigger = self
            .triggers
            .get(trigger_id)
            .cloned()
            .ok_or_else(|| TriggerError::NotFound(trigger_id.to_string()))?;

        let ctx = TriggerContext {
            trigger_id: trigger_id.to_string(),
            store: Arc::clone(&self.store),
            registry: Arc::clone(&self.registry),
            workspaces: Arc::clone(&self.workspaces),
            enqueue_notify: Arc::clone(&self.enqueue_notify),
        };

        let result = trigger.run(&ctx).await;
        let run_at_ms = now_epoch_ms();

        let existing_cursor = self
            .store
            .get_trigger_state(trigger_id)
            .await?
            .map(|s| s.cursor)
            .unwrap_or_else(|| JsonValue::Object(Map::new()));

        let state = match &result {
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
        self.store.upsert_trigger_state(&state).await?;

        result
    }

    /// Spawns background Tokio tasks for all [`TriggerKind::Interval`] triggers.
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
