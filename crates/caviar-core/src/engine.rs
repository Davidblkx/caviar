//! Durable job runner.
//!
//! Every job lives in SQLite and advances one node per claimed step: the worker claims a
//! runnable job, runs its current node, and persists the outcome (often together with the
//! events it emitted, in one transaction) before the next step can be claimed. A crash at
//! any point therefore loses at most the step in flight, which runs again on restart.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use caviar_protocol::jobs::{HistoryStatus, JobStatus, RetryMode, TriggerKind};
use caviar_protocol::sse::SseEvent;
use caviar_storage::jobs::{JobRecord, JobRepo, NewJob};
use caviar_storage::workflows::WorkflowRepo;
use caviar_storage::{SqlitePool, time};
use chrono::{DateTime, Timelike, Utc};
use rr_value::RRValue;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::config::ConfigStore;
use crate::domain::DomainServices;
use crate::event_bus::{
    EngineError, EventDispatcher, EventOrigin, JobLineage, SpawnedJob, new_job,
};
use crate::events::{EVENT_JOB_FAILED, EVENT_JOB_WAITING_USER, EventCatalog};
use crate::finance::FinanceService;
use crate::interpolate::{StoredNodeResult, resolve_value};
use crate::node::{
    EmittedEvent, NodeContext, NodeOutcome, NodeRegistry, NodeServices, ON_ERROR_BRANCH,
    RetryPolicy,
};
use crate::packages::PackageService;
use crate::workflow::{
    WorkflowDefinition, WorkflowNode, WorkflowRecord, parse_cron, validate_workflow,
};

/// Longest idle wait before the worker looks for due retries/timers again.
const IDLE_SWEEP: Duration = Duration::from_secs(5);
const CRON_TICK: Duration = Duration::from_secs(15);
const WORKSPACE_SWEEP: Duration = Duration::from_secs(3600);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(15);
/// Delay before a step whose result could not be saved runs again.
const INTERNAL_ERROR_BACKOFF: chrono::TimeDelta = chrono::TimeDelta::seconds(30);
const DEFAULT_MAX_CONCURRENT_JOBS: usize = 2;
const KEEP_24H_HOURS: u64 = 24;

/// One node execution, appended to the job's trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeTraceEntry {
    pub node_id: String,
    pub node_key: String,
    pub attempt: u32,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub duration_ms: u64,
    /// `next`, `complete`, `wait_user`, `wait_until`, `retry` or `fail`.
    pub outcome: String,
    pub branch: Option<String>,
    pub error: Option<String>,
}

fn outcome_kind(outcome: &NodeOutcome) -> &'static str {
    match outcome {
        NodeOutcome::Next { .. } => "next",
        NodeOutcome::Complete { .. } => "complete",
        NodeOutcome::WaitUser { .. } => "wait_user",
        NodeOutcome::WaitUntil { .. } => "wait_until",
        NodeOutcome::Retry { .. } => "retry",
        NodeOutcome::Fail { .. } => "fail",
    }
}

type Results = HashMap<String, StoredNodeResult>;

/// What the engine needs from the rest of the application.
#[derive(Clone)]
pub struct EngineDeps {
    pub db: SqlitePool,
    pub config: Arc<ConfigStore>,
    pub registry: Arc<NodeRegistry>,
    pub events: Arc<EventCatalog>,
    pub services: Arc<NodeServices>,
    pub sse: crate::sse::SseHub,
}

pub struct Engine {
    jobs: JobRepo,
    workflows: WorkflowRepo,
    config: Arc<ConfigStore>,
    registry: Arc<NodeRegistry>,
    events: Arc<EventCatalog>,
    services: Arc<NodeServices>,
    sse: crate::sse::SseHub,
    notify: Arc<Notify>,
    dispatcher: EventDispatcher,
    domain: Arc<DomainServices>,
    /// Cron minute each workflow last fired in.
    cron_last_fired: Mutex<HashMap<Uuid, DateTime<Utc>>>,
}

/// Running engine tasks; [`shutdown`](Self::shutdown) stops them gracefully.
pub struct EngineHandle {
    cancel: CancellationToken,
    tasks: Vec<JoinHandle<()>>,
}

impl EngineHandle {
    /// Stops claiming new work and waits (up to 15 s) for steps in flight to finish.
    pub async fn shutdown(self) {
        self.cancel.cancel();
        for task in self.tasks {
            if let Err(e) = task.await
                && e.is_panic()
            {
                tracing::error!(error = %e, "engine task panicked");
            }
        }
    }
}

