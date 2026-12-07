mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use caviar_protocol::sse::SseEvent;
use common::TestApp;
use futures_util::StreamExt;
use tower::ServiceExt;

#[tokio::test]
async fn stream_delivers_named_json_events() {
    let app = TestApp::new().await;
    let (name, value) = app.api_token("read_only").await;

    let response = app
        .router
        .clone()
        .oneshot(
            Request::get("/api/v1/stream")
                .header(name, value)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE].to_str().unwrap(),
        "text/event-stream"
    );

    app.state.engine.sse().send(SseEvent::DomainChanged {
        domain: "finance".into(),
    });
    let mut body = response.into_body().into_data_stream();
    let frame = tokio::time::timeout(Duration::from_secs(5), body.next())
        .await
        .expect("event arrives")
        .unwrap()
        .unwrap();
    let text = String::from_utf8(frame.to_vec()).unwrap();
    assert!(text.contains("event: domain.changed"), "{text}");
    assert!(
        text.contains(r#"data: {"type":"domain.changed","domain":"finance"}"#),
        "{text}"
    );
}

#[tokio::test]
async fn stream_requires_auth() {
    let app = TestApp::new().await;
    assert_eq!(
        app.get("/api/v1/stream", None).await.status,
        StatusCode::UNAUTHORIZED
    );
}
