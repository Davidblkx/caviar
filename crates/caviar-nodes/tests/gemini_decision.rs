//! The `gemini_decision` node against a mock Decisions API.

mod common;

use std::sync::Arc;

use caviar_core::custom_types::CustomTypeService;
use caviar_core::sse::SseHub;
use caviar_nodes::gemini_decision::GeminiDecision;
use caviar_protocol::jobs::JobStatus;
use common::{Harness, http, node};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockBuilder, MockServer, ResponseTemplate};

async fn harness() -> (Harness, MockServer) {
    let api = MockServer::start().await;
    let uri = api.uri();
    let h = Harness::new(move |r| {
        r.register(Arc::new(GeminiDecision::with_base_url(http(), uri)))
            .unwrap();
    })
    .await;
    h.set_config(json!({ "nodes": { "gemini": { "api_key": "AIza-test" } } }))
        .await;
    (h, api)
}

fn decisions(body: Value) -> MockBuilder {
    Mock::given(method("POST"))
        .and(path("/decisions"))
        .and(header("x-goog-api-key", "AIza-test"))
        .and(body_partial_json(body))
}

fn reply(answers: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "answers": answers,
        "usage": { "total_input_tokens": 10, "total_output_tokens": 0, "total_tokens": 10 },
    }))
}

/// Runs the node: its branch and output, or the job status and error.
async fn run(h: &Harness, input: Value) -> Result<(String, Value), (JobStatus, String)> {
    let wf = h
        .workflow("d", &[], vec![node("d", "gemini_decision", input, &[])])
        .await;
    let job = h.run(wf, json!({})).await;
    if !h.history_of(wf).await.is_empty() {
        return Ok((h.branch(job, "d").await, h.output(job).await));
    }
    let live = h.live(job).await;
    Err((live.status, live.last_error.unwrap_or_default()))
}

fn paid() -> Value {
    json!({ "paid": { "type": "noul", "instructions": "Is it paid?" } })
}

#[tokio::test]
async fn a_single_question_has_shortcuts() {
    let (h, api) = harness().await;
    decisions(json!({ "model": "gemini-decision-2", "input": "Receipt", "questions": paid() }))
        .respond_with(reply(
            json!({ "paid": { "type": "noul", "noul": 0.94, "confidence": 0.94 } }),
        ))
        .mount(&api)
        .await;
    let (branch, out) = run(&h, json!({ "input": "Receipt", "questions": paid() }))
        .await
        .unwrap();
    assert_eq!(branch, "ok");
    assert_eq!(
        (&out["answer"], &out["probability"], &out["confidence"]),
        (&json!(true), &json!(0.94), &json!(0.94))
    );
    assert_eq!(out["answers"]["paid"]["answer"], true);
    assert_eq!(out["model"], "gemini-decision-2");
    assert_eq!(
        out["usage"],
        json!({ "input_tokens": 10, "output_tokens": 0 })
    );
}

#[tokio::test]
async fn mixed_questions_enum_options_and_confidence_routing() {
    let (h, api) = harness().await;
    let types = CustomTypeService::new(h.db.clone(), SseHub::new());
    let create = |input: Value| types.create(serde_json::from_value(input).unwrap());
    let queue = create(json!({ "name": "Queue", "kind": "enum", "enum_values": [
        { "value": "billing", "description": "Invoices" }, { "value": "other" },
    ] }))
    .await
    .unwrap();
    let strukt = create(json!({ "name": "S", "fields": [
        { "name": "a", "field_type": { "kind": "string" } },
    ] }))
    .await
    .unwrap();

    decisions(json!({
        "input": "{\"subject\":\"Hi\"}",
        "questions": {
            "queue": { "type": "choice", "criteria": { "billing": "Invoices", "other": "other" } },
            "urgency": { "type": "score", "criteria": ["low", "high"] },
        },
    }))
    .respond_with(reply(json!({
        "paid": { "type": "noul", "noul": 0.05, "confidence": 0.95 },
        "queue": { "type": "choice", "choice": "billing", "confidence": 0.62,
                   "probabilities": { "billing": 0.62, "other": 0.38 } },
        "urgency": { "type": "score", "score": 0.9, "confidence": 0.9,
                     "probabilities": { "0": 0.1, "1": 0.9 } },
    })))
    .mount(&api)
    .await;
    let input = |min: f64, enum_id: uuid::Uuid| {
        json!({
            "input": { "subject": "Hi" },
            "min_confidence": min,
            "questions": {
                "paid": { "type": "noul", "instructions": "Is it paid?" },
                "queue": { "type": "choice", "instructions": "Which?", "enum_type_id": enum_id },
                "urgency": { "type": "score", "instructions": "How urgent?", "criteria": ["low", "high"] },
            },
        })
    };
    let (branch, out) = run(&h, input(0.8, queue.id)).await.unwrap();
    assert_eq!(branch, "low_confidence");
    assert_eq!(
        (&out["lowest_confidence"], &out["min_confidence_met"]),
        (&json!(0.62), &json!(false))
    );
    assert_eq!(out["answers"]["queue"]["choice"], "billing");
    assert_eq!(out["answers"]["urgency"]["score"], 0.9);
    assert!(out.get("choice").is_none(), "no shortcuts: {out}");
    let (branch, out) = run(&h, input(0.6, queue.id)).await.unwrap();
    assert_eq!(
        (branch.as_str(), &out["min_confidence_met"]),
        ("ok", &json!(true))
    );

    for id in [strukt.id, uuid::Uuid::nil()] {
        let (status, error) = run(&h, input(0.6, id)).await.unwrap_err();
        assert_eq!(status, JobStatus::Failed);
        assert!(error.contains("`queue`"), "{error}");
    }
}

