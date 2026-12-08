mod common;

use axum::http::{Method, StatusCode, header};
use common::{TestApp, multipart};
use serde_json::{Value, json};

type Auth = (header::HeaderName, String);

async fn app() -> (TestApp, Auth) {
    let registry =
        caviar_nodes::build_default_registry(caviar_server::http_client().unwrap()).unwrap();
    let app = TestApp::with_registry(registry).await;
    let auth = app.login().await;
    (app, auth)
}

async fn call(
    app: &TestApp,
    auth: &Auth,
    method: Method,
    uri: &str,
    body: Option<Value>,
    expected: StatusCode,
) -> Value {
    let res = app
        .send(method.clone(), uri, Some(auth.clone()), body)
        .await;
    assert_eq!(
        res.status,
        expected,
        "{method} {uri}: {}",
        String::from_utf8_lossy(&res.body)
    );
    if res.body.is_empty() {
        Value::Null
    } else {
        res.json()
    }
}

#[tokio::test]
async fn debug_api_full_lifecycle_hotswap_preview_and_zero_history() {
    let (app, auth) = app().await;

    // Create an INACTIVE workflow (debugging must work even on inactive drafts).
    let wf = call(
        &app,
        &auth,
        Method::POST,
        "/api/v1/workflows",
        Some(json!({
            "name": "Debug Target",
            "status": "inactive",
            "definition": {
                "entry_node_id": "start",
                "nodes": {
                    "start": { "id": "start", "node_key": "start", "input": {}, "branches": {} }
                }
            }
        })),
        StatusCode::CREATED,
    )
    .await;
    let wf_id = wf["id"].as_str().unwrap();

    // Start debug with an unsaved draft adding node `t1` and a breakpoint on `t1`.
    let draft_v1 = json!({
        "entry_node_id": "start",
        "nodes": {
            "start": { "id": "start", "node_key": "start", "input": {}, "branches": { "ok": "t1" } },
            "t1": {
                "id": "t1",
                "node_key": "transform",
                "input": { "fields": { "greeting": "Hello {{$name}}" } },
                "branches": {}
            }
        }
    });
    let started = call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/workflows/{wf_id}/debug"),
        Some(json!({
            "input": { "name": "Alice" },
            "definition": draft_v1,
            "breakpoints": ["t1"],
            "bypass_dedup": true,
            "suppress_events": true
        })),
        StatusCode::ACCEPTED,
    )
    .await;
    let job_id = started["id"].as_str().unwrap();
    assert_eq!(started["status"], "ready");

    app.state.engine.run_until_idle().await.unwrap();

    let paused = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/debug/jobs/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(paused["status"], "debug_paused");
    assert_eq!(paused["paused_node_id"], "t1");
    assert_eq!(paused["paused_branch"], "ok");
    assert_eq!(paused["finished"], true);
    assert_eq!(paused["results"]["t1"]["value"]["greeting"], "Hello Alice");

    // Operational queue and history stay completely clean.
    let jobs = call(
        &app,
        &auth,
        Method::GET,
        "/api/v1/jobs",
        None,
        StatusCode::OK,
    )
    .await;
    assert!(jobs["jobs"].as_array().unwrap().is_empty());
    let history = call(
        &app,
        &auth,
        Method::GET,
        "/api/v1/history",
        None,
        StatusCode::OK,
    )
    .await;
    assert!(history.as_array().unwrap().is_empty());

    // Hot-swap a new downstream node `t2` and preview its resolved input first.
    let draft_v2 = json!({
        "entry_node_id": "start",
        "nodes": {
            "start": { "id": "start", "node_key": "start", "input": {}, "branches": { "ok": "t1" } },
            "t1": {
                "id": "t1",
                "node_key": "transform",
                "input": { "fields": { "greeting": "Hello {{$name}}" } },
                "branches": { "ok": "t2" }
            },
            "t2": {
                "id": "t2",
                "node_key": "transform",
                "input": { "fields": { "shout": "{{t1.greeting}}!" } },
                "branches": {}
            }
        }
    });
    let preview = call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/debug/jobs/{job_id}/preview"),
        Some(json!({ "definition": draft_v2 })),
        StatusCode::OK,
    )
    .await;
    assert_eq!(preview["node_id"], "t2");
    assert_eq!(preview["branch"], "ok");
    assert_eq!(preview["resolved_input"]["fields"]["shout"], "Hello Alice!");

    // Step forward using `draft_v2` -> runs only `t2`.
    call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/debug/jobs/{job_id}/advance"),
        Some(json!({
            "action": "step",
            "definition": draft_v2
        })),
        StatusCode::ACCEPTED,
    )
    .await;
    app.state.engine.run_until_idle().await.unwrap();

    let after_step = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/debug/jobs/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(after_step["paused_node_id"], "t2");
    assert_eq!(
        after_step["results"]["t2"]["value"]["shout"],
        "Hello Alice!"
    );

    // Re-run `t2` with an edited template.
    let mut draft_v3 = draft_v2.clone();
    draft_v3["nodes"]["t2"]["input"]["fields"]["shout"] = json!("HI {{t1.greeting}}!!!");
    call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/debug/jobs/{job_id}/advance"),
        Some(json!({
            "action": "rerun_current",
            "definition": draft_v3
        })),
        StatusCode::ACCEPTED,
    )
    .await;
    app.state.engine.run_until_idle().await.unwrap();

    let after_rerun = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/debug/jobs/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        after_rerun["results"]["t2"]["value"]["shout"],
        "HI Hello Alice!!!"
    );

    // Stop debug session: 204, gone, and zero history rows.
    call(
        &app,
        &auth,
        Method::DELETE,
        &format!("/api/v1/debug/jobs/{job_id}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/debug/jobs/{job_id}"),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    let history = call(
        &app,
        &auth,
        Method::GET,
        "/api/v1/history",
        None,
        StatusCode::OK,
    )
    .await;
    assert!(history.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn debug_api_supports_multipart_uploads() {
    let (app, auth) = app().await;
    let wf = call(
        &app,
        &auth,
        Method::POST,
        "/api/v1/workflows",
        Some(json!({
            "name": "Upload Debug",
            "status": "active",
            "definition": {
                "entry_node_id": "start",
                "nodes": {
                    "start": { "id": "start", "node_key": "start", "input": {}, "branches": {} }
                }
            }
        })),
        StatusCode::CREATED,
    )
    .await;
    let wf_id = wf["id"].as_str().unwrap();

    let options = json!({
        "input": { "note": "csv test" },
        "step_mode": true
    })
    .to_string();
    let (ct, body) = multipart(&[
        ("options", None, options.as_bytes()),
        ("files", Some("statement.csv"), b"a,b\n1,2\n"),
    ]);
    let res = app
        .send_raw(
            Method::POST,
            &format!("/api/v1/workflows/{wf_id}/debug"),
            Some(auth.clone()),
            &ct,
            body,
        )
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED);
    let dto = res.json();
    let job_id = dto["id"].as_str().unwrap();
    assert_eq!(dto["workspace_files"].as_array().unwrap().len(), 1);
    assert_eq!(
        dto["workspace_files"][0]["rel_path"],
        "uploads/statement.csv"
    );

    app.state.engine.run_until_idle().await.unwrap();
    let paused = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/debug/jobs/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(paused["status"], "debug_paused");
    assert_eq!(paused["results"]["start"]["value"]["note"], "csv test");
    assert_eq!(
        paused["results"]["start"]["value"]["files"][0]["rel_path"],
        "uploads/statement.csv"
    );
}
