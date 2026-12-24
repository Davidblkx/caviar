//! The `notify` node against a mock push server.

mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use caviar_protocol::jobs::JobStatus;
use caviar_protocol::notifications::{
    NotificationDto, NotificationListQuery, NotificationSeverity, RegisterPushDeviceRequest,
};
use common::{Harness, http, node};
use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A valid P-256 public key and auth secret (from RFC 8291, appendix A).
const P256DH: &str =
    "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";

async fn harness() -> Harness {
    Harness::new(|r| {
        caviar_nodes::register_flow_and_human_nodes(r).unwrap();
        caviar_nodes::register_io_external_nodes(r, http()).unwrap();
    })
    .await
}

async fn run(h: &Harness, input: Value) -> Uuid {
    let wf = h
        .workflow("notify", &[], vec![node("n", "notify", input, &[])])
        .await;
    h.run(wf, json!({})).await
}

async fn inbox(h: &Harness) -> Vec<NotificationDto> {
    let query = NotificationListQuery::default();
    let service = &h.engine.domain().notifications;
    service.list(&query).await.unwrap().notifications
}

async fn register(h: &Harness, server: &MockServer, name: &str, keys: bool) {
    let request = RegisterPushDeviceRequest {
        client_device_id: name.into(),
        device_name: name.into(),
        endpoint: format!("{}/{name}", server.uri()),
        p256dh: keys.then(|| P256DH.into()),
        auth: keys.then(|| AUTH.into()),
    };
    let service = &h.engine.domain().notifications;
    service.register_push_device(None, request).await.unwrap();
}

async fn respond(server: &MockServer, name: &str, status: u16) {
    Mock::given(method("POST"))
        .and(path(format!("/{name}")))
        .respond_with(ResponseTemplate::new(status))
        .mount(server)
        .await;
}

#[tokio::test]
async fn saves_without_devices() {
    let h = harness().await;
    let job = run(&h, json!({ "title": "Hello", "body": "World" })).await;
    let output = h.output(job).await;
    assert_eq!(h.branch(job, "n").await, "ok");
    assert_eq!(output["delivered_count"], 0);
    assert_eq!(output["failed_count"], 0);
    let inbox = inbox(&h).await;
    assert_eq!(inbox.len(), 1);
    assert_eq!(output["notification_id"], inbox[0].id.to_string());
    assert_eq!(inbox[0].severity, NotificationSeverity::Info);
    assert_eq!((inbox[0].job_id, inbox[0].link_id), (Some(job), None));
}

#[tokio::test]
async fn pings_carry_only_the_notification_id() {
    let h = harness().await;
    let server = MockServer::start().await;
    for name in ["plain", "encrypted"] {
        respond(&server, name, 201).await;
        register(&h, &server, name, name == "encrypted").await;
    }
    let job = run(
        &h,
        json!({ "title": "Approve SECRET", "body": "Pay SECRET", "severity": "action", "link_type": "job" }),
    )
    .await;
    let output = h.output(job).await;
    assert_eq!(output["delivered_count"], 2);
    assert_eq!(output["failed_count"], 0);
    let saved = &inbox(&h).await[0];
    assert_eq!(saved.severity, NotificationSeverity::Action);
    assert_eq!(saved.link_id, Some(job), "defaults to the running job");

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for request in requests {
        assert!(request.headers.contains_key("ttl"));
        assert!(!String::from_utf8_lossy(&request.body).contains("SECRET"));
        if request.url.path() == "/plain" {
            let body: Value = request.body_json().unwrap();
            assert_eq!(body, json!({ "type": "wake", "notification_id": saved.id }));
        } else {
            assert_eq!(request.headers["content-encoding"], "aes128gcm");
            // Salt, record size, key length, sender key, then the ciphertext and its tag.
            assert_eq!(&request.body[16..22], [0, 0, 16, 0, 65, 4]);
            let id = saved.id.to_string();
            assert!(!String::from_utf8_lossy(&request.body).contains(&id));
        }
    }
}

#[tokio::test]
async fn dead_endpoints_are_forgotten_and_failures_recorded() {
    let h = harness().await;
    let server = MockServer::start().await;
    for (name, status) in [
        ("up", 200),
        ("gone", 410),
        ("missing", 404),
        ("broken", 500),
    ] {
        respond(&server, name, status).await;
        register(&h, &server, name, false).await;
    }
    let input = json!({ "title": "Hello", "body": "World" });
    let job = run(&h, input.clone()).await;
    let output = h.output(job).await;
    assert_eq!(output["delivered_count"], 1);
    assert_eq!(output["failed_count"], 3);
    let service = &h.engine.domain().notifications;
    let errors = async || -> Vec<(String, Option<String>)> {
        let devices = service.list_push_devices().await.unwrap();
        devices
            .into_iter()
            .map(|d| (d.device_name, d.last_error))
            .collect()
    };
    let left = errors().await;
    assert_eq!(left.len(), 2, "{left:?}");
    assert_eq!(left[0], ("up".into(), None));
    assert!(left[1].1.as_deref().unwrap().contains("500"), "{left:?}");

    // The error goes away once a push works.
    server.reset().await;
    respond(&server, "up", 200).await;
    respond(&server, "broken", 200).await;
    let job = run(&h, input).await;
    assert_eq!(h.output(job).await["delivered_count"], 2);
    assert!(errors().await.iter().all(|(_, error)| error.is_none()));
}

#[tokio::test]
async fn invalid_input_saves_nothing() {
    let h = harness().await;
    let id = Uuid::now_v7();
    for (extra, message) in [
        (json!({ "title": " " }), "title"),
        (json!({ "body": "" }), "body"),
        (json!({ "severity": "urgent" }), "severity"),
        (json!({ "link_type": "ticket" }), "link_type"),
        (json!({ "link_id": id }), "requires `link_type`"),
        (json!({ "link_type": "invoice" }), "`link_id` is required"),
        (
            json!({ "link_type": "invoice", "link_id": "42" }),
            "link_id",
        ),
        (json!({ "title": "x".repeat(201) }), "200"),
    ] {
        let mut input = json!({ "title": "Hello", "body": "World" });
        for (key, value) in extra.as_object().unwrap() {
            input[key] = value.clone();
        }
        let job = run(&h, input).await;
        let live = h.live(job).await;
        assert_eq!(live.status, JobStatus::Failed, "{extra}");
        let error = live.last_error.unwrap();
        assert!(error.contains(message), "{extra}: {error}");
    }
    assert!(inbox(&h).await.is_empty());
}

#[test]
fn test_keys_are_well_formed() {
    assert_eq!(URL_SAFE_NO_PAD.decode(P256DH).unwrap().len(), 65);
    assert_eq!(URL_SAFE_NO_PAD.decode(AUTH).unwrap().len(), 16);
}
