use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use axum::body::{Body, to_bytes};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{Method, Request, StatusCode};
use caviar_core::{
    Node, NodeCatalog, NodeContext, NodeOutcome, Trigger, TriggerCatalog, TriggerContext,
    TriggerError, TriggerHandler, TriggerKind, TriggerReport, TriggerScheduler, WorkerConfig,
    Workflow, WorkflowEngine, WorkflowRegistry, WorkspaceManager,
};
use caviar_nodes::{
    AiClient, AiClientConfig, BudgetCheckNode, CleanupNode, HumanInputNode,
    LedgerRecordDocumentNode, RegexExtractorHandler,
};
use caviar_protocol::{
    AuthKind, AuthMeResponse, CatalogResponse, CreateTokenResponse, CsvImportResponse,
    Essentiality, FinanceAccount, FinanceLedgerEntry, FinanceMonthlySummary, HistoryListResponse,
    HistoryStatus, HumanInputSubmitResponse, JobStatus, LedgerEntryStatus, QueueJobSummary,
    TriggerRunResponse, TriggerSummary, TriggerTypeDescriptor, WorkflowDefinition,
    WorkflowRunResponse, WorkflowSummary, WorkspaceFileContentResponse, WorkspaceFilesResponse,
};
use caviar_server::{AppState, AuthService, SESSION_COOKIE_NAME, build_router};
use caviar_storage::SqliteStore;
use serde_json::json;
use tempfile::TempDir;
use tower::ServiceExt;

struct MockApiTrigger {
    topic: &'static str,
}

#[async_trait]
impl Trigger for MockApiTrigger {
    fn id(&self) -> &str {
        "mock_api_trigger"
    }

    fn kind(&self) -> TriggerKind {
        TriggerKind::ManualOnly
    }

    async fn run(&self, ctx: &TriggerContext) -> Result<TriggerReport, TriggerError> {
        let draft = ctx
            .create_job(self.topic, None, json!({"src": "api"}))
            .await?;
        draft
            .workspace()
            .write_json("payload.json", &json!({"amount": "15.50"}))
            .await?;
        draft.commit().await?;
        Ok(TriggerReport {
            jobs_enqueued: 1,
            events_skipped: 0,
        })
    }
}

struct FailThenPassNode {
    fail: Arc<AtomicBool>,
}

#[async_trait]
impl Node for FailThenPassNode {
    fn id(&self) -> &str {
        "fail_then_pass"
    }

    async fn execute(&self, ctx: &NodeContext) -> NodeOutcome {
        if self.fail.load(Ordering::SeqCst) {
            NodeOutcome::FailPermanent {
                reason: "simulated permanent parse error".to_string(),
            }
        } else {
            let _ = ctx.delete_workspace().await;
            NodeOutcome::Complete {
                summary: json!({"amount": "15.50"}),
            }
        }
    }
}

struct StaticDynamicTrigger;

#[async_trait]
impl TriggerHandler for StaticDynamicTrigger {
    fn descriptor(&self) -> TriggerTypeDescriptor {
        TriggerTypeDescriptor {
            type_id: "static_test".to_string(),
            display_name: "Static Test Trigger".to_string(),
            description: "Emits a static payload for API tests".to_string(),
            supports_schedule: true,
            config_schema: vec![],
            outputs_schema: vec![],
        }
    }

    async fn run(
        &self,
        ctx: &TriggerContext,
        config: &serde_json::Value,
    ) -> Result<TriggerReport, TriggerError> {
        let body_text = config
            .get("body_text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Total: 19,50 EUR");
        let draft = ctx
            .create_job_for_workflow(
                None,
                json!({
                    "subject": "API Dynamic Test",
                    "body_text": body_text,
                }),
            )
            .await?;
        draft.commit().await?;
        Ok(TriggerReport {
            jobs_enqueued: 1,
            events_skipped: 0,
        })
    }
}

