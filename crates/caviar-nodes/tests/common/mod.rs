//! Engine harness for node tests: in-memory SQLite, a temp data folder and the built-in
//! nodes.
#![allow(dead_code)]

use std::sync::Arc;

use caviar_core::config::{ConfigStore, core_config_schema};
use caviar_core::engine::{Engine, EngineDeps};
use caviar_core::events::EventCatalog;
use caviar_core::files::StoredFileService;
use caviar_core::node::{NodeRegistry, NodeServices};
use caviar_core::sse::SseHub;
use caviar_core::workflow::{NodeUiPosition, WorkflowDefinition, WorkflowNode, WorkflowRecord};
use caviar_core::workspace::WorkspaceManager;
use caviar_protocol::jobs::JobStatus;
use caviar_protocol::workflows::WorkflowStatus;
use caviar_storage::SqlitePool;
use caviar_storage::jobs::{HistoryFilter, HistoryRecord, JobRecord, JobRepo};
use caviar_storage::workflows::WorkflowRepo;
use rr_value::RRValue;
use serde_json::Value;
use tempfile::TempDir;
use uuid::Uuid;

pub struct Harness {
    pub dir: TempDir,
    pub db: SqlitePool,
    pub engine: Arc<Engine>,
    pub workflows: WorkflowRepo,
    pub jobs: JobRepo,
    pub config: Arc<ConfigStore>,
    pub workspaces: Arc<WorkspaceManager>,
    pub services: Arc<NodeServices>,
}

pub fn rr(value: Value) -> RRValue {
    serde_json::from_value(value).unwrap()
}

pub fn js(value: &RRValue) -> Value {
    serde_json::to_value(value).unwrap()
}

pub fn node(id: &str, key: &str, input: Value, branches: &[(&str, &str)]) -> WorkflowNode {
    WorkflowNode {
        id: id.into(),
        label: id.into(),
        node_key: key.into(),
        input: rr(input),
        branches: branches
            .iter()
            .map(|(b, t)| (b.to_string(), t.to_string()))
            .collect(),
        retry_override: None,
        ui: NodeUiPosition::default(),
        output_type_id: None,
    }
}

impl Harness {
    pub async fn new(register: impl FnOnce(&mut NodeRegistry)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = caviar_storage::connect_in_memory().await.unwrap();
        let config = Arc::new(ConfigStore::load_or_init(dir.path(), core_config_schema()).unwrap());
        let workspaces = Arc::new(WorkspaceManager::new(dir.path()));
        let services = Arc::new(NodeServices {
            db: db.clone(),
            files: Arc::new(StoredFileService::new(dir.path(), db.clone())),
            workspaces: workspaces.clone(),
        });
        let mut registry = NodeRegistry::new();
        register(&mut registry);
        let engine = Arc::new(Engine::new(EngineDeps {
            db: db.clone(),
            config: config.clone(),
            registry: Arc::new(registry),
            events: Arc::new(EventCatalog::new()),
            services: services.clone(),
            sse: SseHub::new(),
        }));
        Self {
            dir,
            workflows: WorkflowRepo::new(db.clone()),
            jobs: JobRepo::new(db.clone()),
            db,
            engine,
            config,
            workspaces,
            services,
        }
    }

    pub async fn workflow(&self, name: &str, events: &[&str], nodes: Vec<WorkflowNode>) -> Uuid {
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
            definition: WorkflowDefinition {
                entry_node_id: None,
                nodes: nodes.into_iter().map(|n| (n.id.clone(), n)).collect(),
            },
            created_at: now,
            updated_at: now,
        };
        self.workflows
            .create(&record.to_row().unwrap())
            .await
            .unwrap();
        record.id
    }

    /// Starts a manual job and runs until nothing is runnable.
    pub async fn run(&self, workflow_id: Uuid, input: Value) -> Uuid {
        let job = self
            .engine
            .trigger_manual(workflow_id, &rr(input))
            .await
            .unwrap()
            .id;
        self.engine.run_until_idle().await.unwrap();
        job
    }

    pub async fn resume(&self, job: Uuid, payload: Value) {
        self.engine.resume(job, &rr(payload)).await.unwrap();
        self.engine.run_until_idle().await.unwrap();
    }

    pub async fn live(&self, job: Uuid) -> JobRecord {
        self.jobs
            .get(job)
            .await
            .unwrap()
            .expect("job is still live")
    }

    pub async fn status(&self, job: Uuid) -> JobStatus {
        self.live(job).await.status
    }

    /// The prompt of a job waiting for a person.
    pub async fn prompt(&self, job: Uuid) -> Value {
        let live = self.live(job).await;
        assert_eq!(live.status, JobStatus::WaitingUser, "{:?}", live.last_error);
        serde_json::from_str(&live.waiting_prompt_json.unwrap()).unwrap()
    }

    pub async fn history(&self, job: Uuid) -> HistoryRecord {
        if let Some(live) = self.jobs.get(job).await.unwrap() {
            panic!("job still {}: {:?}", live.status, live.last_error);
        }
        self.jobs
            .get_history(job)
            .await
            .unwrap()
            .expect("job archived")
    }

    pub async fn output(&self, job: Uuid) -> Value {
        serde_json::from_str(&self.history(job).await.output_json).unwrap()
    }

    /// Branch taken by `node_id` in a finished job's trace.
    pub async fn branch(&self, job: Uuid, node_id: &str) -> String {
        let trace: Vec<Value> = serde_json::from_str(&self.history(job).await.trace_json).unwrap();
        trace
            .iter()
            .rev()
            .find(|t| t["node_id"] == node_id)
            .and_then(|t| t["branch"].as_str())
            .unwrap_or_default()
            .to_owned()
    }

    pub async fn history_of(&self, workflow_id: Uuid) -> Vec<HistoryRecord> {
        self.jobs
            .list_history(&HistoryFilter {
                workflow_id: Some(workflow_id),
                ..Default::default()
            })
            .await
            .unwrap()
    }
}

/// HTTP client for node tests (installs the ring rustls provider like the server does).
#[allow(deprecated)]
pub fn http() -> reqwest::Client {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::new()
}

impl Harness {
    /// Merges `values` into the live configuration.
    pub async fn set_config(&self, values: Value) {
        self.config.update(rr(values)).await.unwrap();
    }
}

impl Harness {
    /// Output of `node_id` in a job that is still live (e.g. paused at a hold node, so its
    /// workspace is kept).
    pub async fn live_result(&self, job: Uuid, node_id: &str) -> Value {
        let results: Value = serde_json::from_str(&self.live(job).await.results_json).unwrap();
        results[node_id]["value"].clone()
    }
}

/// A node that pauses the job, keeping its workspace for inspection.
pub fn hold(id: &str) -> WorkflowNode {
    node(
        id,
        "await_validation",
        serde_json::json!({ "title": "hold", "message": "hold" }),
        &[],
    )
}