impl Engine {
    pub fn new(deps: EngineDeps) -> Self {
        let notify = Arc::new(Notify::new());
        let dispatcher = EventDispatcher::new(deps.config.clone(), notify.clone());
        let domain = Arc::new(DomainServices {
            finance: Arc::new(FinanceService::new(
                deps.db.clone(),
                deps.config.clone(),
                dispatcher.clone(),
                deps.sse.clone(),
            )),
            packages: Arc::new(PackageService::new(
                deps.db.clone(),
                dispatcher.clone(),
                deps.sse.clone(),
            )),
        });
        Self {
            jobs: JobRepo::new(deps.db.clone()),
            workflows: WorkflowRepo::new(deps.db),
            dispatcher,
            domain,
            config: deps.config,
            registry: deps.registry,
            events: deps.events,
            services: deps.services,
            sse: deps.sse,
            notify,
            cron_last_fired: Mutex::new(HashMap::new()),
        }
    }

    /// Finance and package services, shared with the API.
    pub fn domain(&self) -> &Arc<DomainServices> {
        &self.domain
    }

    pub fn dispatcher(&self) -> &EventDispatcher {
        &self.dispatcher
    }

    pub fn sse(&self) -> &crate::sse::SseHub {
        &self.sse
    }

    pub fn jobs(&self) -> &JobRepo {
        &self.jobs
    }

    fn pool(&self) -> &SqlitePool {
        self.jobs.pool()
    }

    /// Crash recovery: steps interrupted by a previous process run again.
    pub async fn recover(&self) -> Result<u64, EngineError> {
        let reset = self.jobs.reset_running_to_ready().await?;
        if reset > 0 {
            tracing::warn!(count = reset, "re-queued jobs interrupted by a restart");
        }
        Ok(reset)
    }

    /// Recovers, then starts the worker loop, cron scheduler and workspace sweeper.
    pub async fn start(self: &Arc<Self>) -> Result<EngineHandle, EngineError> {
        self.recover().await?;
        let cancel = CancellationToken::new();
        let tasks = vec![
            tokio::spawn(self.clone().worker_loop(cancel.clone())),
            tokio::spawn(self.clone().cron_loop(cancel.clone())),
            tokio::spawn(self.clone().sweep_loop(cancel.clone())),
        ];
        Ok(EngineHandle { cancel, tasks })
    }

    // ------------------------------------------------------------------ triggers

    async fn load_workflow(&self, id: Uuid) -> Result<WorkflowRecord, EngineError> {
        let row = self
            .workflows
            .get(id)
            .await?
            .ok_or(EngineError::WorkflowNotFound(id))?;
        Ok(WorkflowRecord::from_row(row)?)
    }

    /// Validates `workflow` and builds a root job for it without queueing it.
    fn prepare_root(
        &self,
        workflow: &WorkflowRecord,
        trigger_kind: TriggerKind,
        trigger_source: String,
        input: &RRValue,
    ) -> Result<NewJob, EngineError> {
        let entry = validate_workflow(
            &workflow.definition,
            workflow.cron.as_deref(),
            &workflow.subscribed_events,
            &self.registry,
            &self.events,
        )
        .map_err(EngineError::InvalidWorkflow)?;
        Ok(new_job(
            workflow,
            entry,
            trigger_kind,
            trigger_source,
            JobLineage::root(),
            input,
        )?)
    }

    /// Queues a prepared job and wakes the worker. Returns the job as queued: read
    /// before the worker is woken, since a fast job may be archived right after.
    pub async fn submit(&self, job: &NewJob) -> Result<JobRecord, EngineError> {
        let job = self.jobs.insert(job).await?;
        self.announce_ready(&job);
        Ok(job)
    }

    /// Starts a root job (manual or cron) for a workflow that passes validation.
    pub async fn start_job(
        &self,
        workflow: &WorkflowRecord,
        trigger_kind: TriggerKind,
        trigger_source: String,
        input: &RRValue,
    ) -> Result<JobRecord, EngineError> {
        let job = self.prepare_root(workflow, trigger_kind, trigger_source, input)?;
        self.submit(&job).await
    }

    /// A manual job, validated but not queued: its id is known, so files can be put in
    /// its workspace before [`submit`](Self::submit).
    pub async fn prepare_manual(
        &self,
        workflow_id: Uuid,
        input: &RRValue,
    ) -> Result<NewJob, EngineError> {
        let workflow = self.load_workflow(workflow_id).await?;
        self.prepare_root(&workflow, TriggerKind::Manual, "manual".into(), input)
    }

