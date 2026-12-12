//! `for_each`: durable child jobs, ordered collection, error policies, cycles and
//! cancellation.

mod common;

use caviar_protocol::jobs::{HistoryStatus, JobStatus, RetryMode, TriggerKind};
use common::{Harness, hold, node};
use serde_json::{Value, json};
use uuid::Uuid;

async fn harness() -> Harness {
    Harness::new(|r| caviar_nodes::register_flow_and_human_nodes(r).unwrap()).await
}

/// Child workflow: `{ cents: to_cents($input.item), index }` (fails for a non-amount).
async fn cents_workflow(h: &Harness) -> Uuid {
    h.workflow(
        "cents",
        &[],
        vec![node(
            "calc",
            "transform",
            json!({ "eval_expressions": true,
                    "fields": { "cents": "to_cents($input.item)", "index": "$input.index" } }),
            &[],
        )],
    )
    .await
}

async fn parent(h: &Harness, input: Value, branches: &[(&str, &str)]) -> Uuid {
    let mut nodes = vec![node("each", "for_each", input, branches)];
    if branches.iter().any(|(_, t)| *t == "done") {
        nodes.push(node("done", "end", json!({}), &[]));
    }
    h.workflow("parent", &[], nodes).await
}

async fn children(h: &Harness, workflow_id: Uuid) -> Vec<caviar_storage::jobs::HistoryRecord> {
    let mut list = h.history_of(workflow_id).await;
    list.sort_by_key(|r| r.parent.as_ref().map(|p| p.item_index));
    list
}

#[tokio::test]
async fn empty_array_finishes_at_once() {
    let h = harness().await;
    let child = cents_workflow(&h).await;
    let wf = parent(
        &h,
        json!({ "items": "{{$input.items}}", "workflow_id": child.to_string() }),
        &[],
    )
    .await;
    let job = h.run(wf, json!({ "items": [] })).await;
    assert_eq!(
        h.output(job).await,
        json!({ "results": [], "errors": [], "total": 0, "succeeded": 0, "failed": 0 })
    );
    assert!(h.history_of(child).await.is_empty());
}

