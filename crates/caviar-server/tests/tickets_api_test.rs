mod common;

use axum::http::{Method, StatusCode};
use caviar_core::workflow::{WorkflowDefinition, WorkflowRecord};
use caviar_protocol::workflows::WorkflowStatus;
use caviar_storage::jobs::JobFilter;
use caviar_storage::workflows::WorkflowRepo;
use common::{TestApp, multipart};
use serde_json::{Value, json};
use uuid::Uuid;

const EVENTS: &str = "/api/v1/tickets/events";

struct Client {
    app: TestApp,
    auth: (axum::http::HeaderName, String),
}

impl Client {
    async fn new() -> Self {
        let app = TestApp::new().await;
        let auth = app.login().await;
        Self { app, auth }
    }

    /// Sends a request, checks its status and returns the JSON body (null for 204).
    async fn call(&self, method: Method, uri: &str, body: Option<Value>, expected: u16) -> Value {
        let res = self
            .app
            .send(method.clone(), uri, Some(self.auth.clone()), body.clone())
            .await;
        assert_eq!(res.status, expected, "{method} {uri} {body:?}");
        if res.status == StatusCode::NO_CONTENT {
            Value::Null
        } else {
            res.json()
        }
    }

    async fn get(&self, uri: &str) -> Value {
        self.call(Method::GET, uri, None, 200).await
    }

    async fn create(&self, body: Value) -> Value {
        self.call(Method::POST, EVENTS, Some(body), 201).await
    }

