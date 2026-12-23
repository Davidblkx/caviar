mod common;

use axum::http::{Method, StatusCode};
use caviar_core::workflow::{WorkflowDefinition, WorkflowRecord};
use caviar_protocol::workflows::WorkflowStatus;
use caviar_server::catalog_api::field_dto;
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

#[test]
fn duration_inputs_declare_their_unit() {
    use caviar_core::node::Node;
    use caviar_nodes::{external, flow, proton};

    let units = |node: &dyn Node| -> Vec<(String, serde_json::Value)> {
        node.inputs()
            .into_iter()
            .map(|f| serde_json::to_value(field_dto(f)).unwrap())
            .filter_map(|f| Some((f["name"].as_str()?.to_owned(), f.get("unit")?.clone())))
            .collect()
    };
    // Fields without a unit leave the key out.
    let seconds = |name: &str| vec![(name.to_owned(), json!("seconds"))];
    assert_eq!(units(&flow::Deduplicate), seconds("ttl_secs"));
    assert_eq!(units(&flow::Delay), seconds("duration_secs"));
    let http = caviar_server::http_client().unwrap();
    let request = external::Request::new(http.clone());
    assert_eq!(units(&request), seconds("timeout_secs"));
    let reader = proton::ProtonMailReader::new(http);
    assert_eq!(
        units(&reader),
        [("lookback_hours".to_owned(), json!("hours"))]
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
        folder_id: None,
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

#[tokio::test]
async fn expression_functions_are_listed() {
    let app = TestApp::new().await;
    let reader = app.api_token("read_only").await;
    let path = "/api/v1/expressions/functions";
    let res = app.get(path, Some(reader)).await;
    assert_eq!(res.status, StatusCode::OK);
    let body = res.json();
    let functions = body.as_array().unwrap();
    assert_eq!(functions.len(), 28);
    for f in functions {
        for key in ["name", "category", "signature", "description", "example"] {
            assert!(!f[key].as_str().unwrap().is_empty(), "{f}: {key}");
        }
    }
    assert!(functions.iter().any(|f| f["name"] == "to_cents"));
    let time: Vec<_> = functions
        .iter()
        .filter(|f| f["category"] == "time")
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(time, ["now", "today", "is_after_today", "is_before_today"]);
    assert!(
        functions
            .iter()
            .any(|f| f["name"] == "if" && f["category"] == "check")
    );
    assert_eq!(app.get(path, None).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn expressions_are_validated() {
    let app = TestApp::new().await;
    let session = app.login().await;
    // (mode, expected JSON kind, source, expected error and position)
    let cases = [
        (
            "expression",
            None,
            r#"$amount > 100 && contains(lower($vendor), "edp")"#,
            None,
        ),
        (
            "expression",
            None,
            "  nope(1)",
            Some(("unknown function `nope`", json!(2))),
        ),
        (
            "expression",
            None,
            r#"if($amount > 100, "high", "low")"#,
            None,
        ),
        (
            "expression",
            None,
            "if(true, 1)",
            Some(("`if` takes 3 argument(s), got 2", json!(0))),
        ),
        (
            "expression",
            None,
            "$x ==",
            Some(("unexpected end", json!(5))),
        ),
        (
            "expression",
            None,
            "  ",
            Some(("empty expression", json!(0))),
        ),
        ("template", None, "plain text", None),
        ("template", None, "Total: {{ to_cents($amount) }}", None),
        (
            "template",
            None,
            "Unclosed {{$x",
            Some(("unclosed", json!(null))),
        ),
        ("json", Some("map"), r#"{"a": "{{$x}}"}"#, None),
        ("json", Some("array"), " ", None),
        ("json", Some("any"), "3", None),
        (
            "json",
            Some("map"),
            "[1]",
            Some(("Expected a JSON object", json!(0))),
        ),
        (
            "json",
            Some("array"),
            "{}",
            Some(("Expected a JSON array", json!(0))),
        ),
        (
            "json",
            None,
            r#"{"a": "{{ nope(1) }}"}"#,
            Some(("unknown function", json!(null))),
        ),
        ("json", None, "{bad}", Some(("key must be", json!(1)))),
        // Positions count characters, not bytes, across lines.
        (
            "json",
            None,
            "{\"é\": 1,\n\"ç\": x}",
            Some(("expected value", json!(14))),
        ),
    ];
    for (mode, kind, source, expected) in cases {
        let body = json!({ "source": source, "mode": mode, "expected_json_kind": kind });
        let res = app
            .send(
                Method::POST,
                "/api/v1/expressions/validate",
                Some(session.clone()),
                Some(body),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{source:?}");
        let body = res.json();
        assert_eq!(body["valid"], expected.is_none(), "{source:?}: {body}");
        if let Some((message, pos)) = expected {
            let error = body["error"].as_str().unwrap();
            assert!(error.contains(message), "{source:?}: {error}");
            assert_eq!(body["pos"], pos, "{source:?}: {error}");
        }
    }
}
