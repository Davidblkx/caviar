mod common;

use axum::http::{HeaderName, Method, StatusCode};
use caviar_protocol::notifications::NotificationSeverity;
use caviar_storage::notifications::NewNotification;
use common::TestApp;
use serde_json::{Value, json};
use uuid::Uuid;

const DEVICES: &str = "/api/v1/devices/push";
const NOTIFICATIONS: &str = "/api/v1/notifications";

type Auth = (HeaderName, String);

async fn ok(app: &TestApp, auth: &Auth, method: Method, uri: &str, body: Option<Value>) -> Value {
    let res = app
        .send(method.clone(), uri, Some(auth.clone()), body)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{method} {uri}");
    res.json()
}

async fn status(app: &TestApp, auth: &Auth, method: Method, uri: &str) -> StatusCode {
    app.send(method, uri, Some(auth.clone()), None).await.status
}

fn device(endpoint: &str) -> Value {
    json!({ "client_device_id": "install-1", "device_name": "Test Phone", "endpoint": endpoint })
}

async fn create(app: &TestApp, title: &str) -> Uuid {
    let new = NewNotification {
        title: title.into(),
        body: "body".into(),
        severity: NotificationSeverity::Info,
        link_type: None,
        link_id: None,
        job_id: None,
    };
    app.state.notifications.create(new).await.unwrap().id
}

#[tokio::test]
async fn read_only_tokens_cannot_change_anything() {
    let app = TestApp::new().await;
    let auth = app.api_token("read_only").await;
    let id = create(&app, "one").await;
    ok(&app, &auth, Method::GET, NOTIFICATIONS, None).await;
    ok(&app, &auth, Method::GET, DEVICES, None).await;
    let register = app
        .send(
            Method::POST,
            DEVICES,
            Some(auth.clone()),
            Some(device("https://push.example/x")),
        )
        .await;
    assert_eq!(register.status, StatusCode::FORBIDDEN);
    for (method, uri) in [
        (Method::POST, format!("{NOTIFICATIONS}/{id}/read")),
        (Method::POST, format!("{NOTIFICATIONS}/read-all")),
        (Method::DELETE, format!("{NOTIFICATIONS}/{id}")),
        (Method::DELETE, format!("{DEVICES}/{id}")),
    ] {
        let got = status(&app, &auth, method, &uri).await;
        assert_eq!(got, StatusCode::FORBIDDEN, "{uri}");
    }
    assert_eq!(
        app.get(NOTIFICATIONS, None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn push_devices_register_rotate_and_go_with_their_token() {
    let app = TestApp::new().await;
    let auth = app.api_token("full").await;
    let first = ok(
        &app,
        &auth,
        Method::POST,
        DEVICES,
        Some(device("https://push.example/SECRET1")),
    )
    .await;
    assert_eq!(first["endpoint_host"], "push.example");
    let second = ok(
        &app,
        &auth,
        Method::POST,
        DEVICES,
        Some(device("https://other.example/SECRET2")),
    )
    .await;
    assert_eq!(second["id"], first["id"]);
    let listed = ok(&app, &auth, Method::GET, DEVICES, None).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["endpoint_host"], "other.example");
    for value in [&first, &second, &listed] {
        assert!(!value.to_string().contains("SECRET"), "{value}");
    }

    let invalid = app
        .send(
            Method::POST,
            DEVICES,
            Some(auth.clone()),
            Some(device("javascript:alert(1)")),
        )
        .await;
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);

    let uri = format!("{DEVICES}/{}", first["id"].as_str().unwrap());
    for expected in [StatusCode::NO_CONTENT, StatusCode::NOT_FOUND] {
        assert_eq!(status(&app, &auth, Method::DELETE, &uri).await, expected);
    }

    // A lost phone: revoking its token stops the pushes.
    ok(
        &app,
        &auth,
        Method::POST,
        DEVICES,
        Some(device("https://push.example/SECRET3")),
    )
    .await;
    let session = app.login().await;
    let tokens = ok(&app, &session, Method::GET, "/api/v1/tokens", None).await;
    let uri = format!("/api/v1/tokens/{}", tokens[0]["id"].as_str().unwrap());
    assert!(
        status(&app, &session, Method::DELETE, &uri)
            .await
            .is_success()
    );
    let listed = ok(&app, &session, Method::GET, DEVICES, None).await;
    assert_eq!(listed, json!([]));
}

#[tokio::test]
async fn notifications_list_read_and_delete() {
    let app = TestApp::new().await;
    let auth = app.api_token("full").await;
    let one = create(&app, "one").await;
    create(&app, "two").await;
    create(&app, "three").await;

    let all = ok(&app, &auth, Method::GET, NOTIFICATIONS, None).await;
    assert_eq!(all["unread_count"], 3);
    assert_eq!(all["notifications"][2]["id"], one.to_string());
    let since = all["notifications"][1]["created_at"].as_str().unwrap();
    let uri = format!("{NOTIFICATIONS}?unread_only=true&since={since}");
    let newer = ok(&app, &auth, Method::GET, &uri, None).await;
    assert_eq!(newer["notifications"].as_array().unwrap().len(), 1);
    assert_eq!(newer["notifications"][0]["title"], "three");
    assert_eq!(newer["unread_count"], 3, "ignores the filters");

    let uri = format!("{NOTIFICATIONS}/{one}/read");
    let read = ok(&app, &auth, Method::POST, &uri, None).await;
    assert!(read["read_at"].is_string());
    let uri = format!("{NOTIFICATIONS}?unread_only=true");
    let unread = ok(&app, &auth, Method::GET, &uri, None).await;
    assert_eq!(unread["notifications"].as_array().unwrap().len(), 2);
    let uri = format!("{NOTIFICATIONS}/read-all");
    let updated = ok(&app, &auth, Method::POST, &uri, None).await;
    assert_eq!(updated, json!({ "updated": 2 }));

    let uri = format!("{NOTIFICATIONS}/{one}");
    for expected in [StatusCode::NO_CONTENT, StatusCode::NOT_FOUND] {
        assert_eq!(status(&app, &auth, Method::DELETE, &uri).await, expected);
    }
    let missing = format!("{NOTIFICATIONS}/{one}/read");
    assert_eq!(
        status(&app, &auth, Method::POST, &missing).await,
        StatusCode::NOT_FOUND
    );
}
