use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use caviar_core::engine::now_epoch_ms;
use caviar_core::{
    Node, NodeContext, NodeOutcome, RetryPolicy, Trigger, TriggerContext, TriggerError,
    TriggerKind, TriggerReport, TriggerScheduler, WorkerConfig, Workflow, WorkflowEngine,
    WorkflowRegistry, WorkflowStore, WorkspaceManager,
};
use caviar_protocol::{HistoryStatus, JobStatus, TriggerRunStatus};
use caviar_storage::SqliteStore;
use serde_json::json;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

struct MockBatchTrigger {
    id: &'static str,
    topic: &'static str,
    events: Vec<(&'static str, &'static str)>,
}

#[async_trait]
impl Trigger for MockBatchTrigger {
    fn id(&self) -> &str {
        self.id
    }

    fn kind(&self) -> TriggerKind {
        TriggerKind::ManualOnly
    }

    async fn run(&self, ctx: &TriggerContext) -> Result<TriggerReport, TriggerError> {
        let mut report = TriggerReport::default();

        for (ext_id, payload) in &self.events {
            if ctx.has_processed(ext_id).await? {
                report.events_skipped += 1;
                continue;
            }

            let draft = ctx
                .create_job(
                    self.topic,
                    Some((*ext_id).to_string()),
                    json!({ "external_id": ext_id }),
                )
                .await?;
            draft
                .workspace()
                .write_json("input.json", &json!({ "raw": payload }))
                .await?;

            match draft.commit().await? {
                Some(_) => report.jobs_enqueued += 1,
                None => report.events_skipped += 1,
            }
        }

        ctx.save_cursor(json!({ "seen_count": self.events.len() }))
            .await?;

        Ok(report)
    }
}

struct ParseNode;

#[async_trait]
impl Node for ParseNode {
    fn id(&self) -> &str {
        "mock_parser"
    }

    async fn execute(&self, ctx: &NodeContext) -> NodeOutcome {
        let input: serde_json::Value = match ctx.workspace.read_json("input.json").await {
            Ok(v) => v,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: err.to_string(),
                };
            }
        };

        let raw = input["raw"].as_str().unwrap_or_default().to_uppercase();
        if let Err(err) = ctx
            .workspace
            .write_json("parsed.json", &json!({ "normalized": raw }))
            .await
        {
            return NodeOutcome::FailPermanent {
                reason: err.to_string(),
            };
        }

        NodeOutcome::Continue
    }
}

struct CleanupNode;

#[async_trait]
impl Node for CleanupNode {
    fn id(&self) -> &str {
        "cleanup"
    }

    async fn execute(&self, ctx: &NodeContext) -> NodeOutcome {
        let parsed: serde_json::Value = ctx
            .workspace
            .read_json("parsed.json")
            .await
            .unwrap_or_else(|_| json!({}));

        if let Err(err) = ctx.delete_workspace().await {
            return NodeOutcome::Retry {
                reason: err.to_string(),
                after: Some(Duration::from_millis(10)),
            };
        }

        NodeOutcome::Complete { summary: parsed }
    }
}

struct FlakyNode {
    failures_remaining: AtomicU32,
}

#[async_trait]
impl Node for FlakyNode {
    fn id(&self) -> &str {
        "flaky_sender"
    }

    async fn execute(&self, _ctx: &NodeContext) -> NodeOutcome {
        let prev = self.failures_remaining.load(Ordering::SeqCst);
        if prev > 0 {
            self.failures_remaining.fetch_sub(1, Ordering::SeqCst);
            return NodeOutcome::Retry {
                reason: format!("transient network error (remaining={prev})"),
                after: Some(Duration::from_millis(10)),
            };
        }
        NodeOutcome::Continue
    }
}

struct ToggleFailNode {
    should_fail: Arc<AtomicBool>,
}

#[async_trait]
impl Node for ToggleFailNode {
    fn id(&self) -> &str {
        "toggle_extractor"
    }

    async fn execute(&self, _ctx: &NodeContext) -> NodeOutcome {
        if self.should_fail.load(Ordering::SeqCst) {
            NodeOutcome::FailPermanent {
                reason: "regex did not match invoice amount".to_string(),
            }
        } else {
            NodeOutcome::Continue
        }
    }
}

fn fast_worker_config() -> WorkerConfig {
    WorkerConfig {
        max_concurrent_jobs: 2,
        poll_interval_secs: 1,
        default_max_attempts: 5,
        shutdown_timeout_secs: 5,
    }
}