async fn setup_test_app(
    password: &str,
    ui_dir: Option<std::path::PathBuf>,
) -> (TempDir, axum::Router, WorkflowEngine, Arc<AtomicBool>) {
    let temp = TempDir::new().expect("temp dir");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));
    let fail_flag = Arc::new(AtomicBool::new(true));

    let mut registry = WorkflowRegistry::new();
    registry
        .register(
            Workflow::new("test_wf", "test_topic").add_step(Arc::new(FailThenPassNode {
                fail: fail_flag.clone(),
            })),
        )
        .expect("register");
    let registry = Arc::new(registry);

    let documents_dir = temp.path().join("documents");
    let mut node_catalog = NodeCatalog::new();
    node_catalog.register(Arc::new(RegexExtractorHandler));
    node_catalog.register(Arc::new(HumanInputNode::new(None)));
    node_catalog.register(Arc::new(LedgerRecordDocumentNode::new(
        store.clone(),
        documents_dir.clone(),
    )));
    node_catalog.register(Arc::new(BudgetCheckNode::new(store.clone())));
    node_catalog.register(Arc::new(CleanupNode));
    let node_catalog = Arc::new(node_catalog);

    let mut trigger_catalog = TriggerCatalog::new();
    trigger_catalog.register(Arc::new(StaticDynamicTrigger));
    let trigger_catalog = Arc::new(trigger_catalog);

    let engine = WorkflowEngine::new(
        store.clone(),
        registry.clone(),
        workspaces.clone(),
        WorkerConfig {
            max_concurrent_jobs: 2,
            poll_interval_secs: 1,
            default_max_attempts: 3,
            shutdown_timeout_secs: 5,
        },
    )
    .with_node_catalog(node_catalog.clone());
    let enqueue_notify = engine.enqueue_notify();

    let mut scheduler = TriggerScheduler::new(
        store.clone(),
        registry,
        workspaces.clone(),
        enqueue_notify.clone(),
    )
    .with_trigger_catalog(trigger_catalog.clone());
    scheduler.register(Arc::new(MockApiTrigger {
        topic: "test_topic",
    }));

    let auth = Arc::new(AuthService::new(Some(password), false).expect("auth service"));
    let ai_client = AiClient::from_config(AiClientConfig::default()).expect("ai client");
    let state = AppState {
        store,
        workspaces,
        documents_dir,
        node_catalog,
        trigger_catalog,
        scheduler: Arc::new(scheduler),
        enqueue_notify,
        auth,
        proton_sidecar: None,
        ai_client,
        telegram_sender: None,
    };

    (temp, build_router(state, ui_dir), engine, fail_flag)
}

fn extract_cookie_pair(resp: &axum::http::Response<Body>) -> String {
    let raw = resp
        .headers()
        .get(SET_COOKIE)
        .expect("Set-Cookie header present")
        .to_str()
        .expect("valid header str");
    assert!(raw.contains("HttpOnly"));
    assert!(raw.contains("SameSite=Lax"));
    let pair = raw.split(';').next().expect("cookie pair");
    assert!(pair.starts_with(&format!("{SESSION_COOKIE_NAME}=")));
    pair.to_string()
}