    /// Runs a workflow now with `input` as `$input`. Returns the job as queued.
    pub async fn trigger_manual(
        &self,
        workflow_id: Uuid,
        input: &RRValue,
    ) -> Result<JobRecord, EngineError> {
        let job = self.prepare_manual(workflow_id, input).await?;
        self.submit(&job).await
    }

    /// Dispatches an event from outside any job (e.g. `POST /events/emit`). Returns the
    /// jobs it started.
    pub async fn emit_event(&self, event: EmittedEvent) -> Result<Vec<Uuid>, EngineError> {
        let mut tx = caviar_storage::begin_write(self.pool()).await?;
        let spawned = self
            .dispatcher
            .dispatch_in_tx(&mut tx, &[event], None)
            .await?;
        tx.commit().await?;
        self.announce_spawned(&spawned);
        Ok(spawned.iter().map(|s| s.job_id).collect())
    }

    /// Stops a job in any state and archives it as `cancelled`. A step still running
    /// finishes, but its result and events are discarded.
    pub async fn cancel(&self, job_id: Uuid) -> Result<(), EngineError> {
        let job = self
            .jobs
            .get(job_id)
            .await?
            .ok_or(EngineError::JobNotFound(job_id))?;
        self.archive_by_user(&job, HistoryStatus::Cancelled, Some("cancelled by user"))
            .await
    }

    /// Removes a failed job from the dead-letter queue, archiving it as `failed`.
    pub async fn dismiss(&self, job_id: Uuid) -> Result<(), EngineError> {
        let job = self
            .jobs
            .get(job_id)
            .await?
            .ok_or(EngineError::JobNotFound(job_id))?;
        if job.status != JobStatus::Failed {
            return Err(EngineError::InvalidState(format!(
                "only failed jobs can be dismissed (job is {})",
                job.status
            )));
        }
        self.archive_by_user(&job, HistoryStatus::Failed, job.last_error.as_deref())
            .await
    }

    async fn archive_by_user(
        &self,
        job: &JobRecord,
        status: HistoryStatus,
        reason: Option<&str>,
    ) -> Result<(), EngineError> {
        let archived = self
            .jobs
            .archive_to_history(job.id, job.status, status, "null", &job.trace_json, reason)
            .await?;
        if !archived {
            return Err(EngineError::InvalidState(
                "the job changed state meanwhile; try again".into(),
            ));
        }
        if let Err(e) = self
            .services
            .workspaces
            .open_job(job.id)
            .delete_workspace()
            .await
        {
            tracing::warn!(job_id = %job.id, error = %e, "could not delete the job workspace");
        }
        self.sse.send(SseEvent::JobArchived {
            job_id: job.id,
            workflow_id: job.workflow_id,
            status,
        });
        Ok(())
    }

    /// Hands a person's response to a job waiting for one. Returns the job as requeued.
    pub async fn resume(&self, job_id: Uuid, payload: &RRValue) -> Result<JobRecord, EngineError> {
        let payload_json = serde_json::to_string(payload)?;
        let Some(job) = self.jobs.resume_waiting_user(job_id, &payload_json).await? else {
            return Err(match self.jobs.get(job_id).await? {
                None => EngineError::JobNotFound(job_id),
                Some(job) => EngineError::InvalidState(format!(
                    "job is {}, not waiting for a response",
                    job.status
                )),
            });
        };
        self.announce_ready(&job);
        Ok(job)
    }

    /// Retries a job from the dead-letter queue. Returns the job as requeued.
    pub async fn retry_failed(
        &self,
        job_id: Uuid,
        mode: RetryMode,
    ) -> Result<JobRecord, EngineError> {
        let job = self
            .jobs
            .get(job_id)
            .await?
            .ok_or(EngineError::JobNotFound(job_id))?;
        if job.status != JobStatus::Failed {
            return Err(EngineError::InvalidState(format!(
                "only failed jobs can be retried (job is {})",
                job.status
            )));
        }
        let requeued = match mode {
            RetryMode::Step => self.jobs.retry_failed_step(job_id).await?,
            RetryMode::Latest => {
                let workflow = self.load_workflow(job.workflow_id).await?;
                let entry = validate_workflow(
                    &workflow.definition,
                    workflow.cron.as_deref(),
                    &workflow.subscribed_events,
                    &self.registry,
                    &self.events,
                )
                .map_err(EngineError::InvalidWorkflow)?;
                let snapshot = serde_json::to_string(&workflow.definition)?;
                self.jobs
                    .restart_failed_on_latest(job_id, &workflow.name, &snapshot, &entry)
                    .await?
            }
        };
        let job =
            requeued.ok_or_else(|| EngineError::InvalidState("job is no longer failed".into()))?;
        self.announce_ready(&job);
        Ok(job)
    }

