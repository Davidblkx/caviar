use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use axum::body::{Body, to_bytes};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{Method, Request, StatusCode};
use caviar_core::{
    Node, NodeContext, NodeOutcome, Trigger, TriggerContext, TriggerError, TriggerKind,
    TriggerReport, TriggerScheduler, WorkerConfig, Workflow, WorkflowEngine, WorkflowRegistry,
    WorkspaceManager,
};
use caviar_protocol::{
    AuthKind, AuthMeResponse, CreateTokenResponse, HistoryListResponse, HistoryStatus, JobStatus,
    QueueJobSummary, TriggerRunResponse, TriggerSummary, WorkspaceFileContentResponse,
    WorkspaceFilesResponse,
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
    );
    let enqueue_notify = engine.enqueue_notify();

    let mut scheduler = TriggerScheduler::new(
        store.clone(),
        registry,
        workspaces.clone(),
        enqueue_notify.clone(),
    );
    scheduler.register(Arc::new(MockApiTrigger {
        topic: "test_topic",
    }));

    let auth = Arc::new(AuthService::new(Some(password), false).expect("auth service"));
    let state = AppState {
        store,
        workspaces,
        scheduler: Arc::new(scheduler),
        enqueue_notify,
        auth,
        proton_sidecar: None,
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
