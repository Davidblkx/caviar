//! Integration tests for DB-backed dynamic workflows, template chaining,
//! `when` conditional skipping, dead-letter config edits, and live scheduler reload.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use caviar_core::{
    NodeCatalog, NodeContext, NodeHandler, NodeOutcome, StoreError, TriggerCatalog, TriggerContext,
    TriggerError, TriggerHandler, TriggerReport, TriggerScheduler, WorkerConfig, WorkflowEngine,
    WorkflowStore, WorkspaceManager,
};
use caviar_protocol::{
    HistoryStatus, JobStatus, NodeTypeDescriptor, TriggerTypeDescriptor, WorkflowDefinition,
    WorkflowStepDef, WorkflowTriggerDef,
};
use caviar_storage::SqliteStore;
use serde_json::{Value as JsonValue, json};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

struct EmitTrigger {
    counter: AtomicUsize,
}

impl EmitTrigger {
    fn new() -> Self {
        Self {
            counter: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl TriggerHandler for EmitTrigger {
    fn descriptor(&self) -> TriggerTypeDescriptor {
        TriggerTypeDescriptor {
            type_id: "emit_trigger".to_string(),
            display_name: "Emit Trigger".to_string(),
            description: "Emits a test event".to_string(),
            supports_schedule: true,
            config_schema: vec![],
            outputs_schema: vec![],
        }
    }

    async fn run(
        &self,
        ctx: &TriggerContext,
        config: &JsonValue,
    ) -> Result<TriggerReport, TriggerError> {
        let seq = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        let payload = json!({
            "seq": seq,
            "subject": config.get("subject").and_then(JsonValue::as_str).unwrap_or("hello"),
            "body_text": config.get("body_text").and_then(JsonValue::as_str).unwrap_or("Total 19.50 EUR"),
        });
        let draft = ctx
            .create_job_for_workflow(Some(format!("evt-{seq}")), payload)
            .await?;
        let committed = draft.commit().await?;
        Ok(TriggerReport {
            jobs_enqueued: usize::from(committed.is_some()),
            events_skipped: usize::from(committed.is_none()),
        })
    }
}

/// Echoes resolved config directly as its step output (or fails permanently if `fail: true`).
struct EchoNode {
    type_id: &'static str,
    calls: Arc<AtomicUsize>,
}

impl EchoNode {
    fn new(type_id: &'static str) -> (Self, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (
            Self {
                type_id,
                calls: Arc::clone(&calls),
            },
            calls,
        )
    }
}

#[async_trait]
impl NodeHandler for EchoNode {
    fn descriptor(&self) -> NodeTypeDescriptor {
        NodeTypeDescriptor {
            type_id: self.type_id.to_string(),
            display_name: self.type_id.to_string(),
            description: "Echoes resolved config".to_string(),
            config_schema: vec![],
            outputs_schema: vec![],
        }
    }

    async fn execute(&self, _ctx: &NodeContext, config: &JsonValue) -> NodeOutcome {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if config.get("fail").and_then(JsonValue::as_bool) == Some(true) {
            return NodeOutcome::FailPermanent {
                reason: "configured to fail".to_string(),
            };
        }
        if config.get("complete").and_then(JsonValue::as_bool) == Some(true) {
            return NodeOutcome::Complete {
                summary: config.get("summary").cloned().unwrap_or_else(|| json!({})),
            };
        }
        NodeOutcome::ContinueWithOutput {
            output: config.clone(),
        }
    }
}

fn test_worker_config() -> WorkerConfig {
    WorkerConfig {
        max_concurrent_jobs: 2,
        poll_interval_secs: 1,
        default_max_attempts: 5,
        shutdown_timeout_secs: 5,
    }
}

fn sample_workflow(id: &str) -> WorkflowDefinition {
    WorkflowDefinition {
        id: id.to_string(),
        name: "Dynamic Pipeline".to_string(),
        enabled: true,
        version: 1,
        trigger: WorkflowTriggerDef {
            trigger_type: "emit_trigger".to_string(),
            schedule_secs: Some(60),
            config: json!({
                "subject": "EV Session #1",
                "body_text": "Total 19.50 EUR"
            }),
        },
        steps: vec![
            WorkflowStepDef {
                id: "extract".to_string(),
                node_type: "echo".to_string(),
                name: "Extract".to_string(),
                config: json!({
                    "subject": "{{ trigger.subject }}",
                    "seq": "{{ trigger.seq }}",
                    "amount": "19.50",
                    "currency": "EUR"
                }),
                retry_policy: None,
                when: None,
            },
            WorkflowStepDef {
                id: "optional_skip".to_string(),
                node_type: "skip_probe".to_string(),
                name: "Skipped Step".to_string(),
                config: json!({ "should_not_run": true }),
                retry_policy: None,
                when: Some("{{ steps.extract.currency }} == \"USD\"".to_string()),
            },
            WorkflowStepDef {
                id: "finish".to_string(),
                node_type: "echo".to_string(),
                name: "Finish".to_string(),
                config: json!({
                    "complete": true,
                    "summary": {
                        "message": "Run {{ steps.extract.seq }}: {{ steps.extract.subject }} -> {{ steps.extract.amount }} {{ steps.extract.currency }} ({{ steps.extract.note | default(\"ok\") }})",
                        "seq_num": "{{ steps.extract.seq }}",
                        "job_id": "{{ job.id }}"
                    }
                }),
                retry_policy: None,
                when: None,
            },
        ],
        created_at_ms: 1_000,
        updated_at_ms: 1_000,
    }
}

#[tokio::test]
async fn workflow_crud_and_version_bumping() {
    let store = SqliteStore::connect_in_memory().await.expect("sqlite");
    let wf = sample_workflow("wf_crud");

    let created = store.create_workflow(&wf).await.expect("create");
    assert_eq!(created.version, 1);

    let dup = store.create_workflow(&wf).await.expect_err("duplicate");
    assert!(matches!(dup, StoreError::WorkflowAlreadyExists(_)));

    let loaded = store
        .get_workflow("wf_crud")
        .await
        .expect("get")
        .expect("exists");
    assert_eq!(loaded.name, "Dynamic Pipeline");
    assert_eq!(loaded.steps.len(), 3);

    let mut edited = loaded.clone();
    edited.name = "Renamed Pipeline".to_string();
    edited.enabled = false;
    edited.updated_at_ms = 2_000;
    let updated = store.update_workflow(&edited).await.expect("update");
    assert_eq!(updated.version, 2);
    assert_eq!(updated.name, "Renamed Pipeline");
    assert!(!updated.enabled);

    let all = store.list_workflows().await.expect("list");
    assert_eq!(all.len(), 1);

    assert!(store.delete_workflow("wf_crud").await.expect("delete"));
    assert!(
        !store
            .delete_workflow("wf_crud")
            .await
            .expect("delete again")
    );
}

#[tokio::test]
async fn executes_dynamic_workflow_with_templates_step_outputs_and_when_skip() {
    let temp = TempDir::new().expect("temp");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));