#[tokio::test]
async fn children_run_and_results_are_collected_in_order() {
    let h = harness().await;
    let child = cents_workflow(&h).await;
    let wf = parent(
        &h,
        json!({ "items": "{{$input.items}}", "workflow_id": child.to_string(),
                "context": { "currency": "EUR" } }),
        &[],
    )
    .await;
    let job = h
        .engine
        .trigger_manual(wf, &common::rr(json!({ "items": ["1", "2.5", "3"] })))
        .await
        .unwrap()
        .id;
    // One step: the parent spawns its children and waits.
    assert!(h.engine.tick_at(chrono::Utc::now()).await.unwrap());
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::WaitingChildren);
    assert_eq!(live.child_error_policy.as_deref(), Some("fail_fast"));
    let pending = h.jobs.list(&Default::default()).await.unwrap();
    let kids: Vec<_> = pending.iter().filter(|j| j.parent.is_some()).collect();
    assert_eq!(kids.len(), 3);
    for kid in &kids {
        assert_eq!(kid.trigger_kind, TriggerKind::SubJob);
        assert_eq!(kid.correlation_id, live.correlation_id);
        assert_eq!(kid.event_depth, 1);
        assert_eq!(kid.ancestor_workflow_ids, vec![wf]);
        let link = kid.parent.as_ref().unwrap();
        assert_eq!(
            (link.parent_job_id, link.parent_node_id.as_str()),
            (job, "each")
        );
        let input: Value = serde_json::from_str(&kid.input_json).unwrap();
        assert_eq!(input["total"], 3);
        assert_eq!(input["currency"], "EUR");
    }

    h.engine.run_until_idle().await.unwrap();
    assert_eq!(
        h.output(job).await,
        json!({
            "results": [{ "cents": 100, "index": 0 }, { "cents": 250, "index": 1 }, { "cents": 300, "index": 2 }],
            "errors": [], "total": 3, "succeeded": 3, "failed": 0
        })
    );
    let trace: Vec<Value> = serde_json::from_str(&h.history(job).await.trace_json).unwrap();
    let outcomes: Vec<&str> = trace
        .iter()
        .map(|t| t["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(outcomes, ["waiting_children", "next"]);
    let kids = children(&h, child).await;
    assert_eq!(kids.len(), 3);
    assert!(kids.iter().all(|k| k.status == HistoryStatus::Completed));
    assert_eq!(kids[2].parent.as_ref().unwrap().item_index, 2);
}

#[tokio::test]
async fn fail_fast_cancels_the_rest_and_fails_the_step() {
    let h = harness().await;
    let child = cents_workflow(&h).await;
    let input = json!({ "items": "{{$input.items}}", "workflow_id": child.to_string() });
    let wf = parent(&h, input.clone(), &[]).await;
    let job = h.run(wf, json!({ "items": ["1", "oops", "3", "4"] })).await;
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::Failed);
    let error = live.last_error.unwrap();
    assert!(error.contains("child job #1 failed"), "{error}");
    assert!(live.child_batch_id.is_none());

    // The first child completed, the second is in the dead-letter queue, the rest were
    // cancelled before they ran.
    let archived = children(&h, child).await;
    let statuses: Vec<_> = archived.iter().map(|k| k.status).collect();
    assert_eq!(
        statuses,
        [
            HistoryStatus::Completed,
            HistoryStatus::Cancelled,
            HistoryStatus::Cancelled
        ]
    );
    let failed_kid = h
        .jobs
        .list(&Default::default())
        .await
        .unwrap()
        .into_iter()
        .find(|j| j.parent.is_some())
        .unwrap();
    assert_eq!(failed_kid.status, JobStatus::Failed);
    assert_eq!(failed_kid.parent.as_ref().unwrap().item_index, 1);

    // Retrying the step spawns a fresh batch: the old children do not count.
    h.engine.retry_failed(job, RetryMode::Step).await.unwrap();
    h.engine.run_until_idle().await.unwrap();
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::Failed);
    assert_eq!(children(&h, child).await.len(), 6);

    // With on_error wired, the step follows it instead.
    let wf = parent(&h, input, &[("on_error", "done")]).await;
    let job = h.run(wf, json!({ "items": ["oops"] })).await;
    let results: Value = serde_json::from_str(&h.history(job).await.results_json).unwrap();
    assert_eq!(results["each"]["branch"], "on_error");
    assert!(
        results["each"]["value"]["error"]
            .as_str()
            .unwrap()
            .contains("child job #0 failed")
    );
}

#[tokio::test]
async fn collect_all_keeps_going_and_reports_errors() {
    let h = harness().await;
    let child = cents_workflow(&h).await;
    let wf = parent(
        &h,
        json!({ "items": "{{$input.items}}", "workflow_id": child.to_string(),
                "on_item_error": "collect_all" }),
        &[],
    )
    .await;
    let job = h.run(wf, json!({ "items": ["1", "oops", "3"] })).await;
    let out = h.output(job).await;
    assert_eq!(
        out["results"],
        json!([{ "cents": 100, "index": 0 }, null, { "cents": 300, "index": 2 }])
    );
    assert_eq!(
        (
            out["total"].clone(),
            out["succeeded"].clone(),
            out["failed"].clone()
        ),
        (json!(3), json!(2), json!(1))
    );
    let errors = out["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["index"], 1);
    assert!(errors[0]["error"].as_str().unwrap().contains("oops"));
    assert!(errors[0]["job_id"].is_string());
}

#[tokio::test]
async fn cycles_are_rejected() {
    let h = harness().await;
    // A → A
    let wf = parent(
        &h,
        json!({ "items": [1], "workflow_id": "{{$job.workflow_id}}" }),
        &[],
    )
    .await;
    let job = h.run(wf, json!({})).await;
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::Failed);
    assert!(live.last_error.unwrap().contains("loop"));
    let trace: Vec<serde_json::Value> = serde_json::from_str(&live.trace_json).unwrap();
    assert_eq!(trace[0]["outcome"], "fail");
    assert!(trace[0]["error"].as_str().unwrap().contains("loop"));

    // A → B → A: B's children would start A again.
    let b = h
        .workflow(
            "b",
            &[],
            vec![node(
                "each",
                "for_each",
                json!({ "items": [1], "workflow_id": "{{$input.a}}" }),
                &[],
            )],
        )
        .await;
    let a = parent(
        &h,
        json!({ "items": [1], "workflow_id": b.to_string(),
                "context": { "a": "{{$job.workflow_id}}" } }),
        &[],
    )
    .await;
    let job = h.run(a, json!({})).await;
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::Failed);
    let error = live.last_error.unwrap();
    assert!(
        error.contains("child job #0 failed") && error.contains("loop"),
        "{error}"
    );

    // A target that does not exist fails the step.
    let wf = parent(
        &h,
        json!({ "items": [1], "workflow_id": Uuid::now_v7().to_string() }),
        &[],
    )
    .await;
    let job = h.run(wf, json!({})).await;
    let live = h.live(job).await;
    assert!(live.last_error.unwrap().contains("not found"));
    let trace: Vec<serde_json::Value> = serde_json::from_str(&live.trace_json).unwrap();
    assert_eq!(trace[0]["outcome"], "fail");
    assert!(trace[0]["error"].as_str().unwrap().contains("not found"));
}