#[tokio::test]
async fn batches_keep_their_order() {
    let (h, api) = harness().await;
    for (item, probability, delay) in [("one", 0.9, 60), ("two", 0.6, 0), ("three", 0.1, 20)] {
        let answer = json!({ "paid": { "type": "noul", "noul": probability } });
        decisions(json!({ "input": item }))
            .respond_with(reply(answer).set_delay(std::time::Duration::from_millis(delay)))
            .mount(&api)
            .await;
    }
    let batch = |items: Value| json!({ "items": items, "input": "", "questions": paid(), "min_confidence": 0.8 });
    let (branch, out) = run(&h, batch(json!(["one", "two", "three"])))
        .await
        .unwrap();
    assert_eq!(branch, "low_confidence");
    let results = out["results"].as_array().unwrap();
    let seen: Vec<_> = results
        .iter()
        .map(|r| {
            (
                r["index"].as_i64().unwrap(),
                r["probability"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(seen, [(0, 0.9), (1, 0.6), (2, 0.1)]);
    assert_eq!(
        (
            &out["total"],
            &out["low_confidence_count"],
            &out["lowest_confidence"]
        ),
        (&json!(3), &json!(1), &json!(0.6))
    );
    assert_eq!(
        out["usage"],
        json!({ "input_tokens": 30, "output_tokens": 0 })
    );

    let (branch, out) = run(&h, batch(json!([]))).await.unwrap();
    assert_eq!((branch.as_str(), &out["total"]), ("ok", &json!(0)));
    assert_eq!(
        (&out["results"], &out["lowest_confidence"]),
        (&json!([]), &json!(1.0))
    );

    let (status, error) = run(&h, batch(json!(["one", null]))).await.unwrap_err();
    assert_eq!(status, JobStatus::Failed);
    assert!(error.contains("item 1"), "{error}");
}

#[tokio::test]
async fn errors_are_classified() {
    let (h, api) = harness().await;
    for (model, status) in [("busy", 429), ("down", 503), ("bad", 400)] {
        decisions(json!({ "model": model }))
            .respond_with(
                ResponseTemplate::new(status)
                    .set_body_json(json!({ "error": { "code": "x", "message": "the reason" } })),
            )
            .mount(&api)
            .await;
    }
    decisions(json!({ "model": "blocked" }))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({ "answers": {}, "prompt_feedback": { "block_reason": "safety" } }),
        ))
        .mount(&api)
        .await;
    decisions(json!({ "model": "partial" }))
        .respond_with(reply(json!({})))
        .mount(&api)
        .await;
    for (model, expected, text) in [
        ("busy", JobStatus::WaitingRetry, "the reason"),
        ("down", JobStatus::WaitingRetry, "the reason"),
        ("bad", JobStatus::Failed, "the reason"),
        ("blocked", JobStatus::Failed, "blocked"),
        ("partial", JobStatus::WaitingRetry, "`paid`"),
    ] {
        let input = json!({ "input": "x", "questions": paid(), "model": model });
        let (status, error) = run(&h, input).await.unwrap_err();
        assert_eq!(status, expected, "{model}");
        assert!(
            error.contains(text) && !error.contains("AIza-test"),
            "{error}"
        );
    }

    for input in [
        json!({ "questions": paid() }),
        json!({ "input": "x", "items": ["y"], "questions": paid() }),
        json!({ "items": { "a": 1 }, "questions": paid() }),
        json!({ "input": "x", "questions": {} }),
        json!({ "input": "x", "questions": { "has space": paid()["paid"] } }),
        json!({ "input": "x", "questions": paid(), "min_confidence": 1.5 }),
    ] {
        let (status, _) = run(&h, input.clone()).await.unwrap_err();
        assert_eq!(status, JobStatus::Failed, "{input}");
    }
    h.set_config(json!({ "nodes": { "gemini": { "api_key": "" } } }))
        .await;
    let (status, error) = run(&h, json!({ "input": "x", "questions": paid() }))
        .await
        .unwrap_err();
    assert_eq!(status, JobStatus::Failed);
    assert!(error.contains("Settings → Gemini"), "{error}");
}