    let mut trigger_catalog = TriggerCatalog::new();
    trigger_catalog.register(Arc::new(EmitTrigger::new()));
    let trigger_catalog = Arc::new(trigger_catalog);

    let (echo_node, echo_calls) = EchoNode::new("echo");
    let (skip_probe, skip_calls) = EchoNode::new("skip_probe");
    let mut node_catalog = NodeCatalog::new();
    node_catalog.register(Arc::new(echo_node));
    node_catalog.register(Arc::new(skip_probe));
    let node_catalog = Arc::new(node_catalog);

    let wf = sample_workflow("ev_dynamic");
    store.create_workflow(&wf).await.expect("seed workflow");

    let engine = WorkflowEngine::new_dynamic(
        store.clone(),
        node_catalog,
        workspaces.clone(),
        test_worker_config(),
    );
    let scheduler = Arc::new(TriggerScheduler::new_dynamic(
        store.clone(),
        trigger_catalog,
        workspaces.clone(),
        engine.enqueue_notify(),
    ));

    let report = scheduler
        .run_workflow_now("ev_dynamic")
        .await
        .expect("run trigger");
    assert_eq!(report.jobs_enqueued, 1);

    // Step 0: extract
    assert!(engine.process_one_due_job().await.expect("step 0"));
    // Step 1: optional_skip (should be skipped without calling skip_probe!)
    assert!(engine.process_one_due_job().await.expect("step 1"));
    // Step 2: finish
    assert!(engine.process_one_due_job().await.expect("step 2"));
    // No more jobs
    assert!(!engine.process_one_due_job().await.expect("idle"));

    assert_eq!(echo_calls.load(Ordering::SeqCst), 2);
    assert_eq!(skip_calls.load(Ordering::SeqCst), 0);

    let history = store.list_history(10, 0).await.expect("history");
    assert_eq!(history.len(), 1);
    let entry = &history[0];
    assert_eq!(entry.workflow_id, "ev_dynamic");
    assert_eq!(entry.status, HistoryStatus::Completed);
    assert_eq!(
        entry.summary["message"],
        "Run 1: EV Session #1 -> 19.50 EUR (ok)"
    );
    // Standalone template preserved native integer type!
    assert_eq!(entry.summary["seq_num"], json!(1));
    assert_eq!(entry.summary["job_id"], entry.id.to_string());

    assert_eq!(entry.node_trace.len(), 3);
    assert_eq!(entry.node_trace[0].node_id, "extract");
    assert_eq!(entry.node_trace[0].outcome, "continue");
    assert_eq!(entry.node_trace[1].node_id, "optional_skip");
    assert_eq!(entry.node_trace[1].outcome, "skipped");
    assert_eq!(entry.node_trace[2].node_id, "finish");
    assert_eq!(entry.node_trace[2].outcome, "complete");