    async fn titles(&self, query: &str) -> Vec<String> {
        self.get(&format!("{EVENTS}?{query}"))
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["title"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn upload(&self, name: &str, mime: &str) -> String {
        let (content_type, body) = multipart(&[("file", Some(name), b"synthetic")]);
        let body = String::from_utf8(body)
            .unwrap()
            .replace("application/octet-stream", mime);
        let res = self
            .app
            .send_raw(
                Method::POST,
                "/api/v1/files",
                Some(self.auth.clone()),
                &content_type,
                body.into_bytes(),
            )
            .await;
        assert_eq!(res.status, StatusCode::CREATED);
        res.json()[0]["id"].as_str().unwrap().to_owned()
    }

    async fn subscribe(&self, event: &str) -> Uuid {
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
        WorkflowRepo::new(self.app.state.db.clone())
            .create(&record.to_row().unwrap())
            .await
            .unwrap();
        record.id
    }

    /// Inputs of the jobs `workflow` was started with.
    async fn job_inputs(&self, workflow: Uuid) -> Vec<Value> {
        self.app
            .state
            .engine
            .jobs()
            .list(&JobFilter {
                workflow_id: Some(workflow),
                ..Default::default()
            })
            .await
            .unwrap()
            .iter()
            .map(|job| serde_json::from_str(&job.input_json).unwrap())
            .collect()
    }
}

fn day(offset: i64) -> String {
    (chrono::Utc::now().date_naive() + chrono::Duration::days(offset)).to_string()
}

#[tokio::test]
async fn events_with_every_ticket_kind() {
    let c = Client::new().await;
    let file = c.upload("pass.pdf", "application/pdf").await;
    let created = c
        .create(json!({
            "title": " Synthetic Gig ", "category": "concert", "event_date": "2099-05-02",
            "start_time": "21:00", "location": "Test Arena",
            "tickets": [
                { "kind": "file", "label": "Pass", "file_id": file, "url": "https://ignored.test" },
                { "kind": "qr", "seat": "A12", "qr_content": "SYNTH-0001" },
                { "kind": "link", "url": "https://tickets.example/1" }
            ]
        }))
        .await;
    assert_eq!(
        (created["title"].as_str(), created["status"].as_str()),
        (Some("Synthetic Gig"), Some("upcoming"))
    );
    let tickets = created["tickets"].as_array().unwrap();
    assert_eq!(tickets.len(), 3);
    assert_eq!(tickets[0]["file_name"], "pass.pdf");
    assert_eq!(tickets[0]["file_mime_type"], "application/pdf");
    assert_eq!(tickets[0]["url"], Value::Null);
    assert_eq!(tickets[1]["qr_content"], "SYNTH-0001");
    assert_eq!(tickets[2]["position"], 2);

    let uri = format!("{EVENTS}/{}", created["id"].as_str().unwrap());
    assert_eq!(c.get(&uri).await, created);
    assert_eq!(c.get(EVENTS).await[0], created, "lists carry the tickets");

    // PUT replaces the fields and the ticket list.
    let updated = c
        .call(
            Method::PUT,
            &uri,
            Some(json!({ "title": "Gig", "event_date": "2099-05-03",
                         "tickets": [{ "kind": "qr", "qr_content": "SYNTH-0002" }] })),
            200,
        )
        .await;
    assert_eq!(updated["location"], Value::Null);
    assert_eq!(updated["category"], "other");
    assert_eq!(updated["tickets"].as_array().unwrap().len(), 1);

    c.call(Method::DELETE, &uri, None, 204).await;
    c.call(Method::GET, &uri, None, 404).await;
    c.call(Method::DELETE, &uri, None, 404).await;
    let ticket = updated["tickets"][0]["id"].as_str().unwrap();
    c.call(
        Method::DELETE,
        &format!("{uri}/tickets/{ticket}"),
        None,
        404,
    )
    .await;
    c.get(&format!("/api/v1/files/{file}/meta")).await;
}

#[tokio::test]
async fn upcoming_and_filters() {
    let c = Client::new().await;
    let user = c
        .call(
            Method::POST,
            "/api/v1/finance/users",
            Some(json!({ "name": "Ana" })),
            201,
        )
        .await["id"]
        .clone();
    let invoice = c
        .call(
            Method::POST,
            "/api/v1/finance/invoices",
            Some(
                json!({ "provider": "Synthetic Tickets", "amount_cents": 4999,
                         "invoice_date": "2099-01-01", "due_date": "2099-01-01" }),
            ),
            201,
        )
        .await["id"]
        .clone();
    for body in [
        json!({ "title": "late show", "event_date": day(5), "start_time": "22:00", "category": "theater" }),
        json!({ "title": "untimed", "event_date": day(5), "notes": "bring Snacks" }),
        json!({ "title": "matinee", "event_date": day(5), "start_time": "15:00", "user_id": user }),
        json!({ "title": "running trip", "event_date": day(-3), "end_date": day(3),
                "category": "travel", "invoice_id": invoice }),
        json!({ "title": "past", "event_date": day(-10), "location": "Old Hall" }),
        json!({ "title": "seen", "event_date": day(9), "status": "attended" }),
        json!({ "title": "called off", "event_date": day(9), "status": "cancelled" }),
    ] {
        c.create(body).await;
    }
    assert_eq!(
        c.titles("upcoming_only=true").await,
        ["running trip", "matinee", "late show", "untimed"]
    );
    assert_eq!(
        c.titles("upcoming_only=true&limit=1&offset=1").await,
        ["matinee"]
    );
    assert_eq!(c.titles("").await.len(), 7);
    assert_eq!(c.titles("").await[6], "past", "latest first");
    for (query, expected) in [
        ("category=travel".to_owned(), vec!["running trip"]),
        ("status=cancelled".to_owned(), vec!["called off"]),
        ("search=snacks".to_owned(), vec!["untimed"]),
        ("search=old%20hall".to_owned(), vec!["past"]),
        (
            format!("user_id={}", user.as_str().unwrap()),
            vec!["matinee"],
        ),
        (
            format!("invoice_id={}", invoice.as_str().unwrap()),
            vec!["running trip"],
        ),
        (
            format!("from_date={}&to_date={}", day(-5), day(4)),
            vec!["running trip"],
        ),
    ] {
        assert_eq!(c.titles(&query).await, expected, "{query}");
    }
    let shared = c.titles("shared_only=true").await;
    assert!(shared.len() == 6 && !shared.contains(&"matinee".to_owned()));
}

#[tokio::test]
async fn statuses_and_workflow_events() {
    let c = Client::new().await;
    let updated_wf = c.subscribe("tickets.event.updated").await;
    let cancelled_wf = c.subscribe("tickets.event.cancelled").await;
    let added_wf = c.subscribe("tickets.ticket.added").await;
    let event = c
        .create(
            json!({ "title": "Gig", "event_date": "2099-05-02", "notes": "front row",
                        "tickets": [{ "kind": "qr", "qr_content": "SYNTH-0001" }] }),
        )
        .await;
    let uri = format!("{EVENTS}/{}", event["id"].as_str().unwrap());
    for status in ["attended", "cancelled", "cancelled"] {
        let changed = c
            .call(
                Method::POST,
                &format!("{uri}/status"),
                Some(json!({ "status": status })),
                200,
            )
            .await;
        assert_eq!(changed["status"], status);
        assert_eq!(changed["notes"], "front row");
        assert_eq!(changed["tickets"], event["tickets"], "tickets untouched");
    }
    assert_eq!(c.job_inputs(updated_wf).await.len(), 3);
    let cancelled = c.job_inputs(cancelled_wf).await;
    assert_eq!(cancelled.len(), 1, "only on the transition");
    assert_eq!(cancelled[0]["title"], "Gig");

    c.call(
        Method::POST,
        &format!("{uri}/tickets"),
        Some(json!({ "kind": "link", "url": "https://t.example" })),
        201,
    )
    .await;
    let added = c.job_inputs(added_wf).await;
    assert_eq!(added.len(), 1);
    assert_eq!(
        (&added[0]["event_id"], &added[0]["event_title"]),
        (&event["id"], &json!("Gig"))
    );
    assert_eq!(added[0]["ticket"]["url"], "https://t.example");

    let catalog = c.get("/api/v1/events/catalog").await.to_string();
    for name in [
        "tickets.event.created",
        "tickets.event.updated",
        "tickets.event.cancelled",
        "tickets.ticket.added",
        "packages.package.created",
    ] {
        assert!(catalog.contains(name), "{name}");
    }
    c.call(
        Method::POST,
        "/api/v1/events/emit",
        Some(json!({ "event": "tickets.event.created", "data": {} })),
        422,
    )
    .await;
}

#[tokio::test]
async fn single_tickets_and_deleted_files() {
    let c = Client::new().await;
    let event = c
        .create(json!({ "title": "Gig", "event_date": "2099-05-02" }))
        .await;
    let other = c
        .create(json!({ "title": "Other", "event_date": "2099-05-02" }))
        .await;
    let uri = format!("{EVENTS}/{}", event["id"].as_str().unwrap());
    let file = c.upload("seat.png", "image/png").await;
    let tickets = format!("{uri}/tickets");
    let first = c
        .call(
            Method::POST,
            &tickets,
            Some(json!({ "kind": "qr", "qr_content": "A" })),
            201,
        )
        .await;
    let second = c
        .call(
            Method::POST,
            &tickets,
            Some(json!({ "kind": "file", "file_id": file })),
            201,
        )
        .await;
    assert_eq!(
        (&first["position"], &second["position"]),
        (&json!(0), &json!(1))
    );
    assert_eq!(second["file_name"], "seat.png");

    let first_uri = format!("{tickets}/{}", first["id"].as_str().unwrap());
    let changed = c
        .call(
            Method::PUT,
            &first_uri,
            Some(json!({ "kind": "link", "label": "Web", "url": "https://t.example" })),
            200,
        )
        .await;
    assert_eq!(
        (&changed["qr_content"], &changed["label"]),
        (&Value::Null, &json!("Web"))
    );
    let foreign = format!(
        "{EVENTS}/{}/tickets/{}",
        other["id"].as_str().unwrap(),
        first["id"].as_str().unwrap()
    );
    c.call(Method::DELETE, &foreign, None, 404).await;
    c.call(Method::DELETE, &first_uri, None, 204).await;
    c.call(Method::DELETE, &first_uri, None, 404).await;

    // Deleting the stored file keeps the ticket, and the event stays editable.
    c.call(Method::DELETE, &format!("/api/v1/files/{file}"), None, 204)
        .await;
    let kept = c
        .call(
            Method::POST,
            &format!("{uri}/status"),
            Some(json!({ "status": "attended" })),
            200,
        )
        .await;
    assert_eq!(kept["tickets"][0]["kind"], "file");
    assert_eq!(kept["tickets"][0]["file_id"], Value::Null);
}

#[tokio::test]
async fn invalid_input_and_auth() {
    let c = Client::new().await;
    let unknown = Uuid::now_v7();
    let event = c
        .create(json!({ "title": "Gig", "event_date": "2099-05-02" }))
        .await;
    let uri = format!("{EVENTS}/{}", event["id"].as_str().unwrap());
    for extra in [
        json!({ "title": " " }),
        json!({ "start_time": "9:30" }),
        json!({ "end_date": "2099-05-01" }),
        json!({ "url": "javascript:alert(1)" }),
        json!({ "user_id": unknown }),
        json!({ "invoice_id": unknown }),
        json!({ "tickets": [{ "kind": "file", "file_id": unknown }] }),
    ] {
        let mut body = json!({ "title": "Bad", "event_date": "2099-05-02" });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        c.call(Method::POST, EVENTS, Some(body.clone()), 422).await;
        c.call(Method::PUT, &uri, Some(body), 422).await;
    }
    assert_eq!(c.get(EVENTS).await, json!([event]), "nothing was written");

    let tickets = format!("{uri}/tickets");
    let qr = json!({ "kind": "qr", "qr_content": "A" });
    c.call(
        Method::POST,
        &tickets,
        Some(json!({ "kind": "file", "file_id": unknown })),
        422,
    )
    .await;
    c.call(
        Method::POST,
        &format!("{EVENTS}/{unknown}/tickets"),
        Some(qr.clone()),
        404,
    )
    .await;
    c.call(
        Method::PUT,
        &format!("{tickets}/{unknown}"),
        Some(qr.clone()),
        404,
    )
    .await;
    c.call(
        Method::POST,
        &format!("{EVENTS}/{unknown}/status"),
        Some(json!({ "status": "attended" })),
        404,
    )
    .await;

    let reader = c.app.api_token("read_only").await;
    assert_eq!(
        c.app.get(EVENTS, Some(reader.clone())).await.status,
        StatusCode::OK
    );
    for (method, target, body) in [
        (Method::POST, EVENTS, Some(event.clone())),
        (Method::DELETE, uri.as_str(), None),
        (Method::POST, tickets.as_str(), Some(qr)),
    ] {
        let res = c.app.send(method, target, Some(reader.clone()), body).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{target}");
    }
    assert_eq!(
        c.app.get(EVENTS, None).await.status,
        StatusCode::UNAUTHORIZED
    );
}
