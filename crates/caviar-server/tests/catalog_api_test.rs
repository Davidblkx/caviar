mod common;

use axum::http::{Method, StatusCode};
use caviar_core::workflow::{WorkflowDefinition, WorkflowRecord};
use caviar_protocol::workflows::WorkflowStatus;
use caviar_storage::workflows::WorkflowRepo;
use common::TestApp;
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn node_catalog_lists_registered_nodes() {
    let app = TestApp::new().await;
    let reader = app.api_token("read_only").await;

    let res = app.get("/api/v1/nodes/catalog", Some(reader)).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json(),
        json!([{
            "key": "echo",
            "name": "Echo",
            "category": "flow",
            "description": "Returns its input",
            "inputs": [{
                "name": "value", "value_type": "any", "description": "Anything",
                "required": false, "default": 1
            }],
            "branches": [{ "key": "ok", "label": "OK", "description": "Always", "output": [] }],
            "default_retry_policy": {
                "max_attempts": 0, "base_delay_secs": 0, "backoff_multiplier": 1.0, "max_delay_secs": 0
            }
        }])
    );

    assert_eq!(
        app.get("/api/v1/nodes/catalog", None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn event_catalog_includes_builtin_and_custom_events() {
    let app = TestApp::new().await;
    let definition: WorkflowDefinition = serde_json::from_value(json!({
        "nodes": {
            "emit": {
                "id": "emit",
                "node_key": "emit_event",
                "input": { "events": ["custom.email_received", "finance.invoice.created"], "data": {} }
            }
        }
    }))
    .unwrap();
    let now = caviar_storage::time::now();
    let record = WorkflowRecord {
        id: Uuid::now_v7(),
        name: "Mail triage".into(),
        description: String::new(),
        status: WorkflowStatus::Inactive,
        validation_errors: vec![],
        cron: None,
        subscribed_events: vec!["custom.webhook".into()],
        input_type_id: None,
        definition,
        created_at: now,
        updated_at: now,
    };
    WorkflowRepo::new(app.state.db.clone())
        .create(&record.to_row().unwrap())
        .await
        .unwrap();

    let session = app.login().await;
    let res = app
        .send(Method::GET, "/api/v1/events/catalog", Some(session), None)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let body = res.json();
    let entries = body.as_array().unwrap();
    let names: Vec<&str> = entries
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"system.job.failed"));
    assert!(names.contains(&"packages.package.delivered"));
    let custom: Vec<&str> = entries
        .iter()
        .filter(|e| e["category"] == "custom")
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(custom, ["custom.email_received", "custom.webhook"]);

    let waiting = entries
        .iter()
        .find(|e| e["name"] == "system.job.waiting_user")
        .unwrap();
    let fields: Vec<&str> = waiting["payload_fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        [
            "job_id",
            "workflow_id",
            "workflow_name",
            "node_id",
            "title",
            "message"
        ]
    );
}