    // Verify trigger.json and steps/extract.json were written to the job workspace.
    let files = workspaces
        .handle(entry.id)
        .list_files()
        .await
        .expect("list files");
    assert_eq!(files, vec!["steps/extract.json", "trigger.json"]);
}

#[tokio::test]
async fn editing_workflow_in_db_fixes_dead_letter_job_on_retry_without_restart() {
    let temp = TempDir::new().expect("temp");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));

    let mut trigger_catalog = TriggerCatalog::new();
    trigger_catalog.register(Arc::new(EmitTrigger::new()));
    let mut node_catalog = NodeCatalog::new();
    let (echo_node, _) = EchoNode::new("echo");
    node_catalog.register(Arc::new(echo_node));

    let mut wf = sample_workflow("wf_fixable");
    wf.steps = vec![
        WorkflowStepDef {
            id: "extract".to_string(),
            node_type: "echo".to_string(),
            name: "Extract".to_string(),
            config: json!({ "amount": "42.00" }),
            retry_policy: None,
            when: None,
        },
        WorkflowStepDef {
            id: "notify".to_string(),
            node_type: "echo".to_string(),
            name: "Notify".to_string(),
            // Intentionally broken template path!
            config: json!({ "complete": true, "summary": { "val": "{{ steps.extract.typo }}" } }),
            retry_policy: None,
            when: None,
        },
    ];
    store.create_workflow(&wf).await.expect("create");

    let engine = WorkflowEngine::new_dynamic(
        store.clone(),
        Arc::new(node_catalog),
        workspaces.clone(),
        test_worker_config(),
    );
    let scheduler = TriggerScheduler::new_dynamic(
        store.clone(),
        Arc::new(trigger_catalog),
        workspaces.clone(),
        engine.enqueue_notify(),
    );

    scheduler.run_workflow_now("wf_fixable").await.expect("run");
    assert!(engine.process_one_due_job().await.expect("step 0"));
    assert!(engine.process_one_due_job().await.expect("step 1 fails"));

    let queued = store.list_queue_jobs().await.expect("queue");
    assert_eq!(queued.len(), 1);
    let job = &queued[0];
    assert_eq!(job.status, JobStatus::DeadLetter);
    assert!(
        job.last_error
            .as_deref()
            .unwrap_or("")
            .contains("unresolved template path")
    );
    // Workspace preserved for inspection!
    assert!(
        workspaces
            .handle(job.id)
            .exists("steps/extract.json")
            .await
            .unwrap()
    );

    // Fix the template in SQLite without restarting the engine.
    wf.steps[1].config =
        json!({ "complete": true, "summary": { "val": "{{ steps.extract.amount }}" } });
    wf.updated_at_ms = 5_000;
    store.update_workflow(&wf).await.expect("update workflow");

    assert!(
        store
            .retry_dead_letter_job(job.id, caviar_core::engine::now_epoch_ms())
            .await
            .expect("retry")
    );
    assert!(engine.process_one_due_job().await.expect("retry succeeds"));

    assert!(
        store
            .list_queue_jobs()
            .await
            .expect("empty queue")
            .is_empty()
    );
    let history = store.list_history(10, 0).await.expect("history");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].summary["val"], "42.00");
}

#[tokio::test]
async fn trigger_scheduler_syncs_live_with_db_workflow_mutations() {
    let temp = TempDir::new().expect("temp");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));

    let mut trigger_catalog = TriggerCatalog::new();
    trigger_catalog.register(Arc::new(EmitTrigger::new()));
    let scheduler = Arc::new(TriggerScheduler::new_dynamic(
        store.clone(),
        Arc::new(trigger_catalog),
        workspaces,
        Arc::new(tokio::sync::Notify::new()),
    ));

    let cancel = CancellationToken::new();
    scheduler
        .start_dynamic_schedules(cancel.clone())
        .await
        .expect("start schedules");
    assert_eq!(scheduler.active_dynamic_schedule_count(), 0);

    // Create an enabled scheduled workflow -> sync spawns 1 task.
    let mut wf = sample_workflow("wf_live");
    store.create_workflow(&wf).await.expect("create");
    scheduler.sync_from_store().await.expect("sync 1");
    assert_eq!(scheduler.active_dynamic_schedule_count(), 1);

    // Disable workflow -> sync cancels task.
    wf.enabled = false;
    store.update_workflow(&wf).await.expect("disable");
    scheduler.sync_from_store().await.expect("sync 2");
    assert_eq!(scheduler.active_dynamic_schedule_count(), 0);

    // Re-enable -> sync respawns task.
    wf.enabled = true;
    store.update_workflow(&wf).await.expect("enable");
    scheduler.sync_from_store().await.expect("sync 3");
    assert_eq!(scheduler.active_dynamic_schedule_count(), 1);

    // Delete -> sync removes task.
    store.delete_workflow("wf_live").await.expect("delete");
    scheduler.sync_from_store().await.expect("sync 4");
    assert_eq!(scheduler.active_dynamic_schedule_count(), 0);

    cancel.cancel();
}