#[tokio::test]
async fn fail_fast_blames_the_manually_cancelled_child() {
    let h = harness().await;
    let child = h.workflow("held", &[], vec![hold("wait")]).await;
    let wf = parent(
        &h,
        json!({ "items": ["first", "second"], "workflow_id": child.to_string() }),
        &[],
    )
    .await;
    let job = h.run(wf, json!({})).await;
    assert_eq!(h.status(job).await, JobStatus::WaitingChildren);
    let second = h
        .jobs
        .list(&Default::default())
        .await
        .unwrap()
        .into_iter()
        .find(|j| j.parent.as_ref().is_some_and(|p| p.item_index == 1))
        .unwrap();
    h.engine.cancel(second.id).await.unwrap();
    h.engine.run_until_idle().await.unwrap();
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::Failed);
    let err = live.last_error.unwrap();
    assert!(
        err.contains("child job #1 failed") && err.contains("cancelled by user"),
        "{err}"
    );
}

#[tokio::test]
async fn cancelling_a_waiting_parent_cancels_its_children() {
    let h = harness().await;
    let child = h.workflow("held", &[], vec![hold("wait")]).await;
    let wf = parent(
        &h,
        json!({ "items": [1, 2], "workflow_id": child.to_string() }),
        &[],
    )
    .await;
    let job = h.run(wf, json!({})).await;
    assert_eq!(h.status(job).await, JobStatus::WaitingChildren);
    let kids: Vec<_> = h
        .jobs
        .list(&Default::default())
        .await
        .unwrap()
        .into_iter()
        .filter(|j| j.parent.is_some())
        .collect();
    assert_eq!(kids.len(), 2);
    assert!(kids.iter().all(|k| k.status == JobStatus::WaitingUser));

    h.engine.cancel(job).await.unwrap();
    assert_eq!(h.history(job).await.status, HistoryStatus::Cancelled);
    let archived = children(&h, child).await;
    assert_eq!(archived.len(), 2);
    assert!(
        archived
            .iter()
            .all(|k| k.status == HistoryStatus::Cancelled)
    );
}

#[tokio::test]
async fn parent_waits_while_a_child_waits_for_a_person() {
    let h = harness().await;
    let child = h.workflow("held", &[], vec![hold("wait")]).await;
    let wf = parent(
        &h,
        json!({ "items": ["x"], "workflow_id": child.to_string(), "item_field": "value" }),
        &[],
    )
    .await;
    let job = h.run(wf, json!({})).await;
    assert_eq!(h.status(job).await, JobStatus::WaitingChildren);
    let kid = h
        .jobs
        .list(&Default::default())
        .await
        .unwrap()
        .into_iter()
        .find(|j| j.parent.is_some())
        .unwrap();
    let input: Value = serde_json::from_str(&kid.input_json).unwrap();
    assert_eq!(input, json!({ "value": "x", "index": 0, "total": 1 }));
    h.resume(kid.id, json!({ "approved": true })).await;
    let out = h.output(job).await;
    assert_eq!(out["succeeded"], 1);
}
