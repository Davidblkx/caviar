mod common;

use axum::http::{Method, StatusCode};
use caviar_core::workflow::{WorkflowDefinition, WorkflowRecord};
use caviar_protocol::workflows::WorkflowStatus;
use caviar_storage::jobs::JobFilter;
use caviar_storage::workflows::WorkflowRepo;
use common::TestApp;
use serde_json::{Value, json};
use uuid::Uuid;

async fn subscribe(app: &TestApp, event: &str) -> Uuid {
    let now = caviar_storage::time::now();
    let definition: WorkflowDefinition =
        serde_json::from_value(json!({ "nodes": { "e": { "id": "e", "node_key": "echo" } } }))
            .unwrap();
    let record = WorkflowRecord {
        id: Uuid::now_v7(),
        name: format!("on {event}"),
        description: String::new(),
        status: WorkflowStatus::Active,
        validation_errors: vec![],
        cron: None,
        subscribed_events: vec![event.into()],
        input_type_id: None,
        folder_id: None,
        definition,
        created_at: now,
        updated_at: now,
    };
    WorkflowRepo::new(app.state.db.clone())
        .create(&record.to_row().unwrap())
        .await
        .unwrap();
    record.id
}

async fn ok(
    app: &TestApp,
    auth: &(axum::http::HeaderName, String),
    method: Method,
    uri: &str,
    body: Option<Value>,
    expected: StatusCode,
) -> Value {
    let res = app
        .send(method.clone(), uri, Some(auth.clone()), body)
        .await;
    assert_eq!(res.status, expected, "{method} {uri}");
    if res.status == StatusCode::NO_CONTENT {
        Value::Null
    } else {
        res.json()
    }
}