    /// Announces a job that was just made ready and wakes the worker. Callers get the
    /// record from the write itself: once the worker runs, a fast job can leave the queue.
    fn announce_ready(&self, job: &JobRecord) {
        self.sse.send(SseEvent::JobUpdated {
            job_id: job.id,
            workflow_id: job.workflow_id,
            status: job.status,
        });
        self.dispatcher.notify_worker();
    }

    // ------------------------------------------------------------------ execution

    /// Claims and runs one step if a job is runnable at `now`. Returns whether one ran.
    pub async fn tick_at(&self, now: DateTime<Utc>) -> Result<bool, EngineError> {
        match self.jobs.claim_next_ready(now).await? {
            Some(job) => {
                self.run_claimed(job).await;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Runs steps until nothing is runnable right now (tests and tooling).
    pub async fn run_until_idle(&self) -> Result<usize, EngineError> {
        let mut steps = 0;
        while self.tick_at(time::now()).await? {
            steps += 1;
        }
        Ok(steps)
    }

    /// Runs a claimed step. If its result cannot be saved, the step is rescheduled.
    async fn run_claimed(&self, job: JobRecord) {
        let (id, attempt, trace) = (job.id, job.attempt, job.trace_json.clone());
        if let Err(e) = self.execute_single_step(job).await {
            tracing::error!(job_id = %id, error = %e, "could not save job step; rescheduling");
            let retry_at = time::now() + INTERNAL_ERROR_BACKOFF;
            if let Err(e2) = self
                .jobs
                .set_waiting_retry(
                    id,
                    attempt,
                    retry_at,
                    &format!("internal error: {e}"),
                    &trace,
                )
                .await
            {
                tracing::error!(job_id = %id, error = %e2, "could not reschedule job; it runs again after a restart");
            }
        }
    }

    async fn execute_single_step(&self, job: JobRecord) -> Result<(), EngineError> {
        let mut trace: Vec<NodeTraceEntry> = serde_json::from_str(&job.trace_json)?;
        let mut results: Results = serde_json::from_str(&job.results_json)?;
        let definition: WorkflowDefinition = match serde_json::from_str(&job.workflow_snapshot_json)
        {
            Ok(d) => d,
            Err(e) => {
                let error = format!("workflow snapshot cannot be read: {e}");
                return self.fail_job(&job, &trace, &error, &[]).await;
            }
        };
        let Some(step) = definition.nodes.get(&job.current_node_id) else {
            let error = format!("node `{}` is not in the workflow", job.current_node_id);
            return self.fail_job(&job, &trace, &error, &[]).await;
        };

        // A timer on an unconnected branch parks the job on the node that already ran:
        // waking up just finishes the job.
        if let Some(done) = results.get(&step.id) {
            let value = done.value.clone();
            return self.complete(&job, value, Vec::new(), &trace).await;
        }

        let started_at = time::now();
        let node = self.registry.get(&step.node_key);
        let outcome = match &node {
            None => NodeOutcome::fail(format!("unknown node type `{}`", step.node_key)),
            Some(node) => match self.node_context(&job, step, &trace, &results) {
                Err(e) => NodeOutcome::fail(format!("job data cannot be read: {e}")),
                Ok(ctx) => {
                    let input = if node.skips_auto_interpolation() {
                        Ok(step.input.clone())
                    } else {
                        resolve_value(&step.input, &ctx.scope())
                    };
                    match input {
                        Err(e) => NodeOutcome::fail(format!("could not resolve input: {e}")),
                        Ok(input) => {
                            let node = node.clone();
                            // A panicking node fails its step instead of the worker.
                            match tokio::spawn(async move { node.run(&ctx, input).await }).await {
                                Ok(outcome) => outcome,
                                Err(e) => NodeOutcome::fail(format!("node crashed: {e}")),
                            }
                        }
                    }
                }
            },
        };
        let finished_at = time::now();

        trace.push(NodeTraceEntry {
            node_id: step.id.clone(),
            node_key: step.node_key.clone(),
            attempt: job.attempt,
            started_at,
            finished_at,
            duration_ms: u64::try_from((finished_at - started_at).num_milliseconds()).unwrap_or(0),
            outcome: outcome_kind(&outcome).into(),
            branch: match &outcome {
                NodeOutcome::Next { branch, .. } | NodeOutcome::WaitUntil { branch, .. } => {
                    Some(branch.clone())
                }
                _ => None,
            },
            error: match &outcome {
                NodeOutcome::Retry { reason, .. } | NodeOutcome::Fail { reason, .. } => {
                    Some(reason.clone())
                }
                _ => None,
            },
        });
        self.sse.send(SseEvent::JobStep {
            job_id: job.id,
            workflow_id: job.workflow_id,
            node_id: step.id.clone(),
            outcome: outcome_kind(&outcome).into(),
            branch: trace.last().and_then(|t| t.branch.clone()),
        });

        match outcome {
            NodeOutcome::Next {
                branch,
                value,
                events,
            } => {
                let target = step.branches.get(&branch).cloned();
                results.insert(
                    step.id.clone(),
                    StoredNodeResult {
                        branch,
                        value: value.clone(),
                    },
                );
                match target {
                    Some(next) => self.advance(&job, &next, &results, &trace, &events).await,
                    None => self.complete(&job, value, events, &trace).await,
                }
            }
            NodeOutcome::Complete { value, events } => {
                self.complete(&job, value, events, &trace).await
            }
            NodeOutcome::WaitUser { prompt } => {
                let event = EmittedEvent::new(
                    EVENT_JOB_WAITING_USER,
                    self.job_event_data(
                        &job,
                        &step.id,
                        [
                            ("title", RRValue::from(prompt.title.as_str())),
                            ("message", RRValue::from(prompt.message.as_str())),
                        ],
                    ),
                );
                let mut tx = caviar_storage::begin_write(self.pool()).await?;
                if !JobRepo::set_waiting_user_in_tx(
                    &mut tx,
                    job.id,
                    &serde_json::to_string(&prompt)?,
                    &serde_json::to_string(&trace)?,
                )
                .await?
                {
                    self.discard_stale_step(&job);
                    return Ok(());
                }
                let spawned = self
                    .dispatcher
                    .dispatch_in_tx(&mut tx, &[event], Some(&origin(&job)))
                    .await?;
                tx.commit().await?;
                self.announce_spawned(&spawned);
                self.sse.send(SseEvent::JobWaitingUser {
                    job_id: job.id,
                    workflow_id: job.workflow_id,
                    node_id: step.id.clone(),
                    title: prompt.title,
                });
                Ok(())
            }
            NodeOutcome::WaitUntil {
                wake_at,
                branch,
                value,
            } => {
                // Unconnected: stay on this node, whose stored result completes the job.
                let next = step
                    .branches
                    .get(&branch)
                    .cloned()
                    .unwrap_or_else(|| step.id.clone());
                results.insert(step.id.clone(), StoredNodeResult { branch, value });
                if !self
                    .jobs
                    .set_waiting_time(
                        job.id,
                        wake_at,
                        &next,
                        &serde_json::to_string(&results)?,
                        &serde_json::to_string(&trace)?,
                    )
                    .await?
                {
                    self.discard_stale_step(&job);
                    return Ok(());
                }
                self.sse_status(&job, JobStatus::WaitingTime);
                Ok(())
            }
            NodeOutcome::Retry { reason, after } => {
                let policy = step
                    .retry_override
                    .clone()
                    .or_else(|| node.as_ref().map(|n| n.default_retry_policy()))
                    .unwrap_or_else(RetryPolicy::none);
                let next_attempt = job.attempt + 1;
                if next_attempt <= policy.max_attempts {
                    let delay = after.unwrap_or_else(|| policy.delay_for_attempt(next_attempt));
                    let now = time::now();
                    let at = chrono::TimeDelta::from_std(delay)
                        .ok()
                        .and_then(|d| now.checked_add_signed(d))
                        .unwrap_or(DateTime::<Utc>::MAX_UTC);
                    tracing::info!(job_id = %job.id, node = %step.id, attempt = next_attempt, %reason, "step will be retried");
                    if !self
                        .jobs
                        .set_waiting_retry(
                            job.id,
                            next_attempt,
                            at,
                            &reason,
                            &serde_json::to_string(&trace)?,
                        )
                        .await?
                    {
                        self.discard_stale_step(&job);
                        return Ok(());
                    }
                    self.sse_status(&job, JobStatus::WaitingRetry);
                    self.dispatcher.notify_worker();
                    Ok(())
                } else {
                    let reason = if policy.max_attempts == 0 {
                        reason
                    } else {
                        format!("{reason} (gave up after {} retries)", policy.max_attempts)
                    };
                    self.fail_step(&job, step, results, &trace, &reason, &[])
                        .await
                }
            }
            NodeOutcome::Fail { reason, events } => {
                self.fail_step(&job, step, results, &trace, &reason, &events)
                    .await
            }
        }
    }

    fn node_context(
        &self,
        job: &JobRecord,
        step: &WorkflowNode,
        trace: &[NodeTraceEntry],
        results: &Results,
    ) -> Result<NodeContext, serde_json::Error> {
        // `$` is the output of the most recent other node that produced a result.
        let prev_output = trace
            .iter()
            .rev()
            .filter(|t| t.node_id != step.id)
            .find_map(|t| results.get(&t.node_id))
            .map(|r| r.value.clone());
        Ok(NodeContext {
            job_id: job.id,
            workflow_id: job.workflow_id,
            correlation_id: job.correlation_id,
            event_depth: job.event_depth,
            node_id: step.id.clone(),
            attempt: job.attempt,
            workspace: self.services.workspaces.open_job(job.id),
            config: self.config.clone(),
            services: self.services.clone(),
            domain: self.domain.clone(),
            origin: origin(job),
            resume_payload: job
                .resume_payload_json
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?,
            job_input: serde_json::from_str(&job.input_json)?,
            prev_output,
            node_results: results.clone(),
        })
    }

    fn job_event_data<const N: usize>(
        &self,
        job: &JobRecord,
        node_id: &str,
        extra: [(&str, RRValue); N],
    ) -> RRValue {
        let mut data = RRValue::empty_map();
        let fields = [
            ("job_id", RRValue::from(job.id.to_string())),
            ("workflow_id", RRValue::from(job.workflow_id.to_string())),
            ("workflow_name", RRValue::from(job.workflow_name.as_str())),
            ("node_id", RRValue::from(node_id)),
        ];
        for (key, value) in fields.into_iter().chain(extra) {
            // Keys are plain identifiers, so setting them cannot fail.
            let _ = data.set_path(key, value);
        }
        data
    }

    /// The job stopped being `running` while its step ran (e.g. it was cancelled): its
    /// result and events are dropped.
    fn discard_stale_step(&self, job: &JobRecord) {
        tracing::warn!(
            job_id = %job.id,
            node = %job.current_node_id,
            "job is no longer running; discarding its step result"
        );
    }

    /// Publishes jobs created by event dispatch (after commit) and wakes the worker.
    fn announce_spawned(&self, spawned: &[SpawnedJob]) {
        for job in spawned {
            self.sse.send(SseEvent::JobUpdated {
                job_id: job.job_id,
                workflow_id: job.workflow_id,
                status: JobStatus::Ready,
            });
        }
        self.dispatcher.notify_worker();
    }

    fn sse_status(&self, job: &JobRecord, status: JobStatus) {
        self.sse.send(SseEvent::JobUpdated {
            job_id: job.id,
            workflow_id: job.workflow_id,
            status,
        });
    }

    /// Moves to `next` and dispatches the step's events, atomically.
    async fn advance(
        &self,
        job: &JobRecord,
        next: &str,
        results: &Results,
        trace: &[NodeTraceEntry],
        events: &[EmittedEvent],
    ) -> Result<(), EngineError> {
        let mut tx = caviar_storage::begin_write(self.pool()).await?;
        // Update first: a job cancelled meanwhile rolls back without emitting anything.
        if !JobRepo::update_step_in_tx(
            &mut tx,
            job.id,
            next,
            &serde_json::to_string(results)?,
            &serde_json::to_string(trace)?,
        )
        .await?
        {
            self.discard_stale_step(job);
            return Ok(());
        }
        let spawned = self
            .dispatcher
            .dispatch_in_tx(&mut tx, events, Some(&origin(job)))
            .await?;
        tx.commit().await?;
        self.sse_status(job, JobStatus::Ready);
        self.announce_spawned(&spawned);
        Ok(())
    }

    /// Archives the job as completed with `value` and dispatches its events, atomically.
    async fn complete(
        &self,
        job: &JobRecord,
        value: RRValue,
        events: Vec<EmittedEvent>,
        trace: &[NodeTraceEntry],
    ) -> Result<(), EngineError> {
        let mut tx = caviar_storage::begin_write(self.pool()).await?;
        if !JobRepo::archive_to_history_in_tx(
            &mut tx,
            job.id,
            JobStatus::Running,
            HistoryStatus::Completed,
            &serde_json::to_string(&value)?,
            &serde_json::to_string(trace)?,
            None,
        )
        .await?
        {
            self.discard_stale_step(job);
            return Ok(());
        }
        let spawned = self
            .dispatcher
            .dispatch_in_tx(&mut tx, &events, Some(&origin(job)))
            .await?;
        tx.commit().await?;
        self.sse.send(SseEvent::JobArchived {
            job_id: job.id,
            workflow_id: job.workflow_id,
            status: HistoryStatus::Completed,
        });
        self.announce_spawned(&spawned);
        self.apply_retention(job.id).await;
        Ok(())
    }

    /// A step failed for good: follow `on_error` if wired, otherwise fail the job.
    async fn fail_step(
        &self,
        job: &JobRecord,
        step: &WorkflowNode,
        mut results: Results,
        trace: &[NodeTraceEntry],
        reason: &str,
        events: &[EmittedEvent],
    ) -> Result<(), EngineError> {
        if let Some(target) = step.branches.get(ON_ERROR_BRANCH) {
            let mut value = RRValue::empty_map();
            let _ = value.set_path("error", reason);
            let _ = value.set_path("node_id", step.id.as_str());
            let _ = value.set_path("attempts", i64::from(job.attempt));
            results.insert(
                step.id.clone(),
                StoredNodeResult {
                    branch: ON_ERROR_BRANCH.into(),
                    value,
                },
            );
            tracing::info!(job_id = %job.id, node = %step.id, %reason, "step failed; following on_error");
            return self.advance(job, target, &results, trace, events).await;
        }
        self.fail_job(job, trace, reason, events).await
    }

    /// Moves the job to the dead-letter queue (workspace kept for inspection) and emits
    /// `system.job.failed`, atomically.
    async fn fail_job(
        &self,
        job: &JobRecord,
        trace: &[NodeTraceEntry],
        reason: &str,
        node_events: &[EmittedEvent],
    ) -> Result<(), EngineError> {
        tracing::warn!(job_id = %job.id, workflow = %job.workflow_name, node = %job.current_node_id, %reason, "job failed");
        let mut events = node_events.to_vec();
        events.push(EmittedEvent::new(
            EVENT_JOB_FAILED,
            self.job_event_data(
                job,
                &job.current_node_id,
                [("error", RRValue::from(reason))],
            ),
        ));
        let mut tx = caviar_storage::begin_write(self.pool()).await?;
        if !JobRepo::set_failed_in_tx(&mut tx, job.id, reason, &serde_json::to_string(trace)?)
            .await?
        {
            self.discard_stale_step(job);
            return Ok(());
        }
        let spawned = self
            .dispatcher
            .dispatch_in_tx(&mut tx, &events, Some(&origin(job)))
            .await?;
        tx.commit().await?;
        self.sse_status(job, JobStatus::Failed);
        self.announce_spawned(&spawned);
        Ok(())
    }

    async fn retention(&self) -> String {
        self.config
            .get_string("engine.workspace_retention")
            .await
            .unwrap_or_else(|| "delete_on_success".into())
    }

    async fn apply_retention(&self, job_id: Uuid) {
        if self.retention().await == "delete_on_success"
            && let Err(e) = self
                .services
                .workspaces
                .open_job(job_id)
                .delete_workspace()
                .await
        {
            tracing::warn!(%job_id, error = %e, "could not delete job workspace");
        }
    }

    /// With `keep_24h` retention, removes workspaces of finished jobs older than 24 h.
    pub async fn sweep_workspaces(&self) -> Result<usize, EngineError> {
        if self.retention().await != "keep_24h" {
            return Ok(0);
        }
        let active: HashSet<Uuid> = self.jobs.list_ids().await?.into_iter().collect();
        self.services
            .workspaces
            .cleanup_expired(KEEP_24H_HOURS, &active)
            .await
            .map_err(|e| EngineError::InvalidState(format!("workspace sweep failed: {e}")))
    }

    // ------------------------------------------------------------------ cron

    /// Starts a job for every active cron workflow due in `now`'s minute (in the configured
    /// `general.timezone`), at most once per workflow per minute. Returns the new job ids.
    pub async fn cron_tick(&self, now: DateTime<Utc>) -> Result<Vec<Uuid>, EngineError> {
        let minute = now
            .with_second(0)
            .and_then(|t| t.with_nanosecond(0))
            .unwrap_or(now);
        let tz = self.config.timezone().await;
        let local = minute.with_timezone(&tz);

        let mut started = Vec::new();
        let mut last_fired = self.cron_last_fired.lock().await;
        for row in self.workflows.list_active_with_cron().await? {
            let Some(expr) = row.cron.clone() else {
                continue;
            };
            if last_fired.get(&row.id) == Some(&minute) {
                continue;
            }
            let cron = match parse_cron(&expr) {
                Ok(cron) => cron,
                Err(e) => {
                    tracing::warn!(workflow_id = %row.id, cron = %expr, error = %e, "invalid cron");
                    continue;
                }
            };
            if !cron.is_time_matching(&local).unwrap_or(false) {
                continue;
            }
            last_fired.insert(row.id, minute);
            let workflow_id = row.id;
            let record = WorkflowRecord::from_row(row)?;
            let mut input = RRValue::empty_map();
            let _ = input.set_path("scheduled_at", local.to_rfc3339());
            match self
                .start_job(&record, TriggerKind::Cron, expr, &input)
                .await
            {
                Ok(job) => started.push(job.id),
                Err(e) => tracing::error!(%workflow_id, error = %e, "cron could not start job"),
            }
        }
        Ok(started)
    }

    // ------------------------------------------------------------------ loops

    async fn max_concurrent(&self) -> usize {
        self.config
            .get_i64("engine.max_concurrent_jobs")
            .await
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n > 0)
            .unwrap_or(DEFAULT_MAX_CONCURRENT_JOBS)
    }

    async fn idle_wait(&self) -> Duration {
        match self.jobs.next_due_at().await {
            Ok(Some(due)) => (due - time::now())
                .to_std()
                .unwrap_or(Duration::ZERO)
                .clamp(Duration::from_millis(10), IDLE_SWEEP),
            _ => IDLE_SWEEP,
        }
    }

    async fn worker_loop(self: Arc<Self>, cancel: CancellationToken) {
        let mut running: JoinSet<()> = JoinSet::new();
        loop {
            while let Some(done) = running.try_join_next() {
                if let Err(e) = done {
                    tracing::error!(error = %e, "job step task failed");
                }
            }
            // Read on every pass so a config change applies immediately.
            if running.len() >= self.max_concurrent().await {
                tokio::select! {
                    _ = running.join_next() => {}
                    _ = cancel.cancelled() => break,
                }
                continue;
            }
            match self.jobs.claim_next_ready(time::now()).await {
                Ok(Some(job)) => {
                    let engine = self.clone();
                    running.spawn(async move { engine.run_claimed(job).await });
                }
                Ok(None) => {
                    let wait = self.idle_wait().await;
                    tokio::select! {
                        _ = self.notify.notified() => {}
                        _ = tokio::time::sleep(wait) => {}
                        Some(_) = running.join_next(), if !running.is_empty() => {}
                        _ = cancel.cancelled() => break,
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "could not claim a job");
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                        _ = cancel.cancelled() => break,
                    }
                }
            }
        }
        if !running.is_empty() {
            tracing::info!(
                in_flight = running.len(),
                "waiting for running steps to finish"
            );
            let drain = async { while running.join_next().await.is_some() {} };
            if tokio::time::timeout(SHUTDOWN_GRACE, drain).await.is_err() {
                tracing::warn!("steps still running after the grace period; they rerun on restart");
                running.abort_all();
            }
        }
    }

    async fn cron_loop(self: Arc<Self>, cancel: CancellationToken) {
        loop {
            if let Err(e) = self.cron_tick(time::now()).await {
                tracing::error!(error = %e, "cron tick failed");
            }
            tokio::select! {
                _ = tokio::time::sleep(CRON_TICK) => {}
                _ = cancel.cancelled() => break,
            }
        }
    }

    async fn sweep_loop(self: Arc<Self>, cancel: CancellationToken) {
        loop {
            match self.sweep_workspaces().await {
                Ok(0) => {}
                Ok(n) => tracing::info!(removed = n, "removed expired job workspaces"),
                Err(e) => tracing::warn!(error = %e, "workspace sweep failed"),
            }
            tokio::select! {
                _ = tokio::time::sleep(WORKSPACE_SWEEP) => {}
                _ = cancel.cancelled() => break,
            }
        }
    }
}

fn origin(job: &JobRecord) -> EventOrigin {
    EventOrigin::from_job(
        job.correlation_id,
        job.event_depth,
        &job.ancestor_workflow_ids,
        job.workflow_id,
    )
}