#[tokio::test]
async fn multi_step_workflow_with_trigger_deduplication_and_cleanup() {
    let temp = TempDir::new().expect("temp dir");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));

    let mut registry = WorkflowRegistry::new();
    registry
        .register(
            Workflow::new("invoice_pipeline", "ev_charging_invoice")
                .add_step(Arc::new(ParseNode))
                .add_step(Arc::new(CleanupNode)),
        )
        .expect("register workflow");
    let registry = Arc::new(registry);

    let engine = WorkflowEngine::new(
        store.clone(),
        registry.clone(),
        workspaces.clone(),
        fast_worker_config(),
    );

    let mut scheduler = TriggerScheduler::new(
        store.clone(),
        registry,
        workspaces.clone(),
        engine.enqueue_notify(),
    );
    scheduler.register(Arc::new(MockBatchTrigger {
        id: "mock_mail",
        topic: "ev_charging_invoice",
        events: vec![
            ("msg-1", "12.45 eur"),
            ("msg-2", "18.90 eur"),
            ("msg-1", "12.45 eur"), // duplicate in same poll
        ],
    }));

    let report = scheduler
        .run_trigger_now("mock_mail")
        .await
        .expect("run trigger");
    assert_eq!(report.jobs_enqueued, 2);
    assert_eq!(report.events_skipped, 1);

    // Second run with the same events skips all 3 via processed_events dedup
    let second_report = scheduler
        .run_trigger_now("mock_mail")
        .await
        .expect("second trigger run");
    assert_eq!(second_report.jobs_enqueued, 0);
    assert_eq!(second_report.events_skipped, 3);

    let trigger_state = store
        .get_trigger_state("mock_mail")
        .await
        .expect("get state")
        .expect("state exists");
    assert_eq!(trigger_state.last_status, TriggerRunStatus::Ok);
    assert_eq!(trigger_state.cursor, json!({ "seen_count": 3 }));

    // Run worker loop until both jobs complete
    let cancel = CancellationToken::new();
    let worker_engine = engine.clone();
    let worker_cancel = cancel.clone();
    let worker = tokio::spawn(async move { worker_engine.run_worker(worker_cancel).await });

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if store
            .list_queue_jobs()
            .await
            .expect("list queue")
            .is_empty()
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for queue to drain"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    cancel.cancel();
    worker.await.expect("worker join").expect("worker ok");

    let history = store.list_history(10, 0).await.expect("list history");
    assert_eq!(history.len(), 2);
    for entry in &history {
        assert_eq!(entry.status, HistoryStatus::Completed);
        assert_eq!(entry.node_trace.len(), 2);
        assert_eq!(entry.node_trace[0].node_id, "mock_parser");
        assert_eq!(entry.node_trace[1].node_id, "cleanup");
        assert!(!workspaces.workspace_dir(entry.id).exists());
    }
}

#[tokio::test]
async fn transient_retries_succeed_on_subsequent_attempt() {
    let temp = TempDir::new().expect("temp dir");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));

    let mut registry = WorkflowRegistry::new();
    registry
        .register(
            Workflow::new("retry_wf", "retry_topic")
                .add_step(Arc::new(ParseNode))
                .add_step_with_retry(
                    Arc::new(FlakyNode {
                        failures_remaining: AtomicU32::new(2),
                    }),
                    RetryPolicy::new(4, Duration::from_millis(5), Duration::from_millis(20)),
                )
                .add_step(Arc::new(CleanupNode)),
        )
        .expect("register");
    let registry = Arc::new(registry);

    let engine = WorkflowEngine::new(
        store.clone(),
        registry.clone(),
        workspaces.clone(),
        fast_worker_config(),
    );

    let mut scheduler =
        TriggerScheduler::new(store.clone(), registry, workspaces, engine.enqueue_notify());
    scheduler.register(Arc::new(MockBatchTrigger {
        id: "retry_trigger",
        topic: "retry_topic",
        events: vec![("ev-retry-1", "ok")],
    }));
    scheduler.run_trigger_now("retry_trigger").await.unwrap();

    // Step 0: ParseNode -> advances to flaky_sender
    assert!(engine.process_one_due_job().await.unwrap());
    // Attempt 1 on flaky_sender -> waiting_retry
    assert!(engine.process_one_due_job().await.unwrap());
    let job = &store.list_queue_jobs().await.unwrap()[0];
    assert_eq!(job.status, JobStatus::WaitingRetry);
    assert_eq!(job.attempt, 1);

    tokio::time::sleep(Duration::from_millis(20)).await;
    // Attempt 2 on flaky_sender -> waiting_retry
    assert!(engine.process_one_due_job().await.unwrap());
    let job = &store.list_queue_jobs().await.unwrap()[0];
    assert_eq!(job.status, JobStatus::WaitingRetry);
    assert_eq!(job.attempt, 2);

    tokio::time::sleep(Duration::from_millis(20)).await;
    // Attempt 3 on flaky_sender -> succeeds & advances to cleanup
    assert!(engine.process_one_due_job().await.unwrap());
    // Cleanup -> completes
    assert!(engine.process_one_due_job().await.unwrap());

    assert!(store.list_queue_jobs().await.unwrap().is_empty());
    let history = store.list_history(10, 0).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, HistoryStatus::Completed);
    // 1 parse + 3 flaky attempts + 1 cleanup = 5 trace entries
    assert_eq!(history[0].node_trace.len(), 5);
}

