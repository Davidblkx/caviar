//! Durable job runner.
//!
//! Every job lives in SQLite and advances one node per claimed step: the worker claims a
//! runnable job, runs its current node, and persists the outcome (often together with the
//! events it emitted, in one transaction) before the next step can be claimed. A crash at
//! any point therefore loses at most the step in flight, which runs again on restart.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use caviar_protocol::debug::{DebugAdvanceAction, DebugPreviewResponse};
use caviar_protocol::jobs::{HistoryStatus, JobStatus, RetryMode, TriggerKind};
use caviar_protocol::sse::SseEvent;
use caviar_storage::jobs::{ChildLink, ChildRecord, ChildState, JobRecord, JobRepo, NewJob};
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
use crate::custom_types::CustomTypeService;
use crate::debug::DebugState;
use crate::domain::DomainServices;
use crate::event_bus::{
    DEFAULT_MAX_EVENT_DEPTH, EngineError, EventDispatcher, EventOrigin, JobLineage, SpawnedJob,
    new_job,
};
use crate::events::{EVENT_JOB_FAILED, EVENT_JOB_WAITING_USER, EventCatalog};
use crate::expr::{eval_bool, eval_expr, parse_expr};
use crate::finance::FinanceService;
use crate::interpolate::{
    InterpolationScope, JobMetaRef, StoredNodeResult, resolve_str, resolve_value,
};
use crate::node::{
    ChildErrorPolicy, DebugContext, EmittedEvent, INVOKE_WORKFLOW_KEY, Node, NodeContext,
    NodeField, NodeOutcome, NodeRegistry, NodeServices, ON_ERROR_BRANCH, RetryPolicy,
};
use crate::packages::PackageService;
use crate::tickets::TicketService;
use crate::workflow::{
    SWITCH_DEFAULT_BRANCH, WorkflowDefinition, WorkflowNode, WorkflowRecord, parse_cron,
    switch_case_expression, validate_workflow,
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
const FAIL_FAST_CANCEL_REASON: &str = "cancelled: another child job failed (fail_fast)";

/// One node execution, appended to the job's trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeTraceEntry {
    pub node_id: String,
    pub node_key: String,
    pub attempt: u32,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub duration_ms: u64,
    /// `next`, `complete`, `wait_user`, `wait_until`, `retry`, `fail` or `waiting_children`.
    pub outcome: String,
    pub branch: Option<String>,
    pub error: Option<String>,
    /// Partial output of a failed or retried attempt (absent in older traces).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<RRValue>,
}

fn outcome_kind(outcome: &NodeOutcome) -> &'static str {
    match outcome {
        NodeOutcome::Next { .. } => "next",
        NodeOutcome::Complete { .. } => "complete",
        NodeOutcome::WaitUser { .. } => "wait_user",
        NodeOutcome::WaitUntil { .. } => "wait_until",
        NodeOutcome::Retry { .. } => "retry",
        NodeOutcome::Fail { .. } => "fail",
        NodeOutcome::SpawnChildren { .. } => "waiting_children",
    }
}

/// What a child job's end changed for its family, to announce after commit.
#[derive(Debug, Default)]
struct ChildFollowUp {
    /// A parent made runnable again: `(job_id, workflow_id, is_debug)`.
    requeued: Option<(Uuid, Uuid, bool)>,
    /// Jobs cancelled along the way: `(job_id, workflow_id)`.
    cancelled: Vec<(Uuid, Uuid)>,
}

/// The `for_each` output for a finished batch.
fn children_summary(results: Vec<RRValue>, errors: Vec<RRValue>) -> RRValue {
    let total = results.len() as i64;
    let failed = errors.len() as i64;
    let mut value = RRValue::empty_map();
    if let Some(m) = value.as_map_mut() {
        m.insert("results".into(), RRValue::Array(results));
        m.insert("errors".into(), RRValue::Array(errors));
        m.insert("total".into(), RRValue::Int(total));
        m.insert("succeeded".into(), RRValue::Int(total - failed));
        m.insert("failed".into(), RRValue::Int(failed));
    }
    value
}

