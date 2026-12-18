//! Ticket/Events nodes against the real service (synthetic data).

mod common;

use caviar_protocol::jobs::JobStatus;
use common::{Harness, node};
use serde_json::{Value, json};
use uuid::Uuid;

async fn harness() -> Harness {
    Harness::new(|r| {
        caviar_nodes::register_flow_and_human_nodes(r).unwrap();
        caviar_nodes::register_domain_nodes(r).unwrap();
    })
    .await
}

/// Runs `key` once with `input` and returns (branch, output) of the step.
async fn step(h: &Harness, key: &str, input: Value) -> (String, Value) {
    let wf = h
        .workflow(key, &[], vec![node("step", key, input, &[])])
        .await;
    let job = h.run(wf, json!({})).await;
    (h.branch(job, "step").await, h.output(job).await)
}

async fn step_error(h: &Harness, key: &str, input: Value) -> String {
    let wf = h
        .workflow(key, &[], vec![node("step", key, input, &[])])
        .await;
    let job = h.run(wf, json!({})).await;
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::Failed);
    live.last_error.unwrap()
}

#[tokio::test]
async fn create_then_update_keeps_the_rest() {
    let h = harness().await;
    let on_created = h
        .workflow(
            "on created",
            &["tickets.event.created"],
            vec![node("e", "end", json!({}), &[])],
        )
        .await;
    let (branch, event) = step(
        &h,
        "tickets_create_event",
        json!({
            "title": "Synthetic Gig", "event_date": "2099-05-02", "category": "Concert",
            "start_time": "21:00", "end_date": "2099-05-03", "location": "Old Hall", "url": "",
            "tickets": [
                { "kind": "qr", "qr_content": "SYNTH-1", "label": null, "file_id": "" },
                { "kind": "link", "url": "https://t.example", "seat": "A1" }
            ]
        }),
    )
    .await;
    assert_eq!(branch, "ok");
    assert_eq!(
        (&event["category"], &event["url"]),
        (&json!("concert"), &Value::Null)
    );
    assert_eq!(event["tickets"][0]["qr_content"], "SYNTH-1");
    assert_eq!(event["tickets"][1]["seat"], "A1");
    assert_eq!(h.history_of(on_created).await.len(), 1);

    let (branch, updated) = step(
        &h,
        "tickets_update_event",
        json!({ "id": event["id"], "location": "New Hall", "status": "cancelled", "end_date": "" }),
    )
    .await;
    assert_eq!(branch, "ok");
    assert_eq!(
        (
            &updated["location"],
            &updated["status"],
            &updated["end_date"]
        ),
        (&json!("New Hall"), &json!("cancelled"), &Value::Null)
    );
    for kept in ["title", "event_date", "start_time", "category", "tickets"] {
        assert_eq!(updated[kept], event[kept], "{kept}");
    }

    let unknown = Uuid::now_v7().to_string();
    let (branch, output) = step(
        &h,
        "tickets_update_event",
        json!({ "id": unknown, "title": "x" }),
    )
    .await;
    assert_eq!(
        (branch.as_str(), &output["id"]),
        ("not_found", &json!(unknown))
    );

    for (tickets, expected) in [
        (
            json!([{ "kind": "qr", "qr_content": "a" }, { "kind": "paper" }]),
            "tickets[1]",
        ),
        (json!(["x"]), "tickets[0]"),
        (json!([{ "kind": "qr" }]), "qr_content"),
    ] {
        let error = step_error(
            &h,
            "tickets_create_event",
            json!({ "title": "x", "event_date": "2099-05-02", "tickets": tickets }),
        )
        .await;
        assert!(error.contains(expected), "{error}");
    }
}

#[tokio::test]
async fn add_ticket_resolves_the_stored_file() {
    let h = harness().await;
    let file = h
        .services
        .files
        .save_bytes("pass.pdf", "application/pdf", b"%PDF-1.7 synthetic")
        .await
        .unwrap();
    let (_, event) = step(
        &h,
        "tickets_create_event",
        json!({ "title": "Gig", "event_date": "2099-05-02", "emit_events": false }),
    )
    .await;
    let (branch, ticket) = step(
        &h,
        "tickets_add_ticket",
        json!({ "event_id": event["id"], "kind": "file", "label": "Pass",
                "file_id": file.id.to_string() }),
    )
    .await;
    assert_eq!(branch, "ok");
    assert_eq!(ticket["event_id"], event["id"]);
    assert_eq!(ticket["file_name"], "pass.pdf");
    assert_eq!(ticket["file_mime_type"], "application/pdf");

    let unknown = Uuid::now_v7().to_string();
    let (branch, output) = step(
        &h,
        "tickets_add_ticket",
        json!({ "event_id": unknown, "kind": "qr", "qr_content": "a" }),
    )
    .await;
    assert_eq!(
        (branch.as_str(), &output["event_id"]),
        ("not_found", &json!(unknown))
    );
    let error = step_error(
        &h,
        "tickets_add_ticket",
        json!({ "event_id": event["id"], "kind": "file", "file_id": unknown }),
    )
    .await;
    assert!(error.contains("file_id"), "{error}");
}

#[tokio::test]
async fn find_events() {
    let h = harness().await;
    for input in [
        json!({ "title": "Second", "event_date": "2099-06-01", "category": "concert" }),
        json!({ "title": "First", "event_date": "2099-05-01", "notes": "synthetic snack" }),
        json!({ "title": "Past", "event_date": "2001-01-01", "category": "concert" }),
    ] {
        step(&h, "tickets_create_event", input).await;
    }
    for (input, first, count) in [
        (json!({ "upcoming_only": true }), "First", 2),
        (json!({ "category": "concert" }), "Second", 2),
        (json!({ "search": "SNACK" }), "First", 1),
        (json!({ "to_date": "2050-01-01" }), "Past", 1),
        (json!({ "limit": 1 }), "Second", 1),
    ] {
        let (branch, output) = step(&h, "tickets_find_events", input.clone()).await;
        assert_eq!(branch, "found", "{input}");
        assert_eq!(output["first"]["title"], first, "{input}");
        assert_eq!(output["count"], count, "{input}");
        assert_eq!(output["events"][0], output["first"]);
    }
    let (branch, output) = step(&h, "tickets_find_events", json!({ "search": "nope" })).await;
    assert_eq!(branch, "empty");
    assert_eq!(output, json!({ "events": [], "count": 0 }));
    let error = step_error(&h, "tickets_find_events", json!({ "limit": 0 })).await;
    assert!(error.contains("limit"), "{error}");
}