#[tokio::test]
async fn permanent_failure_preserves_workspace_and_allows_manual_retry() {
    let temp = TempDir::new().expect("temp dir");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));
    let should_fail = Arc::new(AtomicBool::new(true));

    let mut registry = WorkflowRegistry::new();
    registry
        .register(
            Workflow::new("dlq_wf", "dlq_topic")
                .add_step(Arc::new(ParseNode))
                .add_step(Arc::new(ToggleFailNode {
                    should_fail: should_fail.clone(),
                }))
                .add_step(Arc::new(CleanupNode)),
        )
        .expect("register");
    let registry = Arc::new(registry);

    let engine = WorkflowEngine::new(
        store.clone(),
        registry.clone(),
        workspaces.clone(),
        fast_worker_config(),
    );

    let mut scheduler = TriggerScheduler::new(
        store.clone(),
        registry,
        workspaces.clone(),
        engine.enqueue_notify(),
    );
    scheduler.register(Arc::new(MockBatchTrigger {
        id: "dlq_trigger",
        topic: "dlq_topic",
        events: vec![("ev-dlq-1", "invoice")],
    }));
    scheduler.run_trigger_now("dlq_trigger").await.unwrap();

    // Parse succeeds, ToggleFailNode fails permanently
    assert!(engine.process_one_due_job().await.unwrap());
    assert!(engine.process_one_due_job().await.unwrap());

    let jobs = store.list_queue_jobs().await.unwrap();
    assert_eq!(jobs.len(), 1);
    let dead_job = &jobs[0];
    assert_eq!(dead_job.status, JobStatus::DeadLetter);
    assert!(
        dead_job
            .last_error
            .as_deref()
            .unwrap_or_default()
            .contains("regex did not match")
    );

    // Workspace must remain intact for inspection
    let handle = workspaces.handle(dead_job.id);
    assert!(handle.exists("input.json").await.unwrap());
    assert!(handle.exists("parsed.json").await.unwrap());

    // Operator fixes extractor & clicks Retry
    should_fail.store(false, Ordering::SeqCst);
    assert!(
        store
            .retry_dead_letter_job(dead_job.id, now_epoch_ms())
            .await
            .unwrap()
    );

    // ToggleFailNode now succeeds -> Cleanup runs -> job completes and workspace is removed
    assert!(engine.process_one_due_job().await.unwrap());
    assert!(engine.process_one_due_job().await.unwrap());

    assert!(store.list_queue_jobs().await.unwrap().is_empty());
    assert!(!workspaces.workspace_dir(dead_job.id).exists());
    let history = store.list_history(10, 0).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, HistoryStatus::Completed);
}

#[tokio::test]
async fn exhausted_retries_move_job_to_dead_letter_and_can_be_cancelled() {
    let temp = TempDir::new().expect("temp dir");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));

    let mut registry = WorkflowRegistry::new();
    registry
        .register(
            Workflow::new("exhaust_wf", "exhaust_topic").add_step_with_retry(
                Arc::new(FlakyNode {
                    failures_remaining: AtomicU32::new(10),
                }),
                RetryPolicy::new(2, Duration::from_millis(5), Duration::from_millis(10)),
            ),
        )
        .expect("register");
    let registry = Arc::new(registry);

    let engine = WorkflowEngine::new(
        store.clone(),
        registry.clone(),
        workspaces.clone(),
        fast_worker_config(),
    );

    let mut scheduler = TriggerScheduler::new(
        store.clone(),
        registry,
        workspaces.clone(),
        engine.enqueue_notify(),
    );
    scheduler.register(Arc::new(MockBatchTrigger {
        id: "exhaust_trigger",
        topic: "exhaust_topic",
        events: vec![("ev-exhaust-1", "fail")],
    }));
    scheduler.run_trigger_now("exhaust_trigger").await.unwrap();

    // Attempt 1 -> waiting_retry
    assert!(engine.process_one_due_job().await.unwrap());
    tokio::time::sleep(Duration::from_millis(20)).await;
    // Attempt 2 == max_attempts -> dead_letter
    assert!(engine.process_one_due_job().await.unwrap());

    let jobs = store.list_queue_jobs().await.unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].status, JobStatus::DeadLetter);
    assert!(workspaces.workspace_dir(jobs[0].id).exists());

    // Cancel & remove workspace
    let cancelled = store
        .cancel_job(jobs[0].id, "operator cancelled", now_epoch_ms())
        .await
        .unwrap();
    assert!(cancelled);
    workspaces.delete_workspace(jobs[0].id).await.unwrap();

    assert!(store.list_queue_jobs().await.unwrap().is_empty());
    let history = store.list_history(10, 0).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, HistoryStatus::Cancelled);
}

