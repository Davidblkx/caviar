//! End-to-end engine behaviour with mock nodes and in-memory SQLite.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use caviar_core::config::{ConfigStore, core_config_schema};
use caviar_core::engine::{Engine, EngineDeps};
use caviar_core::events::EventCatalog;
use caviar_core::files::StoredFileService;
use caviar_core::node::{
    EmittedEvent, Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeOutcome,
    NodeRegistry, NodeServices, RetryPolicy, UserPromptKind, UserPromptSpec,
};
use caviar_core::sse::SseHub;
use caviar_core::workflow::{NodeUiPosition, WorkflowDefinition, WorkflowNode, WorkflowRecord};
use caviar_core::workspace::WorkspaceManager;
use caviar_protocol::jobs::{HistoryStatus, JobStatus, RetryMode, TriggerKind};
use caviar_protocol::sse::SseEvent;
use caviar_protocol::workflows::WorkflowStatus;
use caviar_storage::jobs::{HistoryFilter, HistoryRecord, JobRepo, NewJob};
use caviar_storage::workflows::WorkflowRepo;
use chrono::{TimeZone, Utc};
use rr_value::{RRValue, rr_value};
use tempfile::TempDir;
use uuid::Uuid;

type RunFn =
    dyn Fn(NodeContext, RRValue) -> Pin<Box<dyn Future<Output = NodeOutcome> + Send>> + Send + Sync;

struct Mock {
    key: &'static str,
    branches: &'static [&'static str],
    raw_input: bool,
    run: Box<RunFn>,
}

#[async_trait]
impl Node for Mock {
    fn key(&self) -> &'static str {
        self.key
    }
    fn name(&self) -> &'static str {
        self.key
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "mock"
    }
    fn inputs(&self) -> Vec<NodeField> {
        Vec::new()
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        self.branches
            .iter()
            .map(|b| NodeBranch::new(b, b, ""))
            .collect()
    }
    fn skips_auto_interpolation(&self) -> bool {
        self.raw_input
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        (self.run)(ctx.clone(), input).await
    }
}

