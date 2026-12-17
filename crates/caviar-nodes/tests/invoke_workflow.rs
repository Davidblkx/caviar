//! `invoke_workflow`: one durable child job whose output becomes the step's output.

mod common;

use caviar_protocol::jobs::{HistoryStatus, JobStatus, TriggerKind};
use common::{Harness, hold, node};
use serde_json::{Value, json};
use uuid::Uuid;

async fn harness() -> Harness {
    Harness::new(|r| caviar_nodes::register_flow_and_human_nodes(r).unwrap()).await
}

/// A workflow ending with the evaluated `output`.
async fn returns(h: &Harness, name: &str, output: Value) -> Uuid {
    let end = node("out", "end", json!({ "output": output }), &[]);
    h.workflow(name, &[], vec![end]).await
}

/// A workflow whose only step fails.
async fn failing(h: &Harness) -> Uuid {
    let fields = json!({ "eval_expressions": true, "fields": { "x": "to_cents('oops')" } });
    h.workflow("failing", &[], vec![node("calc", "transform", fields, &[])])
        .await
}

async fn invoke(h: &Harness, name: &str, input: Value) -> Uuid {
    h.workflow(name, &[], vec![node("call", "invoke_workflow", input, &[])])
        .await
}

async fn failure(h: &Harness, job: Uuid) -> String {
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::Failed);
    live.last_error.unwrap()
}

#[tokio::test]
async fn returns_the_output_of_the_sub_workflow() {
    let h = harness().await;
    let child = h
        .workflow(
            "cents",
            &[],
            vec![node(
                "calc",
                "transform",
                json!({ "fields": { "cents": "{{to_cents($input.x)}}" } }),
                &[],
            )],
        )
        .await;
    let parent = h
        .workflow(
            "parent",
            &[],
            vec![
                node(
                    "call",
                    "invoke_workflow",
                    json!({ "workflow_id": child.to_string(), "input": { "x": "{{$input.n}}" } }),
                    &[("ok", "done")],
                ),
                node(
                    "done",
                    "end",
                    json!({ "output": { "value": "{{call.output.cents}}", "job": "{{call.job_id}}" } }),
                    &[],
                ),
            ],
        )
        .await;
    let job = h
        .engine
        .trigger_manual(parent, &common::rr(json!({ "n": "0.42" })))
        .await
        .unwrap()
        .id;
    // One step: the parent starts its only child and waits.
    assert!(h.engine.tick_at(chrono::Utc::now()).await.unwrap());
    assert_eq!(h.status(job).await, JobStatus::WaitingChildren);
    h.engine.run_until_idle().await.unwrap();

    let children = h.history_of(child).await;
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].status, HistoryStatus::Completed);
    assert_eq!(children[0].trigger_kind, TriggerKind::SubJob);
    assert_eq!(children[0].parent.as_ref().unwrap().parent_job_id, job);
    assert_eq!(
        h.output(job).await,
        json!({ "value": 42, "job": children[0].id.to_string() })
    );
}

#[tokio::test]
async fn input_and_output_keep_their_shape() {
    let h = harness().await;
    let echo = returns(&h, "echo", json!("{{$input}}")).await;
    for (input, expected) in [
        (json!([1, 2, 3]), json!([1, 2, 3])),
        (json!("text"), json!("text")),
        (json!(7), json!(7)),
        (json!({ "a": { "b": 1 } }), json!({ "a": { "b": 1 } })),
        // Nothing to pass: an empty map.
        (Value::Null, json!({})),
    ] {
        let mut call = json!({ "workflow_id": echo.to_string() });
        if !input.is_null() {
            call["input"] = input;
        }
        let parent = invoke(&h, "parent", call).await;
        let job = h.run(parent, json!({})).await;
        assert_eq!(h.output(job).await["output"], expected);
    }
}

#[tokio::test]
async fn a_failed_sub_workflow_fails_the_step() {
    let h = harness().await;
    let child = failing(&h).await;
    let call = json!({ "workflow_id": child.to_string() });
    let parent = invoke(&h, "parent", call.clone()).await;
    let job = h.run(parent, json!({})).await;
    let error = failure(&h, job).await;
    assert!(error.starts_with("sub-workflow failed: "), "{error}");
    // The trace keeps which job failed.
    let trace: Value = serde_json::from_str(&h.live(job).await.trace_json).unwrap();
    let output = &trace[1]["output"];
    assert_eq!(output["output"], Value::Null);
    assert!(output["job_id"].as_str().unwrap().parse::<Uuid>().is_ok());

    let parent = h
        .workflow(
            "recovers",
            &[],
            vec![
                node("call", "invoke_workflow", call, &[("on_error", "done")]),
                node("done", "end", json!({ "output": "recovered" }), &[]),
            ],
        )
        .await;
    let job = h.run(parent, json!({})).await;
    assert_eq!(h.output(job).await, json!("recovered"));
}

#[tokio::test]
async fn a_cancelled_sub_workflow_fails_the_step() {
    let h = harness().await;
    let child = h.workflow("held", &[], vec![hold("wait")]).await;
    let parent = invoke(&h, "parent", json!({ "workflow_id": child.to_string() })).await;
    let job = h.run(parent, json!({})).await;
    assert_eq!(h.status(job).await, JobStatus::WaitingChildren);
    let jobs = h.jobs.list(&Default::default()).await.unwrap();
    let kid = jobs.iter().find(|j| j.parent.is_some()).unwrap();
    h.engine.cancel(kid.id).await.unwrap();
    h.engine.run_until_idle().await.unwrap();
    let error = failure(&h, job).await;
    assert!(error.starts_with("sub-workflow cancelled: "), "{error}");
}

#[tokio::test]
async fn cycles_are_rejected() {
    let h = harness().await;
    // A → A
    let own = json!({ "workflow_id": "{{$job.workflow_id}}" });
    let a = invoke(&h, "a", own).await;
    let job = h.run(a, json!({})).await;
    assert!(failure(&h, job).await.contains("loop"));
    assert!(h.history_of(a).await.is_empty());

    // A → B → A
    let b = invoke(&h, "b", json!({ "workflow_id": "{{$input.back_to}}" })).await;
    let a = invoke(
        &h,
        "a2",
        json!({ "workflow_id": b.to_string(), "input": { "back_to": "{{$job.workflow_id}}" } }),
    )
    .await;
    let job = h.run(a, json!({})).await;
    let error = failure(&h, job).await;
    assert!(
        error.starts_with("sub-workflow failed") && error.contains("loop"),
        "{error}"
    );

    let missing = json!({ "workflow_id": Uuid::now_v7().to_string() });
    let wf = invoke(&h, "missing", missing).await;
    let job = h.run(wf, json!({})).await;
    assert!(failure(&h, job).await.contains("not found"));
}

#[tokio::test]
async fn nesting_is_bounded() {
    let h = harness().await;
    h.set_config(json!({ "engine": { "max_event_depth": 2 } }))
        .await;
    let d = returns(&h, "d", json!("deep")).await;
    let c = invoke(&h, "c", json!({ "workflow_id": d.to_string() })).await;
    let b = invoke(&h, "b", json!({ "workflow_id": c.to_string() })).await;
    let a = invoke(&h, "a", json!({ "workflow_id": b.to_string() })).await;
    // B → C → D is two levels, A → B → C → D is three.
    let job = h.run(b, json!({})).await;
    assert_eq!(h.output(job).await["output"]["output"], "deep");
    let job = h.run(a, json!({})).await;
    let error = failure(&h, job).await;
    assert!(
        error.contains("sub-job chain too deep (more than 2 levels, engine.max_event_depth)"),
        "{error}"
    );
}