/// The outcome of an `invoke_workflow` step whose only child has ended.
fn invoked_outcome(child: Option<ChildRecord>) -> NodeOutcome {
    let Some(child) = child else {
        return NodeOutcome::fail("the sub-workflow's job is missing");
    };
    let value = |output: RRValue, error: Option<&str>| {
        let mut value = RRValue::empty_map();
        if let Some(m) = value.as_map_mut() {
            m.insert("output".into(), output);
            m.insert("job_id".into(), RRValue::from(child.id.to_string()));
            if let Some(error) = error {
                m.insert("error".into(), RRValue::from(error));
            }
        }
        value
    };
    let failed = |verb: &str, error: &str| {
        NodeOutcome::fail(format!("sub-workflow {verb}: {error}"))
            .with_output(value(RRValue::None, Some(error)))
    };
    match &child.state {
        ChildState::Completed(output) => NodeOutcome::next(
            "ok",
            value(serde_json::from_str(output).unwrap_or(RRValue::None), None),
        ),
        ChildState::Failed(error) => failed("failed", error),
        ChildState::Cancelled(error) => failed("cancelled", error),
        ChildState::Active => unreachable!("only ended children are collected"),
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
            tickets: Arc::new(TicketService::new(
                deps.db.clone(),
                deps.config.clone(),
                dispatcher.clone(),
                deps.sse.clone(),
            )),
            types: Arc::new(CustomTypeService::new(deps.db.clone(), deps.sse.clone())),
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

    /// Domain services, shared with the API.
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

    // ------------------------------------------------------------------ debugging

    /// Validates a saved workflow (or unsaved Studio draft) and builds a debug job without
    /// queueing it yet, so callers can drop files into its workspace before [`submit`](Self::submit).
    pub async fn prepare_debug(
        &self,
        workflow_id: Uuid,
        definition_override: Option<WorkflowDefinition>,
        input: &RRValue,
        debug: &DebugState,
    ) -> Result<NewJob, EngineError> {
        let mut workflow = self.load_workflow(workflow_id).await?;
        if let Some(def) = definition_override {
            workflow.definition = def;
        }
        let entry = validate_workflow(
            &workflow.definition,
            None,
            &[],
            &self.registry,
            &self.events,
        )
        .map_err(EngineError::InvalidWorkflow)?;
        let mut job = new_job(
            &workflow,
            entry,
            TriggerKind::Manual,
            "debug".into(),
            JobLineage::root(),
            input,
        )?;
        job.debug_state_json = Some(serde_json::to_string(debug)?);
        Ok(job)
    }

    /// Starts an interactive Studio debug job. Returns the job as queued.
    pub async fn start_debug(
        &self,
        workflow_id: Uuid,
        definition_override: Option<WorkflowDefinition>,
        input: &RRValue,
        debug: &DebugState,
    ) -> Result<JobRecord, EngineError> {
        let job = self
            .prepare_debug(workflow_id, definition_override, input, debug)
            .await?;
        self.submit(&job).await
    }

    /// Advances a paused (or failed) debug job with optional hot-swapped workflow edits.
    pub async fn debug_advance(
        &self,
        job_id: Uuid,
        action: DebugAdvanceAction,
        definition_override: Option<WorkflowDefinition>,
        breakpoints: Option<Vec<String>>,
        bypass_dedup: Option<bool>,
        suppress_events: Option<bool>,
    ) -> Result<JobRecord, EngineError> {
        let job = self
            .jobs
            .get(job_id)
            .await?
            .ok_or(EngineError::JobNotFound(job_id))?;
        let Some(debug_json) = job.debug_state_json.as_deref() else {
            return Err(EngineError::InvalidState(
                "job is not a debug session".into(),
            ));
        };
        if !matches!(job.status, JobStatus::DebugPaused | JobStatus::Failed) {
            return Err(EngineError::InvalidState(format!(
                "debug job is {} and cannot be advanced right now",
                job.status
            )));
        }

        let mut debug: DebugState = serde_json::from_str(debug_json)?;
        let mut results: Results = serde_json::from_str(&job.results_json)?;
        let definition: WorkflowDefinition = match definition_override {
            Some(def) => {
                validate_workflow(&def, None, &[], &self.registry, &self.events)
                    .map_err(EngineError::InvalidWorkflow)?;
                def
            }
            None => serde_json::from_str(&job.workflow_snapshot_json)?,
        };

        if let Some(bps) = breakpoints {
            debug.breakpoints = bps.into_iter().collect();
        }
        if let Some(bypass) = bypass_dedup {
            debug.bypass_dedup = bypass;
        }
        if let Some(suppress) = suppress_events {
            debug.suppress_events = suppress;
        }

        let next_node_id = match action {
            DebugAdvanceAction::RerunCurrent => {
                let target = debug
                    .paused_node_id
                    .clone()
                    .unwrap_or_else(|| job.current_node_id.clone());
                if !definition.nodes.contains_key(&target) {
                    return Err(EngineError::InvalidState(format!(
                        "node `{target}` was removed from the workflow"
                    )));
                }
                results.remove(&target);
                debug.step_mode = true;
                debug.paused_node_id = None;
                target
            }
            DebugAdvanceAction::Step | DebugAdvanceAction::Continue => {
                if job.status == JobStatus::Failed {
                    return Err(EngineError::InvalidState(
                        "failed node must be re-run before continuing".into(),
                    ));
                }
                let paused_id = debug
                    .paused_node_id
                    .clone()
                    .unwrap_or_else(|| job.current_node_id.clone());
                let Some(stored) = results.get(&paused_id) else {
                    return Err(EngineError::InvalidState(format!(
                        "no stored output found for paused node `{paused_id}`"
                    )));
                };
                let Some(paused_node) = definition.nodes.get(&paused_id) else {
                    return Err(EngineError::InvalidState(format!(
                        "paused node `{paused_id}` was removed from the workflow"
                    )));
                };
                let Some(target) = paused_node.branches.get(&stored.branch).cloned() else {
                    return Err(EngineError::InvalidState(format!(
                        "no node is wired to branch `{}` of `{paused_id}`",
                        stored.branch
                    )));
                };
                if !definition.nodes.contains_key(&target) {
                    return Err(EngineError::InvalidState(format!(
                        "target node `{target}` is not in the workflow"
                    )));
                }
                // If the user re-wired to a node that previously ran in this session, clear its old output.
                results.remove(&target);
                debug.step_mode = action == DebugAdvanceAction::Step;
                debug.paused_node_id = None;
                target
            }
        };

        let snapshot_json = serde_json::to_string(&definition)?;
        let results_json = serde_json::to_string(&results)?;
        let debug_state_json = serde_json::to_string(&debug)?;
        let updated = self
            .jobs
            .advance_debug_job(
                job_id,
                &next_node_id,
                &snapshot_json,
                &results_json,
                &debug_state_json,
            )
            .await?
            .ok_or_else(|| {
                EngineError::InvalidState("debug job changed state meanwhile; try again".into())
            })?;
        self.announce_ready(&updated);
        Ok(updated)
    }

    /// Resolves `{{ ... }}` templates for the next wired node (or an explicit node) against
    /// the debug job's live results without running anything.
    pub async fn debug_preview(
        &self,
        job_id: Uuid,
        definition_override: Option<WorkflowDefinition>,
        explicit_node_id: Option<String>,
    ) -> Result<DebugPreviewResponse, EngineError> {
        let job = self
            .jobs
            .get(job_id)
            .await?
            .ok_or(EngineError::JobNotFound(job_id))?;
        let Some(debug_json) = job.debug_state_json.as_deref() else {
            return Err(EngineError::InvalidState(
                "job is not a debug session".into(),
            ));
        };
        let debug: DebugState = serde_json::from_str(debug_json)?;
        let results: Results = serde_json::from_str(&job.results_json)?;
        let trace: Vec<NodeTraceEntry> = serde_json::from_str(&job.trace_json)?;
        let job_input: RRValue = serde_json::from_str(&job.input_json)?;
        let definition: WorkflowDefinition = match definition_override {
            Some(def) => def,
            None => serde_json::from_str(&job.workflow_snapshot_json)?,
        };

        let (target_id, branch) = if let Some(id) = explicit_node_id {
            (Some(id), None)
        } else if let Some(paused_id) = debug.paused_node_id.as_deref() {
            let branch = results.get(paused_id).map(|r| r.branch.clone());
            let next = branch.as_deref().and_then(|b| {
                definition
                    .nodes
                    .get(paused_id)
                    .and_then(|n| n.branches.get(b))
                    .cloned()
            });
            (next, branch)
        } else {
            (Some(job.current_node_id.clone()), None)
        };

        let Some(node_id) = target_id else {
            return Ok(DebugPreviewResponse {
                node_id: None,
                node_label: None,
                branch,
                resolved_input: None,
                error: None,
            });
        };

        let Some(step) = definition.nodes.get(&node_id) else {
            return Ok(DebugPreviewResponse {
                node_id: Some(node_id.clone()),
                node_label: None,
                branch,
                resolved_input: None,
                error: Some(format!("node `{node_id}` is not in the workflow")),
            });
        };

        let node_label = if step.label.trim().is_empty() {
            Some(step.node_key.clone())
        } else {
            Some(step.label.clone())
        };
        let prev_output = debug
            .paused_node_id
            .as_deref()
            .filter(|paused| *paused != step.id)
            .and_then(|paused| results.get(paused))
            .map(|r| r.value.clone())
            .or_else(|| {
                trace
                    .iter()
                    .rev()
                    .filter(|t| t.node_id != step.id)
                    .find_map(|t| results.get(&t.node_id))
                    .map(|r| r.value.clone())
            });
        let scope = InterpolationScope {
            prev_output: prev_output.as_ref(),
            job_input: &job_input,
            job_meta: JobMetaRef {
                id: job.id,
                workflow_id: job.workflow_id,
                correlation_id: job.correlation_id,
            },
            node_results: &results,
            item: None,
            now: time::now().with_timezone(&self.config.timezone().await),
        };

        let preview =
            resolve_preview_input(step, self.registry.get(&step.node_key).as_deref(), &scope);
        match preview {
            Ok(resolved) => Ok(DebugPreviewResponse {
                node_id: Some(node_id),
                node_label,
                branch,
                resolved_input: Some(resolved),
                error: None,
            }),
            Err(error) => Ok(DebugPreviewResponse {
                node_id: Some(node_id),
                node_label,
                branch,
                resolved_input: None,
                error: Some(error),
            }),
        }
    }

    /// Stops and deletes a debug job and its workspace without writing to `job_history`.
    pub async fn stop_debug(&self, job_id: Uuid) -> Result<(), EngineError> {
        let deleted = self.jobs.delete_debug_job(job_id).await?;
        if !deleted {
            return match self.jobs.get(job_id).await? {
                None => Err(EngineError::JobNotFound(job_id)),
                Some(_) => Err(EngineError::InvalidState(
                    "job is not a debug session".into(),
                )),
            };
        }
        if let Err(e) = self
            .services
            .workspaces
            .open_job(job_id)
            .delete_workspace()
            .await
        {
            tracing::warn!(%job_id, error = %e, "could not delete debug job workspace");
        }
        // A session stopped while a `for_each` waits: its children are not needed anymore.
        let mut tx = caviar_storage::begin_write(self.pool()).await?;
        let mut follow = ChildFollowUp::default();
        Self::cancel_children_in_tx(&mut tx, job_id, None, "parent job was stopped", &mut follow)
            .await?;
        tx.commit().await?;
        self.announce_follow_up(follow).await;
        Ok(())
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
    /// finishes, but its result and events are discarded. Debug jobs are deleted directly
    /// without creating a `job_history` row.
    pub async fn cancel(&self, job_id: Uuid) -> Result<(), EngineError> {
        let job = self
            .jobs
            .get(job_id)
            .await?
            .ok_or(EngineError::JobNotFound(job_id))?;
        if job.is_debug() {
            return self.stop_debug(job_id).await;
        }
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
        if job.is_debug() {
            return self.stop_debug(job_id).await;
        }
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
        let mut tx = caviar_storage::begin_write(self.pool()).await?;
        let archived = JobRepo::archive_to_history_in_tx(
            &mut tx,
            job.id,
            job.status,
            status,
            "null",
            &job.trace_json,
            reason,
        )
        .await?;
        if !archived {
            return Err(EngineError::InvalidState(
                "the job changed state meanwhile; try again".into(),
            ));
        }
        // Children it was waiting for stop with it; a child's end may resume its parent.
        let mut follow = ChildFollowUp::default();
        Self::cancel_children_in_tx(
            &mut tx,
            job.id,
            None,
            "parent job was cancelled",
            &mut follow,
        )
        .await?;
        if let Some(link) = &job.parent {
            let up = Self::child_finished_in_tx(&mut tx, link, true).await?;
            follow.requeued = up.requeued;
            follow.cancelled.extend(up.cancelled);
        }
        tx.commit().await?;
        self.announce_follow_up(follow).await;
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
            is_debug: job.is_debug(),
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
        let mut debug_state: Option<DebugState> = job
            .debug_state_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?;
        let definition: WorkflowDefinition = match serde_json::from_str(&job.workflow_snapshot_json)
        {
            Ok(d) => d,
            Err(e) => {
                let error = format!("workflow snapshot cannot be read: {e}");
                return self.fail_job(&job, &trace, &error, &[], debug_state).await;
            }
        };
        let Some(step) = definition.nodes.get(&job.current_node_id) else {
            let error = format!("node `{}` is not in the workflow", job.current_node_id);
            return self.fail_job(&job, &trace, &error, &[], debug_state).await;
        };

        // A timer on an unconnected branch parks the job on the node that already ran:
        // waking up just finishes the job (or pauses it in debug mode).
        if let Some(done) = results.get(&step.id) {
            if let Some(mut debug) = debug_state {
                debug.paused_node_id = Some(step.id.clone());
                return self
                    .pause_debug(&job, &step.id, &results, &trace, &debug, &[])
                    .await;
            }
            let value = done.value.clone();
            return self.complete(&job, value, Vec::new(), &trace).await;
        }

        let debug_ctx = debug_state.as_ref().map(DebugState::to_context);
        let started_at = time::now();
        let node = self.registry.get(&step.node_key);
        let outcome = if let Some(batch_id) = job.child_batch_id {
            // The children this step waited for are done: collect them.
            match self.collect_children(&job, step, batch_id).await? {
                Some(outcome) => outcome,
                None => return Ok(()),
            }
        } else {
            match &node {
                None => NodeOutcome::fail(format!("unknown node type `{}`", step.node_key)),
                Some(node) => match self
                    .node_context(&job, step, &trace, &results, debug_ctx)
                    .await
                {
                    Err(e) => NodeOutcome::fail(format!("job data cannot be read: {e}")),
                    Ok(ctx) => {
                        let input = if node.skips_auto_interpolation() {
                            Ok(step.input.clone())
                        } else {
                            resolve_value(&step.input, &ctx.scope())
                                .map_err(|e| format!("could not resolve input: {e}"))
                                .and_then(|input| {
                                    check_required_inputs(&node.inputs(), &input)?;
                                    Ok(input)
                                })
                        };
                        match input {
                            Err(e) => NodeOutcome::fail(e),
                            Ok(input) => {
                                let node = node.clone();
                                // A panicking node fails its step instead of the worker.
                                match tokio::spawn(async move { node.run(&ctx, input).await }).await
                                {
                                    Ok(outcome) => outcome,
                                    Err(e) => NodeOutcome::fail(format!("node crashed: {e}")),
                                }
                            }
                        }
                    }
                },
            }
        };
        // Nothing to wait for, or an invalid sub-workflow target: resolve before the trace
        // entry and SSE step event are recorded so failures show up as `fail`, not
        // `waiting_children`.
        let mut validated_target: Option<(WorkflowRecord, String)> = None;
        let outcome = match outcome {
            NodeOutcome::SpawnChildren { items, .. } if items.is_empty() => {
                NodeOutcome::next("ok", children_summary(Vec::new(), Vec::new()))
            }
            NodeOutcome::SpawnChildren {
                workflow_id,
                items,
                on_item_error,
            } => match self.validate_spawn_target(&job, workflow_id).await? {
                Ok(target) => {
                    validated_target = Some(target);
                    NodeOutcome::SpawnChildren {
                        workflow_id,
                        items,
                        on_item_error,
                    }
                }
                Err(reason) => NodeOutcome::fail(reason),
            },
            other => other,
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
            output: match &outcome {
                NodeOutcome::Retry { output, .. } | NodeOutcome::Fail { output, .. } => {
                    output.clone()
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
            is_debug: job.is_debug(),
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
                if let Some(mut debug) = debug_state {
                    let to_dispatch: &[EmittedEvent] = if debug.suppress_events {
                        debug.record_suppressed_events(&step.id, &events);
                        &[]
                    } else {
                        &events
                    };
                    let should_pause =
                        debug.step_mode || debug.breakpoints.contains(&step.id) || target.is_none();
                    if should_pause {
                        debug.paused_node_id = Some(step.id.clone());
                        self.pause_debug(&job, &step.id, &results, &trace, &debug, to_dispatch)
                            .await
                    } else if let Some(next) = target {
                        debug.paused_node_id = None;
                        self.advance_debug(&job, &next, &results, &trace, &debug, to_dispatch)
                            .await
                    } else {
                        unreachable!("target.is_none() is handled by should_pause")
                    }
                } else {
                    match target {
                        Some(next) => self.advance(&job, &next, &results, &trace, &events).await,
                        None => self.complete(&job, value, events, &trace).await,
                    }
                }
            }
            NodeOutcome::Complete { value, events } => {
                if let Some(mut debug) = debug_state {
                    results.insert(
                        step.id.clone(),
                        StoredNodeResult {
                            branch: "complete".into(),
                            value,
                        },
                    );
                    let to_dispatch: &[EmittedEvent] = if debug.suppress_events {
                        debug.record_suppressed_events(&step.id, &events);
                        &[]
                    } else {
                        &events
                    };
                    debug.paused_node_id = Some(step.id.clone());
                    self.pause_debug(&job, &step.id, &results, &trace, &debug, to_dispatch)
                        .await
                } else {
                    self.complete(&job, value, events, &trace).await
                }
            }
            NodeOutcome::WaitUser { prompt } => {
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
                if job.is_debug() {
                    tx.commit().await?;
                    // Debug prompts are handled inline in the Studio, never in Action Needed or alerts.
                    self.sse_status(&job, JobStatus::WaitingUser);
                    return Ok(());
                }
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
                let target = step.branches.get(&branch).cloned();
                results.insert(step.id.clone(), StoredNodeResult { branch, value });
                if let Some(mut debug) = debug_state.take()
                    && (debug.step_mode || debug.breakpoints.contains(&step.id) || target.is_none())
                {
                    debug.paused_node_id = Some(step.id.clone());
                    return self
                        .pause_debug(&job, &step.id, &results, &trace, &debug, &[])
                        .await;
                }
                // Unconnected: stay on this node, whose stored result completes the job.
                let next = target.unwrap_or_else(|| step.id.clone());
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
            NodeOutcome::Retry { reason, after, .. } => {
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
                    self.fail_step(&job, step, results, &trace, &reason, &[], debug_state)
                        .await
                }
            }
            NodeOutcome::Fail { reason, events, .. } => {
                self.fail_step(&job, step, results, &trace, &reason, &events, debug_state)
                    .await
            }
            NodeOutcome::SpawnChildren {
                items,
                on_item_error,
                ..
            } => {
                let target = validated_target.expect("spawn target validated above");
                self.spawn_children(&job, step, &trace, target, &items, on_item_error)
                    .await
            }
        }
    }

    // ------------------------------------------------------------------ child jobs

    /// Checks that `workflow_id` exists, is valid, is not already an ancestor, and fits
    /// within `engine.max_event_depth`.
    async fn validate_spawn_target(
        &self,
        job: &JobRecord,
        workflow_id: Uuid,
    ) -> Result<Result<(WorkflowRecord, String), String>, EngineError> {
        let target = match self.workflows.get(workflow_id).await? {
            None => None,
            Some(row) => Some(WorkflowRecord::from_row(row)?),
        };
        let max_depth = self
            .config
            .get_i64("engine.max_event_depth")
            .await
            .and_then(|d| u32::try_from(d).ok())
            .unwrap_or(DEFAULT_MAX_EVENT_DEPTH);
        let checked = match &target {
            None => Err(format!("target workflow {workflow_id} not found")),
            Some(_)
                if workflow_id == job.workflow_id
                    || job.ancestor_workflow_ids.contains(&workflow_id) =>
            {
                Err(format!(
                    "target workflow {workflow_id} is already part of this job's chain; \
                     running it would loop"
                ))
            }
            Some(_) if job.event_depth.saturating_add(1) > max_depth => Err(format!(
                "sub-job chain too deep (more than {max_depth} levels, engine.max_event_depth)"
            )),
            Some(wf) => validate_workflow(&wf.definition, None, &[], &self.registry, &self.events)
                .map_err(|issues| {
                    format!(
                        "target workflow `{}` is invalid: {}",
                        wf.name,
                        issues
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("; ")
                    )
                }),
        };
        Ok(match (target, checked) {
            (Some(wf), Ok(entry)) => Ok((wf, entry)),
            (_, Err(reason)) | (None, Ok(reason)) => Err(reason),
        })
    }

    /// Starts one child job per item and parks the parent in `waiting_children`, atomically.
    async fn spawn_children(
        &self,
        job: &JobRecord,
        step: &WorkflowNode,
        trace: &[NodeTraceEntry],
        (workflow, entry): (WorkflowRecord, String),
        items: &[RRValue],
        policy: ChildErrorPolicy,
    ) -> Result<(), EngineError> {
        let batch_id = Uuid::now_v7();
        let mut ancestors = job.ancestor_workflow_ids.clone();
        ancestors.push(job.workflow_id);
        let mut tx = caviar_storage::begin_write(self.pool()).await?;
        let mut spawned = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let mut child: NewJob = new_job(
                &workflow,
                entry.clone(),
                TriggerKind::SubJob,
                format!("{} › {}", job.workflow_name, step.id),
                JobLineage {
                    correlation_id: Some(job.correlation_id),
                    event_depth: job.event_depth + 1,
                    ancestor_workflow_ids: ancestors.clone(),
                },
                item,
            )?;
            child.parent = Some(ChildLink {
                parent_job_id: job.id,
                parent_node_id: step.id.clone(),
                item_index: index as i64,
                batch_id,
            });
            JobRepo::insert_in_tx(&mut tx, &child).await?;
            spawned.push(SpawnedJob {
                job_id: child.id,
                workflow_id: child.workflow_id,
            });
        }
        if !JobRepo::set_waiting_children_in_tx(
            &mut tx,
            job.id,
            batch_id,
            policy.as_str(),
            &serde_json::to_string(trace)?,
        )
        .await?
        {
            // Cancelled meanwhile: dropping the transaction discards the children too.
            self.discard_stale_step(job);
            return Ok(());
        }
        tx.commit().await?;
        tracing::info!(job_id = %job.id, node = %step.id, children = spawned.len(), "waiting for child jobs");
        self.sse_status(job, JobStatus::WaitingChildren);
        self.announce_spawned(&spawned);
        Ok(())
    }

    /// The outcome of a `for_each` or `invoke_workflow` step whose child batch is done, or
    /// `None` if a child became active again meanwhile (e.g. a failed one was retried): the
    /// parent then waits again.
    async fn collect_children(
        &self,
        job: &JobRecord,
        step: &WorkflowNode,
        batch_id: Uuid,
    ) -> Result<Option<NodeOutcome>, EngineError> {
        let policy = job
            .child_error_policy
            .as_deref()
            .and_then(ChildErrorPolicy::parse)
            .unwrap_or(ChildErrorPolicy::FailFast);
        // Serialize against `child_finished_in_tx` under `BEGIN IMMEDIATE`: if an active
        // child finishes concurrently, we either see it already finished here or park the
        // parent before it checks `parent.status == WaitingChildren`.
        let mut tx = caviar_storage::begin_write(self.pool()).await?;
        let children = JobRepo::list_children_in_tx(&mut tx, job.id, batch_id).await?;
        if children.iter().any(|c| c.state == ChildState::Active) {
            if JobRepo::set_waiting_children_in_tx(
                &mut tx,
                job.id,
                batch_id,
                policy.as_str(),
                &job.trace_json,
            )
            .await?
            {
                tx.commit().await?;
                self.sse_status(job, JobStatus::WaitingChildren);
            }
            return Ok(None);
        }
        drop(tx);
        if step.node_key == INVOKE_WORKFLOW_KEY {
            return Ok(Some(invoked_outcome(children.into_iter().next())));
        }
        let mut results = Vec::with_capacity(children.len());
        let mut errors = Vec::new();
        let mut first_failure: Option<(i64, String)> = None;
        let mut first_direct_cancel: Option<(i64, String)> = None;
        for child in children {
            let error = match child.state {
                ChildState::Completed(output) => {
                    results.push(serde_json::from_str(&output).unwrap_or(RRValue::None));
                    continue;
                }
                ChildState::Failed(error) => {
                    if first_failure.is_none() {
                        first_failure = Some((child.item_index, error.clone()));
                    }
                    error
                }
                ChildState::Cancelled(error) => {
                    if first_direct_cancel.is_none() && error != FAIL_FAST_CANCEL_REASON {
                        first_direct_cancel = Some((child.item_index, error.clone()));
                    }
                    error
                }
                ChildState::Active => unreachable!("checked above"),
            };
            results.push(RRValue::None);
            let mut entry = RRValue::empty_map();
            if let Some(m) = entry.as_map_mut() {
                m.insert("index".into(), RRValue::Int(child.item_index));
                m.insert("job_id".into(), RRValue::from(child.id.to_string()));
                m.insert("error".into(), RRValue::from(error.as_str()));
            }
            errors.push(entry);
        }
        let summary = children_summary(results, errors);
        if policy == ChildErrorPolicy::FailFast {
            let failure = first_failure.or(first_direct_cancel).or_else(|| {
                summary
                    .get("errors")
                    .and_then(RRValue::as_array)
                    .and_then(|e| e.first())
                    .map(|e| {
                        (
                            e.get("index").and_then(RRValue::as_i64).unwrap_or(0),
                            e.get("error")
                                .and_then(RRValue::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                        )
                    })
            });
            if let Some((index, error)) = failure {
                return Ok(Some(
                    NodeOutcome::fail(format!("child job #{index} failed: {error}"))
                        .with_output(summary),
                ));
            }
        }
        Ok(Some(NodeOutcome::next("ok", summary)))
    }

    /// A child job ended (completed, failed or cancelled) inside the caller's
    /// transaction: under `fail_fast` a failure cancels its siblings, and once the whole
    /// batch has ended the parent is made runnable to collect it.
    async fn child_finished_in_tx(
        conn: &mut sqlx::SqliteConnection,
        link: &ChildLink,
        failed: bool,
    ) -> Result<ChildFollowUp, EngineError> {
        let mut follow = ChildFollowUp::default();
        let Some(parent) = JobRepo::get_in_tx(conn, link.parent_job_id).await? else {
            return Ok(follow);
        };
        if parent.status != JobStatus::WaitingChildren
            || parent.child_batch_id != Some(link.batch_id)
        {
            return Ok(follow);
        }
        let policy = parent
            .child_error_policy
            .as_deref()
            .and_then(ChildErrorPolicy::parse)
            .unwrap_or(ChildErrorPolicy::FailFast);
        if failed && policy == ChildErrorPolicy::FailFast {
            Self::cancel_children_in_tx(
                conn,
                parent.id,
                Some(link.batch_id),
                FAIL_FAST_CANCEL_REASON,
                &mut follow,
            )
            .await?;
        } else if !JobRepo::active_children_in_tx(conn, parent.id, Some(link.batch_id))
            .await?
            .is_empty()
        {
            return Ok(follow);
        }
        if JobRepo::requeue_parent_in_tx(conn, parent.id, link.batch_id).await? {
            follow.requeued = Some((parent.id, parent.workflow_id, parent.is_debug()));
        }
        Ok(follow)
    }

    /// Cancels the live, non-failed children of `parent_id` (optionally one batch) and,
    /// transitively, their own children.
    async fn cancel_children_in_tx(
        conn: &mut sqlx::SqliteConnection,
        parent_id: Uuid,
        batch_id: Option<Uuid>,
        reason: &str,
        follow: &mut ChildFollowUp,
    ) -> Result<(), EngineError> {
        let mut pending = JobRepo::active_children_in_tx(conn, parent_id, batch_id).await?;
        while let Some(child) = pending.pop() {
            if JobRepo::archive_to_history_in_tx(
                conn,
                child.id,
                child.status,
                HistoryStatus::Cancelled,
                "null",
                &child.trace_json,
                Some(reason),
            )
            .await?
            {
                follow.cancelled.push((child.id, child.workflow_id));
                pending.extend(JobRepo::active_children_in_tx(conn, child.id, None).await?);
            }
        }
        Ok(())
    }

    /// Announces (after commit) what a child's end changed: cancelled jobs are archived
    /// and lose their workspace; a requeued parent wakes the worker.
    async fn announce_follow_up(&self, follow: ChildFollowUp) {
        for (job_id, workflow_id) in follow.cancelled {
            if let Err(e) = self
                .services
                .workspaces
                .open_job(job_id)
                .delete_workspace()
                .await
            {
                tracing::warn!(%job_id, error = %e, "could not delete the job workspace");
            }
            self.sse.send(SseEvent::JobArchived {
                job_id,
                workflow_id,
                status: HistoryStatus::Cancelled,
            });
        }
        if let Some((job_id, workflow_id, is_debug)) = follow.requeued {
            self.sse.send(SseEvent::JobUpdated {
                job_id,
                workflow_id,
                status: JobStatus::Ready,
                is_debug,
            });
            self.dispatcher.notify_worker();
        }
    }

    async fn node_context(
        &self,
        job: &JobRecord,
        step: &WorkflowNode,
        trace: &[NodeTraceEntry],
        results: &Results,
        debug: Option<DebugContext>,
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
            debug,
            timezone: self.config.timezone().await,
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
                is_debug: false,
            });
        }
        self.dispatcher.notify_worker();
    }

    fn sse_status(&self, job: &JobRecord, status: JobStatus) {
        self.sse.send(SseEvent::JobUpdated {
            job_id: job.id,
            workflow_id: job.workflow_id,
            status,
            is_debug: job.is_debug(),
        });
    }

    /// Moves a debug job to `next` while persisting its updated `DebugState`.
    async fn advance_debug(
        &self,
        job: &JobRecord,
        next: &str,
        results: &Results,
        trace: &[NodeTraceEntry],
        debug: &DebugState,
        events: &[EmittedEvent],
    ) -> Result<(), EngineError> {
        let mut tx = caviar_storage::begin_write(self.pool()).await?;
        if !JobRepo::update_debug_step_in_tx(
            &mut tx,
            job.id,
            next,
            &serde_json::to_string(results)?,
            &serde_json::to_string(trace)?,
            &serde_json::to_string(debug)?,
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

    /// Pauses a debug job after `paused_node_id` completes, preserving results and workspace.
    async fn pause_debug(
        &self,
        job: &JobRecord,
        paused_node_id: &str,
        results: &Results,
        trace: &[NodeTraceEntry],
        debug: &DebugState,
        events: &[EmittedEvent],
    ) -> Result<(), EngineError> {
        let mut tx = caviar_storage::begin_write(self.pool()).await?;
        if !JobRepo::set_debug_paused_in_tx(
            &mut tx,
            job.id,
            paused_node_id,
            &serde_json::to_string(results)?,
            &serde_json::to_string(trace)?,
            &serde_json::to_string(debug)?,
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
        self.sse_status(job, JobStatus::DebugPaused);
        if !spawned.is_empty() {
            self.announce_spawned(&spawned);
        }
        Ok(())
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
        let follow = match &job.parent {
            Some(link) => Self::child_finished_in_tx(&mut tx, link, false).await?,
            None => ChildFollowUp::default(),
        };
        tx.commit().await?;
        self.sse.send(SseEvent::JobArchived {
            job_id: job.id,
            workflow_id: job.workflow_id,
            status: HistoryStatus::Completed,
        });
        self.announce_spawned(&spawned);
        self.announce_follow_up(follow).await;
        self.apply_retention(job.id).await;
        Ok(())
    }

    /// A step failed for good: follow `on_error` if wired, otherwise fail the job.
    #[allow(clippy::too_many_arguments)]
    async fn fail_step(
        &self,
        job: &JobRecord,
        step: &WorkflowNode,
        mut results: Results,
        trace: &[NodeTraceEntry],
        reason: &str,
        events: &[EmittedEvent],
        debug_state: Option<DebugState>,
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
            if let Some(mut debug) = debug_state {
                let to_dispatch: &[EmittedEvent] = if debug.suppress_events {
                    debug.record_suppressed_events(&step.id, events);
                    &[]
                } else {
                    events
                };
                if debug.step_mode || debug.breakpoints.contains(&step.id) {
                    debug.paused_node_id = Some(step.id.clone());
                    return self
                        .pause_debug(job, &step.id, &results, trace, &debug, to_dispatch)
                        .await;
                }
                debug.paused_node_id = None;
                return self
                    .advance_debug(job, target, &results, trace, &debug, to_dispatch)
                    .await;
            }
            return self.advance(job, target, &results, trace, events).await;
        }
        self.fail_job(job, trace, reason, events, debug_state).await
    }

    /// Moves the job to the dead-letter queue (workspace kept for inspection) and emits
    /// `system.job.failed`, atomically. Debug jobs never emit `system.job.failed`.
    async fn fail_job(
        &self,
        job: &JobRecord,
        trace: &[NodeTraceEntry],
        reason: &str,
        node_events: &[EmittedEvent],
        debug_state: Option<DebugState>,
    ) -> Result<(), EngineError> {
        tracing::warn!(job_id = %job.id, workflow = %job.workflow_name, node = %job.current_node_id, %reason, "job failed");
        if let Some(mut debug) = debug_state {
            let to_dispatch: &[EmittedEvent] = if debug.suppress_events {
                debug.record_suppressed_events(&job.current_node_id, node_events);
                &[]
            } else {
                node_events
            };
            debug.paused_node_id = Some(job.current_node_id.clone());
            let mut tx = caviar_storage::begin_write(self.pool()).await?;
            if !JobRepo::set_debug_failed_in_tx(
                &mut tx,
                job.id,
                reason,
                &serde_json::to_string(trace)?,
                &serde_json::to_string(&debug)?,
            )
            .await?
            {
                self.discard_stale_step(job);
                return Ok(());
            }
            let spawned = self
                .dispatcher
                .dispatch_in_tx(&mut tx, to_dispatch, Some(&origin(job)))
                .await?;
            tx.commit().await?;
            self.sse_status(job, JobStatus::Failed);
            if !spawned.is_empty() {
                self.announce_spawned(&spawned);
            }
            return Ok(());
        }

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
        let follow = match &job.parent {
            Some(link) => Self::child_finished_in_tx(&mut tx, link, true).await?,
            None => ChildFollowUp::default(),
        };
        tx.commit().await?;
        self.sse_status(job, JobStatus::Failed);
        self.announce_spawned(&spawned);
        self.announce_follow_up(follow).await;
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

    /// Deletes abandoned Studio debug jobs older than 24 h together with their workspaces
    /// and any active sub-jobs they spawned.
    pub async fn sweep_stale_debug_jobs(&self) -> Result<usize, EngineError> {
        let cutoff = time::now() - chrono::TimeDelta::hours(KEEP_24H_HOURS as i64);
        let stale = self.jobs.delete_stale_debug_jobs(cutoff).await?;
        if !stale.is_empty() {
            let mut tx = caviar_storage::begin_write(self.pool()).await?;
            let mut follow = ChildFollowUp::default();
            for job_id in &stale {
                Self::cancel_children_in_tx(
                    &mut tx,
                    *job_id,
                    None,
                    "parent debug job expired",
                    &mut follow,
                )
                .await?;
            }
            tx.commit().await?;
            self.announce_follow_up(follow).await;
        }
        for job_id in &stale {
            if let Err(e) = self
                .services
                .workspaces
                .open_job(*job_id)
                .delete_workspace()
                .await
            {
                tracing::warn!(%job_id, error = %e, "could not delete stale debug workspace");
            }
        }
        Ok(stale.len())
    }

    async fn sweep_loop(self: Arc<Self>, cancel: CancellationToken) {
        loop {
            match self.sweep_stale_debug_jobs().await {
                Ok(0) => {}
                Ok(n) => tracing::info!(removed = n, "removed stale debug sessions"),
                Err(e) => tracing::warn!(error = %e, "stale debug sweep failed"),
            }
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

/// Checks that every required input without a default resolved to something.
fn check_required_inputs(fields: &[NodeField], input: &RRValue) -> Result<(), String> {
    for field in fields.iter().filter(|f| f.required && f.default.is_none()) {
        if input.get(&field.name).is_none_or(RRValue::is_none) {
            return Err(format!(
                "required input `{}` is missing or null",
                field.name
            ));
        }
    }
    Ok(())
}

fn resolve_preview_input(
    step: &WorkflowNode,
    node: Option<&dyn Node>,
    scope: &InterpolationScope<'_>,
) -> Result<serde_json::Value, String> {
    let skips_auto = node.is_some_and(Node::skips_auto_interpolation);
    if !skips_auto {
        let resolved = resolve_value(&step.input, scope).map_err(|e| e.to_string())?;
        return serde_json::to_value(resolved).map_err(|e| e.to_string());
    }

    match step.node_key.as_str() {
        "switch" => preview_switch_input(&step.input, scope),
        "transform" => preview_transform_input(&step.input, scope),
        _ => serde_json::to_value(&step.input).map_err(|e| e.to_string()),
    }
}

fn preview_switch_input(
    input: &RRValue,
    scope: &InterpolationScope<'_>,
) -> Result<serde_json::Value, String> {
    #[derive(Deserialize)]
    struct SwitchCasePreview {
        key: String,
        #[serde(default)]
        label: Option<String>,
        expr: String,
    }
    let Some(raw_cases) = input.get_path("cases") else {
        return Err("`cases` is required".into());
    };
    let cases_json = serde_json::to_value(raw_cases).map_err(|e| e.to_string())?;
    let cases: Vec<SwitchCasePreview> =
        serde_json::from_value(cases_json).map_err(|e| format!("invalid `cases`: {e}"))?;

    let mut matched_branch: Option<String> = None;
    let mut evaluated = Vec::with_capacity(cases.len());
    for case in cases {
        let parsed = parse_expr(switch_case_expression(&case.expr));
        let (matched, err) = match parsed {
            Err(e) => (false, Some(e.to_string())),
            Ok(expr) => match eval_bool(&expr, scope) {
                Ok(b) => (b, None),
                Err(e) if e.is_null_type() => (false, None),
                Err(e) => (false, Some(e.to_string())),
            },
        };
        if matched && matched_branch.is_none() {
            matched_branch = Some(case.key.clone());
        }
        evaluated.push(serde_json::json!({
            "key": case.key,
            "label": case.label,
            "expr": case.expr,
            "matched": matched,
            "error": err,
        }));
    }
    Ok(serde_json::json!({
        "matched_branch": matched_branch.unwrap_or_else(|| SWITCH_DEFAULT_BRANCH.to_owned()),
        "cases": evaluated,
    }))
}

fn preview_transform_input(
    input: &RRValue,
    scope: &InterpolationScope<'_>,
) -> Result<serde_json::Value, String> {
    let eval = match input.get_path("eval_expressions") {
        Some(v) => match resolve_value(v, scope).map_err(|e| e.to_string())? {
            RRValue::Bool(b) => b,
            other => {
                return Err(format!(
                    "`eval_expressions` must be a boolean, got {}",
                    other.type_name()
                ));
            }
        },
        None => false,
    };
    let Some(fields) = input.get_path("fields").and_then(RRValue::as_map) else {
        return Err("`fields` must be a map".into());
    };
    let mut resolved = serde_json::Map::with_capacity(fields.len());
    for (key, raw) in fields {
        let value = match raw {
            RRValue::String(s) if eval && !s.contains("{{") => parse_expr(s)
                .and_then(|expr| eval_expr(&expr, scope))
                .map_err(|e| format!("field `{key}`: {e}"))?,
            RRValue::String(s) => {
                resolve_str(s, scope).map_err(|e| format!("field `{key}`: {e}"))?
            }
            other => resolve_value(other, scope).map_err(|e| format!("field `{key}`: {e}"))?,
        };
        resolved.insert(
            key.clone(),
            serde_json::to_value(value).map_err(|e| e.to_string())?,
        );
    }
    Ok(serde_json::json!({
        "eval_expressions": eval,
        "fields": resolved,
    }))
}

fn origin(job: &JobRecord) -> EventOrigin {
    EventOrigin::from_job(
        job.correlation_id,
        job.event_depth,
        &job.ancestor_workflow_ids,
        job.workflow_id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_entries_without_output_still_load() {
        let old = r#"{"node_id":"a","node_key":"llm","attempt":0,
            "started_at":"2026-01-01T00:00:00Z","finished_at":"2026-01-01T00:00:01Z",
            "duration_ms":1000,"outcome":"retry","branch":null,"error":"bad JSON"}"#;
        let mut entry: NodeTraceEntry = serde_json::from_str(old).unwrap();
        assert_eq!(entry.output, None);
        assert!(!serde_json::to_string(&entry).unwrap().contains("output"));

        entry.output = Some(RRValue::from("raw reply"));
        let json = serde_json::to_value(&entry).unwrap();
        assert_eq!(json["output"], "raw reply");
        assert_eq!(
            serde_json::from_value::<NodeTraceEntry>(json).unwrap(),
            entry
        );
    }
}