fn mock<F, Fut>(key: &'static str, branches: &'static [&'static str], f: F) -> Arc<dyn Node>
where
    F: Fn(NodeContext, RRValue) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = NodeOutcome> + Send + 'static,
{
    Arc::new(Mock {
        key,
        branches,
        raw_input: key.starts_with("raw_"),
        run: Box::new(move |ctx, input| Box::pin(f(ctx, input))),
    })
}

fn get_str(value: &RRValue, key: &str) -> String {
    value
        .get(key)
        .and_then(RRValue::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn registry() -> NodeRegistry {
    let mut r = NodeRegistry::new();
    // Returns its input.
    r.register(mock("pass", &["ok"], |_, input| async move {
        NodeOutcome::next("ok", input)
    }))
    .unwrap();
    // Branches on `input.route`.
    r.register(mock("route", &["left", "right"], |_, input| async move {
        NodeOutcome::next(&get_str(&input, "route"), input)
    }))
    .unwrap();
    // Writes a file into the job workspace.
    r.register(mock("write_ws", &["ok"], |ctx, input| async move {
        match ctx.workspace.write_bytes("note.txt", b"hello").await {
            Ok(_) => NodeOutcome::next("ok", input),
            Err(e) => NodeOutcome::fail(e.to_string()),
        }
    }))
    .unwrap();
    // Asks for a retry until attempt `input.ok_on_attempt` (never, if absent).
    r.register(mock("flaky", &["ok"], |ctx, input| async move {
        let ok_on = input.get("ok_on_attempt").and_then(RRValue::as_i64);
        let _ = ctx.workspace.write_bytes("attempts.txt", b"x").await;
        if ok_on == Some(i64::from(ctx.attempt)) {
            NodeOutcome::next("ok", rr_value!({ attempt: i64::from(ctx.attempt) }))
        } else {
            NodeOutcome::retry_after("upstream timeout", Some(Duration::ZERO))
        }
    }))
    .unwrap();
    r.register(mock("boom", &["ok"], |_, _| async {
        NodeOutcome::fail("kaboom")
    }))
    .unwrap();
    // Asks a person, then forwards their answer.
    r.register(mock("ask", &["ok"], |ctx, input| async move {
        match ctx.resume_payload {
            Some(answer) => NodeOutcome::next("ok", answer),
            None => NodeOutcome::WaitUser {
                prompt: UserPromptSpec {
                    kind: UserPromptKind::Validation,
                    title: get_str(&input, "title"),
                    message: "Please confirm".into(),
                    links: vec![],
                    fields: vec![],
                    accepted_extensions: vec![],
                    allow_multiple_files: false,
                    details: None,
                },
            },
        }
    }))
    .unwrap();
    // Sleeps `input.ms` milliseconds.
    r.register(mock("sleep", &["ok"], |_, input| async move {
        let ms = input.get("ms").and_then(RRValue::as_i64).unwrap_or(0);
        NodeOutcome::WaitUntil {
            wake_at: Utc::now() + chrono::TimeDelta::milliseconds(ms),
            branch: "ok".into(),
            value: rr_value!({ slept: ms }),
        }
    }))
    .unwrap();
    // Gets its input uninterpolated and evaluates it itself with the context's scope.
    r.register(mock("raw_eval", &["ok"], |ctx, input| async move {
        let raw = get_str(&input, "expr");
        match caviar_core::interpolate::resolve_str(&raw, &ctx.scope()) {
            Ok(value) => NodeOutcome::next(
                "ok",
                rr_value!({
                    raw: raw,
                    value: value,
                    input: ctx.job_input.clone(),
                    prev: ctx.prev_output.clone().unwrap_or(RRValue::None),
                    seen: ctx.node_results.len() as i64,
                }),
            ),
            Err(e) => NodeOutcome::fail(e.to_string()),
        }
    }))
    .unwrap();
    // Emits `input.count` (default 1) copies of `input.event`, numbered in `data.i`.
    r.register(mock("emit_many", &["ok"], |_, input| async move {
        let count = input.get("count").and_then(RRValue::as_i64).unwrap_or(1);
        let event = get_str(&input, "event");
        let events = (0..count)
            .map(|i| EmittedEvent::new(event.clone(), rr_value!({ i: i })))
            .collect();
        NodeOutcome::Next {
            branch: "ok".into(),
            value: input,
            events,
        }
    }))
    .unwrap();
    // Simulates a cancellation landing while the step runs, then emits an event.
    r.register(mock("cancelled_midway", &["ok"], |ctx, input| async move {
        let jobs = JobRepo::new(ctx.services.db.clone());
        jobs.archive_to_history(
            ctx.job_id,
            JobStatus::Running,
            HistoryStatus::Cancelled,
            "null",
            "[]",
            Some("cancelled by user"),
        )
        .await
        .unwrap();
        NodeOutcome::Next {
            branch: "ok".into(),
            value: input,
            events: vec![EmittedEvent::new("custom.ghost", RRValue::empty_map())],
        }
    }))
    .unwrap();
    // Emits `input.event` with `input.data`.
    r.register(mock("emit", &["ok"], |_, input| async move {
        let event = EmittedEvent::new(
            get_str(&input, "event"),
            input.get("data").cloned().unwrap_or(RRValue::empty_map()),
        );
        NodeOutcome::Next {
            branch: "ok".into(),
            value: input,
            events: vec![event],
        }
    }))
    .unwrap();
    r
}

struct Harness {
    _dir: TempDir,
    engine: Arc<Engine>,
    workflows: WorkflowRepo,
    jobs: JobRepo,
    config: Arc<ConfigStore>,
    workspaces: Arc<WorkspaceManager>,
}

impl Harness {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = caviar_storage::connect_in_memory().await.unwrap();
        let config = Arc::new(ConfigStore::load_or_init(dir.path(), core_config_schema()).unwrap());
        let workspaces = Arc::new(WorkspaceManager::new(dir.path()));
        let services = Arc::new(NodeServices {
            db: db.clone(),
            files: Arc::new(StoredFileService::new(dir.path(), db.clone())),
            workspaces: workspaces.clone(),
        });
        let engine = Arc::new(Engine::new(EngineDeps {
            db: db.clone(),
            config: config.clone(),
            registry: Arc::new(registry()),
            events: Arc::new(EventCatalog::new()),
            services,
            sse: SseHub::new(),
        }));
        Self {
            _dir: dir,
            engine,
            workflows: WorkflowRepo::new(db.clone()),
            jobs: JobRepo::new(db),
            config,
            workspaces,
        }
    }

    async fn workflow(&self, name: &str, events: &[&str], nodes: Vec<WorkflowNode>) -> Uuid {
        let now = caviar_storage::time::now();
        let record = WorkflowRecord {
            id: Uuid::now_v7(),
            name: name.into(),
            description: String::new(),
            status: WorkflowStatus::Active,
            validation_errors: vec![],
            cron: None,
            subscribed_events: events.iter().map(|e| e.to_string()).collect(),
            input_type_id: None,
            folder_id: None,
            definition: def(nodes),
            created_at: now,
            updated_at: now,
        };
        self.workflows
            .create(&record.to_row().unwrap())
            .await
            .unwrap();
        record.id
    }

    async fn replace_definition(&self, id: Uuid, nodes: Vec<WorkflowNode>) {
        let mut record = self.record(id).await;
        record.definition = def(nodes);
        assert!(
            self.workflows
                .update(&record.to_row().unwrap())
                .await
                .unwrap()
        );
    }

    async fn record(&self, id: Uuid) -> WorkflowRecord {
        WorkflowRecord::from_row(self.workflows.get(id).await.unwrap().unwrap()).unwrap()
    }

    async fn run(&self, workflow_id: Uuid, input: RRValue) -> Uuid {
        let job = self
            .engine
            .trigger_manual(workflow_id, &input)
            .await
            .unwrap()
            .id;
        self.engine.run_until_idle().await.unwrap();
        job
    }

    async fn status(&self, job: Uuid) -> JobStatus {
        self.jobs
            .get(job)
            .await
            .unwrap()
            .expect("job still live")
            .status
    }

    async fn history(&self, job: Uuid) -> HistoryRecord {
        if let Some(live) = self.jobs.get(job).await.unwrap() {
            panic!("job still {}: {:?}", live.status, live.last_error);
        }
        self.jobs
            .get_history(job)
            .await
            .unwrap()
            .expect("job archived")
    }

    async fn history_of(&self, workflow_id: Uuid) -> Vec<HistoryRecord> {
        self.jobs
            .list_history(&HistoryFilter {
                workflow_id: Some(workflow_id),
                ..Default::default()
            })
            .await
            .unwrap()
    }

    fn workspace_exists(&self, job: Uuid) -> bool {
        self.workspaces.open_job(job).dir().exists()
    }
}

fn def(nodes: Vec<WorkflowNode>) -> WorkflowDefinition {
    WorkflowDefinition {
        entry_node_id: None,
        nodes: nodes.into_iter().map(|n| (n.id.clone(), n)).collect(),
    }
}

fn n(id: &str, key: &str, input: RRValue, branches: &[(&str, &str)]) -> WorkflowNode {
    WorkflowNode {
        id: id.into(),
        label: id.into(),
        node_key: key.into(),
        input,
        branches: branches
            .iter()
            .map(|(b, t)| (b.to_string(), t.to_string()))
            .collect(),
        retry_override: None,
        ui: NodeUiPosition::default(),
        output_type_id: None,
    }
}

fn json(text: &str) -> RRValue {
    serde_json::from_str(text).unwrap()
}

// 1
#[tokio::test]
async fn linear_and_branching_dag_completes_and_cleans_workspace() {
    let h = Harness::new().await;
    let wf = h
        .workflow(
            "branching",
            &[],
            vec![
                n(
                    "first",
                    "write_ws",
                    rr_value!({ who: "{{$input.who}}" }),
                    &[("ok", "pick")],
                ),
                n(
                    "pick",
                    "route",
                    rr_value!({ route: "{{$input.dir}}" }),
                    &[("left", "l"), ("right", "r")],
                ),
                n(
                    "l",
                    "pass",
                    rr_value!({ side: "left", who: "{{first.who}}", prev: "{{$route}}" }),
                    &[],
                ),
                n("r", "pass", rr_value!({ side: "right" }), &[]),
            ],
        )
        .await;
    let mut sse = h.engine.sse().subscribe();

    let job = h.run(wf, rr_value!({ who: "ana", dir: "left" })).await;
    let hist = h.history(job).await;
    assert_eq!(hist.status, HistoryStatus::Completed);
    assert_eq!(
        json(&hist.output_json),
        rr_value!({ side: "left", who: "ana", prev: "left" })
    );
    let trace: Vec<serde_json::Value> = serde_json::from_str(&hist.trace_json).unwrap();
    let path: Vec<&str> = trace
        .iter()
        .map(|t| t["node_id"].as_str().unwrap())
        .collect();
    assert_eq!(path, ["first", "pick", "l"]);
    assert_eq!(trace[1]["branch"], "left");
    // delete_on_success (default) removed the workspace the first node wrote into.
    assert!(!h.workspace_exists(job));

    let job = h.run(wf, rr_value!({ who: "rui", dir: "right" })).await;
    assert_eq!(
        json(&h.history(job).await.output_json),
        rr_value!({ side: "right" })
    );

    let mut archived = 0;
    while let Ok(event) = sse.try_recv() {
        if matches!(
            event,
            SseEvent::JobArchived {
                status: HistoryStatus::Completed,
                ..
            }
        ) {
            archived += 1;
        }
    }
    assert_eq!(archived, 2);
}

// 2
#[tokio::test]
async fn retries_then_succeeds_or_fails_with_event() {
    let h = Harness::new().await;
    let quick = RetryPolicy {
        max_attempts: 2,
        base_delay_secs: 0,
        backoff_multiplier: 1.0,
        max_delay_secs: 0,
    };
    let mut flaky = n("call", "flaky", rr_value!({ ok_on_attempt: 1 }), &[]);
    flaky.retry_override = Some(quick.clone());
    let ok_wf = h.workflow("eventually ok", &[], vec![flaky]).await;
    let job = h.run(ok_wf, rr_value!({})).await;
    let hist = h.history(job).await;
    assert_eq!(hist.status, HistoryStatus::Completed);
    assert_eq!(json(&hist.output_json), rr_value!({ attempt: 1 }));
    let trace: Vec<serde_json::Value> = serde_json::from_str(&hist.trace_json).unwrap();
    assert_eq!(
        trace
            .iter()
            .map(|t| t["outcome"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["retry", "next"]
    );

    let notifier = h
        .workflow(
            "notify",
            &["system.job.failed"],
            vec![n("note", "pass", rr_value!({}), &[])],
        )
        .await;
    let mut always = n("call", "flaky", rr_value!({}), &[]);
    always.retry_override = Some(quick);
    let bad_wf = h.workflow("never ok", &[], vec![always]).await;
    let job = h.run(bad_wf, rr_value!({})).await;

    let failed = h.jobs.get(job).await.unwrap().unwrap();
    assert_eq!((failed.status, failed.attempt), (JobStatus::Failed, 2));
    assert_eq!(
        failed.last_error.as_deref(),
        Some("upstream timeout (gave up after 2 retries)")
    );
    assert!(h.workspace_exists(job), "failed job keeps its workspace");

    let notes = h.history_of(notifier).await;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].trigger_kind, TriggerKind::Event);
    assert_eq!(notes[0].trigger_source, "system.job.failed");
    let payload = json(&notes[0].input_json);
    assert_eq!(get_str(&payload, "job_id"), job.to_string());
    assert_eq!(get_str(&payload, "workflow_name"), "never ok");
    assert_eq!(get_str(&payload, "node_id"), "call");
    assert!(get_str(&payload, "error").contains("upstream timeout"));
}

// 3
#[tokio::test]
async fn on_error_edge_routes_to_handler() {
    let h = Harness::new().await;
    let wf = h
        .workflow(
            "handled",
            &["never.used"],
            vec![
                n(
                    "risky",
                    "boom",
                    rr_value!({}),
                    &[("ok", "after"), ("on_error", "handler")],
                ),
                n("after", "pass", rr_value!({}), &[]),
                n(
                    "handler",
                    "pass",
                    rr_value!({ caught: "{{$error}}", at: "{{risky.node_id}}" }),
                    &[],
                ),
            ],
        )
        .await;
    let job = h.run(wf, rr_value!({})).await;
    let hist = h.history(job).await;
    assert_eq!(hist.status, HistoryStatus::Completed);
    assert_eq!(
        json(&hist.output_json),
        rr_value!({ caught: "kaboom", at: "risky" })
    );
}

// 4
#[tokio::test]
async fn wait_user_pauses_notifies_and_resumes() {
    let h = Harness::new().await;
    let watcher = h
        .workflow(
            "watch",
            &["system.job.waiting_user"],
            vec![n("w", "pass", rr_value!({}), &[])],
        )
        .await;
    let wf = h
        .workflow(
            "approval",
            &[],
            vec![
                n(
                    "first",
                    "ask",
                    rr_value!({ title: "Approve invoice" }),
                    &[("ok", "second")],
                ),
                n(
                    "second",
                    "ask",
                    rr_value!({ title: "Really?" }),
                    &[("ok", "done")],
                ),
                n(
                    "done",
                    "pass",
                    rr_value!({ a: "{{first.approved}}", b: "{{$sure}}" }),
                    &[],
                ),
            ],
        )
        .await;
    let job = h.run(wf, rr_value!({})).await;
    assert_eq!(h.status(job).await, JobStatus::WaitingUser);
    assert_eq!(h.jobs.count_waiting_user().await.unwrap(), 1);
    let prompt: serde_json::Value = serde_json::from_str(
        &h.jobs
            .get(job)
            .await
            .unwrap()
            .unwrap()
            .waiting_prompt_json
            .unwrap(),
    )
    .unwrap();
    assert_eq!(prompt["title"], "Approve invoice");

    let seen = h.history_of(watcher).await;
    assert_eq!(seen.len(), 1);
    assert_eq!(
        get_str(&json(&seen[0].input_json), "title"),
        "Approve invoice"
    );

    h.engine
        .resume(job, &rr_value!({ approved: true }))
        .await
        .unwrap();
    assert!(
        h.engine.resume(job, &rr_value!({})).await.is_err(),
        "already resumed"
    );
    h.engine.run_until_idle().await.unwrap();
    // The first answer was consumed: the second prompt waits for its own.
    let paused = h.jobs.get(job).await.unwrap().unwrap();
    assert_eq!(
        (paused.status, paused.current_node_id.as_str()),
        (JobStatus::WaitingUser, "second")
    );
    assert!(paused.resume_payload_json.is_none());

    h.engine
        .resume(job, &rr_value!({ sure: "yes" }))
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();
    assert_eq!(
        json(&h.history(job).await.output_json),
        rr_value!({ a: true, b: "yes" })
    );
    // Each pause notifies: the watcher is not part of the paused job's lineage.
    assert_eq!(h.history_of(watcher).await.len(), 2);
    assert!(matches!(
        h.engine.resume(Uuid::now_v7(), &rr_value!({})).await,
        Err(caviar_core::event_bus::EngineError::JobNotFound(_))
    ));
}

// 5
#[tokio::test]
async fn wait_until_sleeps_then_continues() {
    let h = Harness::new().await;
    let wf = h
        .workflow(
            "nap",
            &[],
            vec![
                n(
                    "nap",
                    "sleep",
                    rr_value!({ ms: 60_000 }),
                    &[("ok", "after")],
                ),
                n("after", "pass", rr_value!({ slept: "{{nap.slept}}" }), &[]),
            ],
        )
        .await;
    let job = h.run(wf, rr_value!({})).await;
    let waiting = h.jobs.get(job).await.unwrap().unwrap();
    assert_eq!(waiting.status, JobStatus::WaitingTime);
    assert_eq!(waiting.current_node_id, "after");
    let wake = waiting.next_run_at.unwrap();
    assert!(!h.engine.tick_at(Utc::now()).await.unwrap(), "not due yet");

    assert!(h.engine.tick_at(wake).await.unwrap());
    assert_eq!(
        json(&h.history(job).await.output_json),
        rr_value!({ slept: 60_000 })
    );

    // A timer on an unconnected branch completes the job when it fires.
    let tail = h
        .workflow(
            "tail nap",
            &[],
            vec![n("nap", "sleep", rr_value!({ ms: 5 }), &[])],
        )
        .await;
    let job = h.run(tail, rr_value!({})).await;
    assert_eq!(h.status(job).await, JobStatus::WaitingTime);
    tokio::time::sleep(Duration::from_millis(20)).await;
    h.engine.run_until_idle().await.unwrap();
    assert_eq!(
        json(&h.history(job).await.output_json),
        rr_value!({ slept: 5 })
    );
}

// 6
#[tokio::test]
async fn editing_workflow_does_not_break_paused_job() {
    let h = Harness::new().await;
    let wf = h
        .workflow(
            "editable",
            &[],
            vec![
                n(
                    "ask",
                    "ask",
                    rr_value!({ title: "ok?" }),
                    &[("ok", "finish")],
                ),
                n("finish", "pass", rr_value!({ version: "v1" }), &[]),
            ],
        )
        .await;
    let job = h.run(wf, rr_value!({})).await;
    assert_eq!(h.status(job).await, JobStatus::WaitingUser);

    // The node the job is parked on no longer exists in the new version.
    h.replace_definition(
        wf,
        vec![n("other", "pass", rr_value!({ version: "v2" }), &[])],
    )
    .await;
    h.engine
        .resume(job, &rr_value!({ yes: true }))
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();
    assert_eq!(
        json(&h.history(job).await.output_json),
        rr_value!({ version: "v1" })
    );

    // New jobs use the new version.
    let job = h.run(wf, rr_value!({})).await;
    assert_eq!(
        json(&h.history(job).await.output_json),
        rr_value!({ version: "v2" })
    );
}

// 7
#[tokio::test]
async fn failed_job_retry_step_and_latest() {
    let h = Harness::new().await;
    let wf = h
        .workflow("fragile", &[], vec![n("bad", "boom", rr_value!({}), &[])])
        .await;
    let job = h.run(wf, rr_value!({ n: 1 })).await;
    assert_eq!(h.status(job).await, JobStatus::Failed);
    assert!(
        h.engine
            .retry_failed(Uuid::now_v7(), RetryMode::Step)
            .await
            .is_err()
    );

    h.replace_definition(
        wf,
        vec![n("fixed", "pass", rr_value!({ n: "{{$input.n}}" }), &[])],
    )
    .await;

    // `step` reruns the failed node from the original snapshot: still broken.
    h.engine.retry_failed(job, RetryMode::Step).await.unwrap();
    h.engine.run_until_idle().await.unwrap();
    let again = h.jobs.get(job).await.unwrap().unwrap();
    assert_eq!(
        (again.status, again.current_node_id.as_str()),
        (JobStatus::Failed, "bad")
    );
    let trace: Vec<serde_json::Value> = serde_json::from_str(&again.trace_json).unwrap();
    assert_eq!(trace.len(), 2);

    // `latest` restarts from the entry node of the fixed workflow, keeping the input.
    h.engine.retry_failed(job, RetryMode::Latest).await.unwrap();
    assert!(
        h.engine.retry_failed(job, RetryMode::Latest).await.is_err(),
        "not failed now"
    );
    h.engine.run_until_idle().await.unwrap();
    let hist = h.history(job).await;
    assert_eq!(hist.status, HistoryStatus::Completed);
    assert_eq!(json(&hist.output_json), rr_value!({ n: 1 }));
}

// 8
#[tokio::test]
async fn event_dispatch_with_loop_and_depth_guards() {
    let h = Harness::new().await;
    let emitter = |event: &str| {
        n(
            "e",
            "emit",
            rr_value!({ event: event, data: { n: "{{$input.n ?? 0}}" } }),
            &[],
        )
    };

    // Fan-out to a subscriber, sharing the correlation id one level deeper.
    let source = h
        .workflow("source", &[], vec![emitter("custom.ping")])
        .await;
    let listener = h
        .workflow(
            "listener",
            &["custom.ping"],
            vec![n("l", "pass", rr_value!({}), &[])],
        )
        .await;
    let root = h.run(source, rr_value!({ n: 7 })).await;
    let heard = h.history_of(listener).await;
    assert_eq!(heard.len(), 1);
    assert_eq!(
        heard[0].correlation_id,
        h.history(root).await.correlation_id
    );
    assert_eq!(json(&heard[0].input_json), rr_value!({ n: 7 }));

    // A workflow that re-emits the event it listens to runs once per chain.
    let looper = h
        .workflow("looper", &["custom.loop"], vec![emitter("custom.loop")])
        .await;
    h.run(looper, rr_value!({})).await;
    assert_eq!(h.history_of(looper).await.len(), 1);

    // A chain of distinct workflows stops at max_event_depth.
    h.config
        .update(rr_value!({ engine: { max_event_depth: 2 } }))
        .await
        .unwrap();
    let start = h.workflow("c0", &[], vec![emitter("custom.c1")]).await;
    let c1 = h
        .workflow("c1", &["custom.c1"], vec![emitter("custom.c2")])
        .await;
    let c2 = h
        .workflow("c2", &["custom.c2"], vec![emitter("custom.c3")])
        .await;
    let c3 = h
        .workflow(
            "c3",
            &["custom.c3"],
            vec![n("end", "pass", rr_value!({}), &[])],
        )
        .await;
    h.run(start, rr_value!({})).await;
    assert_eq!(h.history_of(c1).await.len(), 1);
    assert_eq!(h.history_of(c2).await.len(), 1, "depth 2 is allowed");
    assert!(h.history_of(c3).await.is_empty(), "depth 3 is blocked");
    assert!(h.jobs.list(&Default::default()).await.unwrap().is_empty());
}

// 9
#[tokio::test]
async fn crash_recovery_requeues_running_job() {
    let h = Harness::new().await;
    let wf = h
        .workflow(
            "survivor",
            &[],
            vec![n("only", "pass", rr_value!({ ok: true }), &[])],
        )
        .await;
    let record = h.record(wf).await;
    let job_id = Uuid::now_v7();
    h.jobs
        .insert(&NewJob {
            id: job_id,
            workflow_id: wf,
            workflow_name: record.name.clone(),
            workflow_snapshot_json: serde_json::to_string(&record.definition).unwrap(),
            trigger_kind: TriggerKind::Manual,
            trigger_source: "manual".into(),
            correlation_id: job_id,
            event_depth: 0,
            entry_node_id: "only".into(),
            input_json: "{}".into(),
            ancestor_workflow_ids: Vec::new(),
            debug_state_json: None,
            parent: None,
        })
        .await
        .unwrap();
    // A previous process claimed it and died mid-step.
    h.jobs.claim_next_ready(Utc::now()).await.unwrap().unwrap();
    assert_eq!(h.status(job_id).await, JobStatus::Running);

    let handle = h.engine.start().await.unwrap();
    let mut finished = None;
    for _ in 0..200 {
        if let Some(hist) = h.jobs.get_history(job_id).await.unwrap() {
            finished = Some(hist);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let hist = finished.expect("worker finished the recovered job");
    assert_eq!(json(&hist.output_json), rr_value!({ ok: true }));

    // The live worker also picks up new work as soon as it is notified.
    let job = h
        .engine
        .trigger_manual(wf, &rr_value!({}))
        .await
        .unwrap()
        .id;
    let mut done = false;
    for _ in 0..200 {
        if h.jobs.get_history(job).await.unwrap().is_some() {
            done = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(done);
    tokio::time::timeout(Duration::from_secs(5), handle.shutdown())
        .await
        .expect("graceful shutdown");
}

#[tokio::test]
async fn cron_fires_once_per_minute_in_configured_timezone() {
    let h = Harness::new().await;
    let wf = h
        .workflow(
            "morning",
            &[],
            vec![n(
                "only",
                "pass",
                rr_value!({ at: "{{$input.scheduled_at}}" }),
                &[],
            )],
        )
        .await;
    let mut record = h.record(wf).await;
    record.cron = Some("30 9 * * *".into());
    h.workflows.update(&record.to_row().unwrap()).await.unwrap();
    h.config
        .update(rr_value!({ general: { timezone: "Europe/Lisbon" } }))
        .await
        .unwrap();

    // 09:30 in Lisbon (UTC+1 in summer) is 08:30 UTC.
    let due = Utc.with_ymd_and_hms(2026, 7, 1, 8, 30, 20).unwrap();
    let started = h.engine.cron_tick(due).await.unwrap();
    assert_eq!(started.len(), 1);
    assert!(
        h.engine
            .cron_tick(due + chrono::TimeDelta::seconds(15))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        h.engine
            .cron_tick(due + chrono::TimeDelta::hours(1))
            .await
            .unwrap()
            .is_empty()
    );

    h.engine.run_until_idle().await.unwrap();
    let hist = h.history(started[0]).await;
    assert_eq!(hist.trigger_kind, TriggerKind::Cron);
    assert_eq!(
        json(&hist.output_json),
        rr_value!({ at: "2026-07-01T09:30:00+01:00" })
    );
}

#[tokio::test]
async fn fan_out_spawns_every_sibling_but_cycles_stay_blocked() {
    let h = Harness::new().await;
    // Generous depth so only the lineage guard can stop the cycles below.
    h.config
        .update(rr_value!({ engine: { max_event_depth: 20 } }))
        .await
        .unwrap();

    // One job emitting 3 identical events starts 3 jobs of the subscriber.
    let splitter = h
        .workflow(
            "splitter",
            &[],
            vec![n(
                "split",
                "emit_many",
                rr_value!({ event: "custom.item", count: 3 }),
                &[],
            )],
        )
        .await;
    let worker = h
        .workflow(
            "worker",
            &["custom.item"],
            vec![n("w", "pass", rr_value!({ i: "{{$input.i}}" }), &[])],
        )
        .await;
    let mut sse = h.engine.sse().subscribe();
    let root = h.run(splitter, rr_value!({})).await;
    let correlation = h.history(root).await.correlation_id;
    let children = h.history_of(worker).await;
    assert_eq!(children.len(), 3);
    let mut items: Vec<i64> = children
        .iter()
        .map(|c| {
            json(&c.output_json)
                .get("i")
                .and_then(RRValue::as_i64)
                .unwrap()
        })
        .collect();
    items.sort();
    assert_eq!(items, [0, 1, 2]);
    assert!(children.iter().all(|c| c.correlation_id == correlation));
    // Spawned jobs are announced as soon as they exist.
    let mut announced = 0;
    while let Ok(event) = sse.try_recv() {
        if let SseEvent::JobUpdated {
            workflow_id,
            status: JobStatus::Ready,
            ..
        } = event
            && workflow_id == worker
        {
            announced += 1;
        }
    }
    assert!(announced >= 3, "announced {announced}");

    // A → A: a workflow re-emitting what it listens to runs once.
    let selfish = h
        .workflow(
            "selfish",
            &["custom.self"],
            vec![n(
                "again",
                "emit_many",
                rr_value!({ event: "custom.self", count: 2 }),
                &[],
            )],
        )
        .await;
    h.run(selfish, rr_value!({})).await;
    assert_eq!(h.history_of(selfish).await.len(), 1);

    // A → B → A: B (fanned out 3 times) may not restart A.
    let a = h
        .workflow(
            "ping",
            &["custom.pong"],
            vec![n(
                "p",
                "emit_many",
                rr_value!({ event: "custom.ping", count: 3 }),
                &[],
            )],
        )
        .await;
    let b = h
        .workflow(
            "pong",
            &["custom.ping"],
            vec![n(
                "q",
                "emit_many",
                rr_value!({ event: "custom.pong" }),
                &[],
            )],
        )
        .await;
    h.run(a, rr_value!({})).await;
    assert_eq!(h.history_of(a).await.len(), 1);
    assert_eq!(h.history_of(b).await.len(), 3);
    assert!(h.jobs.list(&Default::default()).await.unwrap().is_empty());
}

#[tokio::test]
async fn raw_input_nodes_evaluate_with_context_scope() {
    let h = Harness::new().await;
    let wf = h
        .workflow(
            "raw",
            &[],
            vec![
                n(
                    "first",
                    "pass",
                    rr_value!({ amount: 120 }),
                    &[("ok", "check")],
                ),
                n(
                    "check",
                    "raw_eval",
                    rr_value!({ expr: "{{$amount > 100 && $input.kind == \"bill\"}}" }),
                    &[],
                ),
            ],
        )
        .await;
    let job = h.run(wf, rr_value!({ kind: "bill" })).await;
    let out = json(&h.history(job).await.output_json);
    assert_eq!(
        get_str(&out, "raw"),
        "{{$amount > 100 && $input.kind == \"bill\"}}",
        "input reached the node uninterpolated"
    );
    assert_eq!(out.get("value"), Some(&RRValue::from(true)));
    assert_eq!(out.get("input"), Some(&rr_value!({ kind: "bill" })));
    assert_eq!(out.get("prev"), Some(&rr_value!({ amount: 120 })));
    assert_eq!(out.get("seen"), Some(&RRValue::from(1)));
}

#[tokio::test]
async fn cancelled_job_emits_no_ghost_events() {
    let h = Harness::new().await;
    let listener = h
        .workflow(
            "listener",
            &["custom.ghost"],
            vec![n("l", "pass", rr_value!({}), &[])],
        )
        .await;
    let wf = h
        .workflow(
            "doomed",
            &[],
            vec![
                n("step", "cancelled_midway", rr_value!({}), &[("ok", "next")]),
                n("next", "pass", rr_value!({}), &[]),
            ],
        )
        .await;
    let job = h.run(wf, rr_value!({})).await;
    let hist = h.history(job).await;
    assert_eq!(hist.status, HistoryStatus::Cancelled);
    assert_eq!(hist.last_error.as_deref(), Some("cancelled by user"));
    assert!(
        h.history_of(listener).await.is_empty(),
        "no ghost event jobs"
    );
    assert!(h.jobs.list(&Default::default()).await.unwrap().is_empty());
}