async fn read_json<T: serde::de::DeserializeOwned>(resp: axum::http::Response<Body>) -> T {
    let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn full_auth_tokens_triggers_queue_and_history_flow() {
    let (_temp, app, engine, fail_flag) = setup_test_app("correct-horse-battery", None).await;

    // 1. Healthz is unauthenticated; /auth/me requires auth
    let health = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);

    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Wrong password -> 401
    let bad_login = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"password":"wrong"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_login.status(), StatusCode::UNAUTHORIZED);

    // 3. Valid password -> 200 + session cookie
    let good_login = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"password":"correct-horse-battery"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(good_login.status(), StatusCode::OK);
    let session_cookie = extract_cookie_pair(&good_login);
    let me: AuthMeResponse = read_json(good_login).await;
    assert_eq!(me.auth_kind, AuthKind::Session);

    // 4. Create long-lived API token with browser session
    let create_tok = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/tokens")
                .header(COOKIE, &session_cookie)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"mobile-client"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_tok.status(), StatusCode::CREATED);
    let created: CreateTokenResponse = read_json(create_tok).await;
    assert!(created.plaintext_token.starts_with("cvr_"));
    let bearer = format!("Bearer {}", created.plaintext_token);

    // 5. Bearer token works on /auth/me & operational routes, but is forbidden from creating tokens
    let token_me = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(token_me.status(), StatusCode::OK);
    let token_me_body: AuthMeResponse = read_json(token_me).await;
    assert_eq!(token_me_body.auth_kind, AuthKind::ApiToken);

    let forbidden_create = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/tokens")
                .header(AUTHORIZATION, &bearer)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"nested"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(forbidden_create.status(), StatusCode::FORBIDDEN);

    // 6. List triggers & manually run trigger using Bearer token
    let triggers_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/triggers")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(triggers_resp.status(), StatusCode::OK);
    let triggers: Vec<TriggerSummary> = read_json(triggers_resp).await;
    assert_eq!(triggers.len(), 1);
    assert_eq!(triggers[0].id, "mock_api_trigger");

    let run_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/triggers/mock_api_trigger/run")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(run_resp.status(), StatusCode::OK);
    let run_body: TriggerRunResponse = read_json(run_resp).await;
    assert_eq!(run_body.jobs_enqueued, 1);

    // 7. Run engine once -> job fails permanently into dead_letter with workspace intact
    assert!(engine.process_one_due_job().await.unwrap());

    let queue_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(queue_resp.status(), StatusCode::OK);
    let queue: Vec<QueueJobSummary> = read_json(queue_resp).await;
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].status, JobStatus::DeadLetter);
    let job_id = queue[0].id;

    // 8. Inspect workspace files & read payload.json via API
    let files_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/queue/{job_id}/files"))
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(files_resp.status(), StatusCode::OK);
    let files: WorkspaceFilesResponse = read_json(files_resp).await;
    assert_eq!(files.files, vec!["payload.json"]);

    let preview_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/queue/{job_id}/files/payload.json"))
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(preview_resp.status(), StatusCode::OK);
    let preview: WorkspaceFileContentResponse = read_json(preview_resp).await;
    assert!(preview.content.contains("15.50"));
    assert!(!preview.truncated);

    // 9. Fix node & retry dead_letter job via API -> completes into history
    fail_flag.store(false, Ordering::SeqCst);
    let retry_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/queue/{job_id}/retry"))
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(retry_resp.status(), StatusCode::OK);

    assert!(engine.process_one_due_job().await.unwrap());

    let hist_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/history?topic=test_topic&status=completed")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(hist_resp.status(), StatusCode::OK);
    let history: HistoryListResponse = read_json(hist_resp).await;
    assert_eq!(history.items.len(), 1);
    assert_eq!(history.items[0].status, HistoryStatus::Completed);
    assert_eq!(history.items[0].summary["amount"], "15.50");

    // 10. Revoke API token via browser session -> Bearer token immediately rejected
    let revoke_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/tokens/{}", created.token.id))
                .header(COOKIE, &session_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoke_resp.status(), StatusCode::NO_CONTENT);

    let revoked_call = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoked_call.status(), StatusCode::UNAUTHORIZED);

    // 11. Logout invalidates browser session
    let logout_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/logout")
                .header(COOKIE, &session_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(logout_resp.status(), StatusCode::NO_CONTENT);

    let after_logout = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header(COOKIE, &session_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after_logout.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn serves_spa_fallback_and_json_404_for_unknown_api_routes() {
    let ui_temp = TempDir::new().expect("ui temp dir");
    std::fs::write(
        ui_temp.path().join("index.html"),
        "<!doctype html><title>Caviar UI</title>",
    )
    .unwrap();

    let (_temp, app, _, _) = setup_test_app("pw", Some(ui_temp.path().to_path_buf())).await;

    let root_resp = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(root_resp.status(), StatusCode::OK);
    let html = String::from_utf8(
        to_bytes(root_resp.into_body(), 64 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(html.contains("Caviar UI"));

    let missing_api = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/does-not-exist")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_api.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn dynamic_workflows_catalog_crud_validation_run_and_nested_files() {
    let (_temp, app, engine, _) = setup_test_app("dyn-secret", None).await;

    // Login & mint Bearer token (simulating an AI agent or dashboard client).
    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"password": "dyn-secret"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let cookie = extract_cookie_pair(&login_resp);

    let token_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/tokens")
                .header(COOKIE, &cookie)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"name": "agent"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let token: CreateTokenResponse = read_json(token_resp).await;
    let bearer = format!("Bearer {}", token.plaintext_token);

    // 1. Inspect /api/v1/catalog
    let catalog_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/catalog")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(catalog_resp.status(), StatusCode::OK);
    let catalog: CatalogResponse = read_json(catalog_resp).await;
    assert!(
        catalog
            .trigger_types
            .iter()
            .any(|t| t.type_id == "static_test")
    );
    assert!(
        catalog
            .node_types
            .iter()
            .any(|n| n.type_id == "regex_extractor")
    );

    // 2. Reject invalid workflow with forward step reference (400 Bad Request)
    let bad_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/workflows")
                .header(AUTHORIZATION, &bearer)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "bad_wf",
                        "name": "Bad",
                        "enabled": true,
                        "trigger": { "trigger_type": "static_test", "config": {} },
                        "steps": [
                            {
                                "id": "first",
                                "node_type": "regex_extractor",
                                "config": { "input_text": "{{ steps.second.val }}", "fields": { "a": "a" } }
                            },
                            {
                                "id": "second",
                                "node_type": "cleanup",
                                "config": {}
                            }
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_resp.status(), StatusCode::BAD_REQUEST);

    // 3. Create valid dynamic workflow (201 Created)
    let wf_body = json!({
        "id": "agent_ev_wf",
        "name": "Agent EV Flow",
        "enabled": true,
        "trigger": {
            "trigger_type": "static_test",
            "schedule_secs": 300,
            "config": { "body_text": "Total: 27,80 EUR" }
        },
        "steps": [
            {
                "id": "extract",
                "node_type": "regex_extractor",
                "name": "Extract",
                "config": {
                    "input_text": "{{ trigger.body_text }}",
                    "fields": {
                        "amount": {
                            "regex": "(?i)total[^\\d]*(\\d+[.,]\\d{2})",
                            "required": true,
                            "normalize_decimal": true
                        }
                    }
                }
            },
            {
                "id": "cleanup",
                "node_type": "cleanup",
                "name": "Cleanup",
                "config": {
                    "summary": { "paid": "{{ steps.extract.amount }}" }
                }
            }
        ]
    });

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/workflows")
                .header(AUTHORIZATION, &bearer)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(wf_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let created: WorkflowDefinition = read_json(create_resp).await;
    assert_eq!(created.id, "agent_ev_wf");
    assert_eq!(created.version, 1);

    // Duplicate ID returns 409 Conflict
    let dup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/workflows")
                .header(AUTHORIZATION, &bearer)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(wf_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dup_resp.status(), StatusCode::CONFLICT);

    // 4. List & Update workflow (bumps version to 2)
    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/workflows")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let summaries: Vec<WorkflowSummary> = read_json(list_resp).await;
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].workflow.id, "agent_ev_wf");

    let mut updated_body = wf_body.clone();
    updated_body["name"] = json!("Agent EV Flow v2");
    let put_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/workflows/agent_ev_wf")
                .header(AUTHORIZATION, &bearer)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(updated_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_resp.status(), StatusCode::OK);
    let updated: WorkflowDefinition = read_json(put_resp).await;
    assert_eq!(updated.version, 2);
    assert_eq!(updated.name, "Agent EV Flow v2");

    // 5. Run workflow trigger, execute step 0 only, and inspect nested steps/extract.json via API!
    let run_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/workflows/agent_ev_wf/run")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(run_resp.status(), StatusCode::OK);
    let run_out: WorkflowRunResponse = read_json(run_resp).await;
    assert_eq!(run_out.jobs_enqueued, 1);

    assert!(engine.process_one_due_job().await.expect("step 0"));

    let queue_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let queue: Vec<QueueJobSummary> = read_json(queue_resp).await;
    assert_eq!(queue.len(), 1);
    let job_id = queue[0].id;

    let files_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/queue/{job_id}/files"))
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let files: WorkspaceFilesResponse = read_json(files_resp).await;
    assert_eq!(files.files, vec!["steps/extract.json", "trigger.json"]);

    let nested_file_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/queue/{job_id}/files/steps/extract.json"))
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(nested_file_resp.status(), StatusCode::OK);
    let content: WorkspaceFileContentResponse = read_json(nested_file_resp).await;
    assert!(content.content.contains("27.80"));

    // Finish step 1 (cleanup) and verify history
    assert!(engine.process_one_due_job().await.expect("step 1"));

    // 6. Delete workflow
    let del_resp = app
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri("/api/v1/workflows/agent_ev_wf")
                .header(AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn human_input_pause_and_multipart_submit_resumes_workflow() {
    let (_temp, app, engine, _) = setup_test_app("hitl-secret", None).await;

    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"password": "hitl-secret"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let cookie = extract_cookie_pair(&login_resp);

    // Create workflow: human_input -> cleanup
    let wf_body = json!({
        "id": "portal_invoice",
        "name": "Portal Invoice Upload",
        "enabled": true,
        "trigger": {
            "trigger_type": "static_test",
            "config": { "body_text": "Download invoice at https://portal.example/bill/42" }
        },
        "steps": [
            {
                "id": "upload",
                "node_type": "human_input",
                "name": "Upload Invoice PDF",
                "config": {
                    "title": "Upload PDF for {{ trigger.subject }}",
                    "message": "Please download and upload the PDF.",
                    "links": [{ "label": "Portal", "url": "https://portal.example/bill/42" }],
                    "accept_file": true,
                    "accepted_extensions": [".pdf"],
                    "fields": [{ "key": "notes", "label": "Notes", "required": false }],
                    "notify_telegram": false
                }
            },
            {
                "id": "cleanup",
                "node_type": "cleanup",
                "name": "Cleanup",
                "config": {
                    "summary": {
                        "uploaded": "{{ steps.upload.files.0 }}",
                        "notes": "{{ steps.upload.fields.notes }}"
                    }
                }
            }
        ]
    });

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/workflows")
                .header(COOKIE, &cookie)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(wf_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);

    let run_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/workflows/portal_invoice/run")
                .header(COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(run_resp.status(), StatusCode::OK);

    // Step 0 pauses in waiting_input
    assert!(engine.process_one_due_job().await.unwrap());
    // Worker must NOT re-acquire a waiting_input job
    assert!(!engine.process_one_due_job().await.unwrap());

    let queue_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue")
                .header(COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let queue: Vec<QueueJobSummary> = read_json(queue_resp).await;
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].status, JobStatus::WaitingInput);
    let req = queue[0]
        .input_request
        .as_ref()
        .expect("input_request populated");
    assert_eq!(req.title, "Upload PDF for API Dynamic Test");
    assert_eq!(req.links.len(), 1);
    assert!(req.accept_file);

    let job_id = queue[0].id;
    let boundary = "CAVIAR_TEST_BOUNDARY";
    let multipart_body = format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"file\"; filename=\"edp_bill.pdf\"\r\n\
         Content-Type: application/pdf\r\n\
         \r\n\
         %PDF-1.4 sample\r\n\
         --{boundary}\r\n\
         Content-Disposition: form-data; name=\"notes\"\r\n\
         \r\n\
         December electricity\r\n\
         --{boundary}--\r\n"
    );

    let submit_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/queue/{job_id}/submit"))
                .header(COOKIE, &cookie)
                .header(
                    CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(multipart_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(submit_resp.status(), StatusCode::OK);
    let submitted: HumanInputSubmitResponse = read_json(submit_resp).await;
    assert!(!submitted.completed);
    assert_eq!(submitted.files, vec!["edp_bill.pdf"]);

    // Verify uploaded file is in workspace before cleanup runs
    let files_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/queue/{job_id}/files"))
                .header(COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let files: WorkspaceFilesResponse = read_json(files_resp).await;
    assert!(files.files.contains(&"edp_bill.pdf".to_string()));
    assert!(files.files.contains(&"steps/upload.json".to_string()));

    // Step 1 (cleanup) runs and completes job with submitted values
    assert!(engine.process_one_due_job().await.unwrap());

    let hist_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/history")
                .header(COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let hist: HistoryListResponse = read_json(hist_resp).await;
    assert_eq!(hist.items.len(), 1);
    assert_eq!(hist.items[0].status, HistoryStatus::Completed);
    assert_eq!(hist.items[0].summary["uploaded"], "edp_bill.pdf");
    assert_eq!(hist.items[0].summary["notes"], "December electricity");
}

#[tokio::test]
async fn finance_accounts_csv_import_rules_budget_and_workflow_nodes_flow() {
    let (_temp, app, engine, _) = setup_test_app("fin-secret", None).await;

    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"password": "fin-secret"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let cookie = extract_cookie_pair(&login_resp);

    // 1. Create bank account with saved CSV profile
    let acct_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/finance/accounts")
                .header(COOKIE, &cookie)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "activo",
                        "name": "ActivoBank",
                        "account_type": "checking",
                        "institution": "ActivoBank",
                        "csv_profile": {
                            "delimiter": ";",
                            "has_header": true,
                            "skip_rows": 0,
                            "date_column": 0,
                            "date_format": "%d-%m-%Y",
                            "description_column": 1,
                            "amount_column": 2,
                            "decimal_separator": ",",
                            "thousands_separator": "."
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(acct_resp.status(), StatusCode::CREATED);
    let acct: FinanceAccount = read_json(acct_resp).await;
    assert_eq!(acct.id, "activo");

    // 2. Create monthly non-essential budget of 50.00 EUR
    let budget_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/finance/budgets")
                .header(COOKIE, &cookie)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "non_ess_cap",
                        "name": "Non-Essentials Cap",
                        "scope_type": "essentiality",
                        "scope_value": "non_essential",
                        "monthly_limit_cents": 5000,
                        "warn_threshold_pct": 80,
                        "alert_threshold_pct": 100
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(budget_resp.status(), StatusCode::OK);

    // 3. Create workflow that records a provisional invoice + checks budget
    let wf_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/workflows")
                .header(COOKIE, &cookie)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "record_inv_wf",
                        "name": "Record Invoice WF",
                        "enabled": true,
                        "trigger": { "trigger_type": "static_test", "config": {} },
                        "steps": [
                            {
                                "id": "record",
                                "node_type": "ledger_record_document",
                                "config": {
                                    "vendor": "Steam Games",
                                    "invoice_date": "2026-12-05",
                                    "amount_eur": "45.00",
                                    "external_id": "steam-order-1",
                                    "create_provisional": true,
                                    "category_id": "entertainment",
                                    "essentiality": "non_essential"
                                }
                            },
                            {
                                "id": "budget",
                                "node_type": "budget_check",
                                "config": { "year_month": "{{ steps.record.year_month }}" }
                            },
                            {
                                "id": "cleanup",
                                "node_type": "cleanup",
                                "config": {
                                    "summary": {
                                        "has_alerts": "{{ steps.budget.has_alerts }}",
                                        "non_essential_eur": "{{ steps.budget.non_essential_eur }}"
                                    }
                                }
                            }
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wf_resp.status(), StatusCode::CREATED);

    let run_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/workflows/record_inv_wf/run")
                .header(COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(run_resp.status(), StatusCode::OK);

    // Run record -> budget -> cleanup (45/50 EUR = 90% -> triggers 80% warning alert!)
    for _ in 0..3 {
        assert!(engine.process_one_due_job().await.unwrap());
    }

    let hist_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/history")
                .header(COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let hist: HistoryListResponse = read_json(hist_resp).await;
    assert_eq!(hist.items[0].summary["has_alerts"], json!(true));
    assert_eq!(hist.items[0].summary["non_essential_eur"], "45.00 EUR");

    // 4. Upload bank CSV reconciling Steam Games (-45.00) + adding Dining (-12.00 -> crosses 100%!)
    let boundary = "FIN_CSV_BOUNDARY";
    let csv_body = format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"account_id\"\r\n\
         \r\n\
         activo\r\n\
         --{boundary}\r\n\
         Content-Disposition: form-data; name=\"classify_with_ai\"\r\n\
         \r\n\
         false\r\n\
         --{boundary}\r\n\
         Content-Disposition: form-data; name=\"file\"; filename=\"activo_dec.csv\"\r\n\
         Content-Type: text/csv\r\n\
         \r\n\
         Data;Descricao;Valor\n\
         07-12-2026;STEAM GAMES EUROPE;-45,00\n\
         08-12-2026;BURGER HOUSE;-12,00\r\n\
         --{boundary}--\r\n"
    );

    let import_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/finance/imports/csv")
                .header(COOKIE, &cookie)
                .header(
                    CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(csv_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(import_resp.status(), StatusCode::OK);
    let imported: CsvImportResponse = read_json(import_resp).await;
    assert_eq!(imported.import_summary.imported_count, 2);
    assert_eq!(imported.reconciled_count, 1);
    assert_eq!(imported.alerts.len(), 1);
    assert_eq!(imported.alerts[0].threshold_pct, 100);

    // 5. Verify monthly summary shows 57.00 EUR non-essential (no double-count of 45.00!)
    let summary_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/finance/summary?month=2026-12")
                .header(COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let summary: FinanceMonthlySummary = read_json(summary_resp).await;
    assert_eq!(summary.non_essential_cents, 5700);
    assert_eq!(summary.total_expense_cents, 5700);

    // 6. List & patch entry
    let entries_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/finance/entries?month=2026-12")
                .header(COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let entries: Vec<FinanceLedgerEntry> = read_json(entries_resp).await;
    assert_eq!(entries.len(), 2);
    let steam = entries.iter().find(|e| e.amount_cents == -4500).unwrap();
    assert_eq!(steam.status, LedgerEntryStatus::Reconciled);

    let burger = entries.iter().find(|e| e.amount_cents == -1200).unwrap();
    let patch_resp = app
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/finance/entries/{}", burger.id))
                .header(COOKIE, &cookie)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "category_id": "dining_out",
                        "essentiality": "non_essential",
                        "needs_review": false
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(patch_resp.status(), StatusCode::OK);
    let patched: FinanceLedgerEntry = read_json(patch_resp).await;
    assert_eq!(patched.category_id.as_deref(), Some("dining_out"));
    assert_eq!(patched.essentiality, Essentiality::NonEssential);
}