#[tokio::test]
async fn create_linked_package_and_list_active() {
    let app = TestApp::new().await;
    let auth = app.login().await;
    let user = ok(
        &app,
        &auth,
        Method::POST,
        "/api/v1/finance/users",
        Some(json!({ "name": "Ana" })),
        StatusCode::CREATED,
    )
    .await;
    let invoice = ok(
        &app,
        &auth,
        Method::POST,
        "/api/v1/finance/invoices",
        Some(json!({ "provider": "Synthetic Shop", "amount_cents": 4999,
                     "invoice_date": "2099-01-01", "due_date": "2099-01-01" })),
        StatusCode::CREATED,
    )
    .await;

    let pkg = ok(
        &app,
        &auth,
        Method::POST,
        "/api/v1/packages",
        Some(json!({
            "description": "Headphones", "provider": "CTT", "tracking_id": "RR123456789PT",
            "invoice_id": invoice["id"], "user_id": user["id"], "expected_delivery": "2099-01-05"
        })),
        StatusCode::CREATED,
    )
    .await;
    assert_eq!(pkg["status"], "ordered");
    assert_eq!(pkg["invoice_id"], invoice["id"]);
    assert_eq!(pkg["delivered_at"], Value::Null);
    ok(
        &app,
        &auth,
        Method::POST,
        "/api/v1/packages",
        Some(json!({ "description": "Old book", "provider": "DHL", "status": "cancelled" })),
        StatusCode::CREATED,
    )
    .await;

    // Tracking links must be web addresses: they are rendered as links.
    ok(
        &app,
        &auth,
        Method::POST,
        "/api/v1/packages",
        Some(json!({ "description": "Lamp", "provider": "CTT", "url": "javascript:alert(1)" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;

    // Search spans description, provider and tracking id; shared_only skips Ana's package.
    for (query, expected) in [
        ("search=headph", vec!["Headphones"]),
        ("search=rr1234", vec!["Headphones"]),
        ("search=dhl", vec!["Old book"]),
        ("shared_only=true", vec!["Old book"]),
    ] {
        let found = ok(
            &app,
            &auth,
            Method::GET,
            &format!("/api/v1/packages?{query}"),
            None,
            StatusCode::OK,
        )
        .await;
        let names: Vec<_> = found
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["description"].as_str().unwrap())
            .collect();
        assert_eq!(names, expected, "{query}");
    }

    let active = ok(
        &app,
        &auth,
        Method::GET,
        "/api/v1/packages?active_only=true",
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(active.as_array().unwrap().len(), 1);
    assert_eq!(active[0]["id"], pkg["id"]);
    let all = ok(
        &app,
        &auth,
        Method::GET,
        "/api/v1/packages",
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(all.as_array().unwrap().len(), 2);
    let by_tracking = ok(
        &app,
        &auth,
        Method::GET,
        "/api/v1/packages?tracking_id=RR123456789PT&provider=ctt",
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(by_tracking.as_array().unwrap().len(), 1);
    let by_invoice = format!(
        "/api/v1/packages?invoice_id={}",
        invoice["id"].as_str().unwrap()
    );
    assert_eq!(
        ok(&app, &auth, Method::GET, &by_invoice, None, StatusCode::OK)
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    ok(
        &app,
        &auth,
        Method::POST,
        "/api/v1/packages",
        Some(json!({ "description": " ", "provider": "x" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
}

#[tokio::test]
async fn delivery_sets_timestamp_and_emits_event() {
    let app = TestApp::new().await;
    let auth = app.login().await;
    let delivered_wf = subscribe(&app, "packages.package.delivered").await;
    let pkg = ok(
        &app,
        &auth,
        Method::POST,
        "/api/v1/packages",
        Some(json!({ "description": "Lamp", "provider": "UPS" })),
        StatusCode::CREATED,
    )
    .await;
    let id = pkg["id"].as_str().unwrap();

    let moving = ok(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/packages/{id}/status"),
        Some(json!({ "status": "in_transit" })),
        StatusCode::OK,
    )
    .await;
    assert_eq!(moving["delivered_at"], Value::Null);
    let delivered = ok(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/packages/{id}/status"),
        Some(json!({ "status": "delivered" })),
        StatusCode::OK,
    )
    .await;
    assert_eq!(delivered["status"], "delivered");
    assert!(delivered["delivered_at"].is_string());
    assert_eq!(delivered["description"], "Lamp", "other fields kept");

    let active = ok(
        &app,
        &auth,
        Method::GET,
        "/api/v1/packages?active_only=true",
        None,
        StatusCode::OK,
    )
    .await;
    assert!(active.as_array().unwrap().is_empty());

    let jobs = app
        .state
        .engine
        .jobs()
        .list(&JobFilter {
            workflow_id: Some(delivered_wf),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(jobs.len(), 1);
    let input: Value = serde_json::from_str(&jobs[0].input_json).unwrap();
    assert_eq!(
        (input["id"].as_str(), input["status"].as_str()),
        (Some(id), Some("delivered"))
    );

    // Delivered again (no transition) does not re-emit; the timestamp is kept.
    let again = ok(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/packages/{id}/status"),
        Some(json!({ "status": "delivered" })),
        StatusCode::OK,
    )
    .await;
    assert_eq!(again["delivered_at"], delivered["delivered_at"]);
    let jobs = app
        .state
        .engine
        .jobs()
        .list(&JobFilter {
            workflow_id: Some(delivered_wf),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(jobs.len(), 1);
}

#[tokio::test]
async fn update_delete_and_auth() {
    let app = TestApp::new().await;
    let auth = app.login().await;
    let deleted_wf = subscribe(&app, "packages.package.deleted").await;
    let pkg = ok(
        &app,
        &auth,
        Method::POST,
        "/api/v1/packages",
        Some(json!({ "description": "Desk", "provider": "IKEA" })),
        StatusCode::CREATED,
    )
    .await;
    let id = pkg["id"].as_str().unwrap();

    let updated = ok(
        &app,
        &auth,
        Method::PUT,
        &format!("/api/v1/packages/{id}"),
        Some(
            json!({ "description": "Standing desk", "provider": "IKEA", "status": "shipped",
                     "url": "https://tracking.example/123", "notes": "two boxes" }),
        ),
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        (updated["description"].as_str(), updated["status"].as_str()),
        (Some("Standing desk"), Some("shipped"))
    );
    assert_eq!(
        ok(
            &app,
            &auth,
            Method::GET,
            &format!("/api/v1/packages/{id}"),
            None,
            StatusCode::OK
        )
        .await,
        updated
    );

    let reader = app.api_token("read_only").await;
    ok(
        &app,
        &reader,
        Method::GET,
        "/api/v1/packages",
        None,
        StatusCode::OK,
    )
    .await;
    ok(
        &app,
        &reader,
        Method::POST,
        "/api/v1/packages",
        Some(json!({ "description": "x", "provider": "y" })),
        StatusCode::FORBIDDEN,
    )
    .await;
    ok(
        &app,
        &reader,
        Method::DELETE,
        &format!("/api/v1/packages/{id}"),
        None,
        StatusCode::FORBIDDEN,
    )
    .await;

    ok(
        &app,
        &auth,
        Method::DELETE,
        &format!("/api/v1/packages/{id}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    ok(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/packages/{id}"),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    ok(
        &app,
        &auth,
        Method::DELETE,
        &format!("/api/v1/packages/{id}"),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    let unknown = Uuid::now_v7();
    ok(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/packages/{unknown}/status"),
        Some(json!({ "status": "shipped" })),
        StatusCode::NOT_FOUND,
    )
    .await;
    ok(
        &app,
        &auth,
        Method::PUT,
        "/api/v1/packages/nope",
        Some(json!({ "description": "x", "provider": "y" })),
        StatusCode::NOT_FOUND,
    )
    .await;

    let jobs = app
        .state
        .engine
        .jobs()
        .list(&JobFilter {
            workflow_id: Some(deleted_wf),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(jobs.len(), 1);
    let input: Value = serde_json::from_str(&jobs[0].input_json).unwrap();
    assert_eq!(
        input["description"], "Standing desk",
        "deleted event carries the last state"
    );
}