#[tokio::test]
async fn simulated_restart_recovers_in_flight_running_jobs() {
    let temp = TempDir::new().expect("temp dir");
    let db_path = temp.path().join("caviar.db");
    let workspace_root = temp.path().join("workspace");

    let build_registry = || {
        let mut registry = WorkflowRegistry::new();
        registry
            .register(
                Workflow::new("restart_wf", "restart_topic")
                    .add_step(Arc::new(ParseNode))
                    .add_step(Arc::new(CleanupNode)),
            )
            .expect("register");
        Arc::new(registry)
    };

    // Process 1: enqueue job and acquire it into `running`, then "crash" without finishing
    let crashed_job_id = {
        let store = Arc::new(SqliteStore::connect(&db_path).await.expect("connect db 1"));
        let workspaces = Arc::new(WorkspaceManager::new(&workspace_root));
        let registry = build_registry();
        let engine = WorkflowEngine::new(
            store.clone(),
            registry.clone(),
            workspaces.clone(),
            fast_worker_config(),
        );
        let mut scheduler =
            TriggerScheduler::new(store.clone(), registry, workspaces, engine.enqueue_notify());
        scheduler.register(Arc::new(MockBatchTrigger {
            id: "restart_trigger",
            topic: "restart_topic",
            events: vec![("ev-crash-1", "survives restart")],
        }));
        scheduler.run_trigger_now("restart_trigger").await.unwrap();

        let claimed = store
            .acquire_next_due_job(now_epoch_ms())
            .await
            .unwrap()
            .expect("claimed job");
        assert_eq!(claimed.status, JobStatus::Running);
        claimed.id
    };

    // Process 2: reopen SQLite DB and recover in-flight job
    let store = Arc::new(SqliteStore::connect(&db_path).await.expect("connect db 2"));
    let workspaces = Arc::new(WorkspaceManager::new(&workspace_root));
    let registry = build_registry();
    let engine = WorkflowEngine::new(
        store.clone(),
        registry,
        workspaces.clone(),
        fast_worker_config(),
    );

    let recovered = engine.recover_on_startup().await.expect("recover");
    assert_eq!(recovered, 1);

    let job = store
        .get_job(crashed_job_id)
        .await
        .unwrap()
        .expect("job still in queue");
    assert_eq!(job.status, JobStatus::Pending);

    // Run both steps to completion
    assert!(engine.process_one_due_job().await.unwrap());
    assert!(engine.process_one_due_job().await.unwrap());

    assert!(store.list_queue_jobs().await.unwrap().is_empty());
    assert!(!workspaces.workspace_dir(crashed_job_id).exists());
    let history = store.list_history(10, 0).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, crashed_job_id);
    assert_eq!(
        history[0].summary,
        json!({ "normalized": "SURVIVES RESTART" })
    );
}

#[tokio::test]
async fn unregistered_topic_moves_to_dead_letter() {
    let temp = TempDir::new().expect("temp dir");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));
    let registry = Arc::new(WorkflowRegistry::new());

    let engine = WorkflowEngine::new(
        store.clone(),
        registry.clone(),
        workspaces.clone(),
        fast_worker_config(),
    );

    let mut scheduler =
        TriggerScheduler::new(store.clone(), registry, workspaces, engine.enqueue_notify());
    scheduler.register(Arc::new(MockBatchTrigger {
        id: "orphan_trigger",
        topic: "unknown_topic",
        events: vec![("ev-unknown-1", "data")],
    }));
    scheduler.run_trigger_now("orphan_trigger").await.unwrap();

    assert!(engine.process_one_due_job().await.unwrap());

    let jobs = store.list_queue_jobs().await.unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].status, JobStatus::DeadLetter);
    assert!(
        jobs[0]
            .last_error
            .as_deref()
            .unwrap_or_default()
            .contains("no workflow registered")
    );
}
