//! End-to-end tests for Studio debugging: breakpoints, hot-swap edits, input preview,
//! `bypass_dedup`, `suppress_events`, human-prompt isolation, and zero-history cleanup.

mod common;

use std::collections::{HashMap, HashSet};

use caviar_core::debug::DebugState;
use caviar_core::engine::NodeTraceEntry;
use caviar_core::interpolate::StoredNodeResult;
use caviar_core::workflow::{WorkflowDefinition, WorkflowNode};
use caviar_nodes::{register_domain_nodes, register_flow_and_human_nodes};
use caviar_protocol::debug::DebugAdvanceAction;
use caviar_protocol::jobs::JobStatus;
use caviar_storage::dedup::DedupRepo;
use caviar_storage::jobs::{HistoryFilter, JobFilter};
use common::{Harness, node, rr};
use serde_json::json;

fn register_all(r: &mut caviar_core::node::NodeRegistry) {
    register_flow_and_human_nodes(r).unwrap();
    register_domain_nodes(r).unwrap();
}

fn def(entry: &str, nodes: Vec<WorkflowNode>) -> WorkflowDefinition {
    WorkflowDefinition {
        entry_node_id: Some(entry.into()),
        nodes: nodes.into_iter().map(|n| (n.id.clone(), n)).collect(),
    }
}

#[tokio::test]
async fn breakpoint_pauses_hotswaps_previews_reruns_and_leaves_no_history() {
    let h = Harness::new(register_all).await;
    let wf = h
        .workflow(
            "debug-flow",
            &[],
            vec![
                node("start", "start", json!({}), &[("ok", "t1")]),
                node(
                    "t1",
                    "transform",
                    json!({
                        "eval_expressions": true,
                        "fields": {
                            "vendor": "$vendor",
                            "cents": "to_cents($amount)"
                        }
                    }),
                    &[],
                ),
            ],
        )
        .await;

    let debug = DebugState {
        breakpoints: HashSet::from(["t1".into()]),
        step_mode: false,
        bypass_dedup: true,
        suppress_events: true,
        paused_node_id: None,
        suppressed_events: Vec::new(),
    };
    let job = h
        .engine
        .start_debug(
            wf,
            None,
            &rr(json!({ "vendor": "Acme", "amount": 25 })),
            &debug,
        )
        .await
        .unwrap();
    // Write a workspace file to verify workspace stays alive while paused and is deleted on stop.
    h.workspaces
        .open_job(job.id)
        .write_bytes("sample.txt", b"hello")
        .await
        .unwrap();

    h.engine.run_until_idle().await.unwrap();

    // Paused after t1, hidden from operational job list and history.
    let paused = h.jobs.get(job.id).await.unwrap().unwrap();
    assert_eq!(paused.status, JobStatus::DebugPaused);
    assert_eq!(paused.current_node_id, "t1");
    assert!(h.jobs.list(&JobFilter::default()).await.unwrap().is_empty());
    assert!(
        h.jobs
            .list_history(&HistoryFilter::default())
            .await
            .unwrap()
            .is_empty()
    );

    let results: HashMap<String, StoredNodeResult> =
        serde_json::from_str(&paused.results_json).unwrap();
    assert_eq!(
        serde_json::to_value(&results["t1"].value).unwrap(),
        json!({ "vendor": "Acme", "cents": 2500 })
    );

    // Hot-swap: add a downstream transform `t2` and a `switch` `sw` while paused!
    let updated_def = def(
        "start",
        vec![
            node("start", "start", json!({}), &[("ok", "t1")]),
            node(
                "t1",
                "transform",
                json!({
                    "eval_expressions": true,
                    "fields": { "vendor": "$vendor", "cents": "to_cents($amount)" }
                }),
                &[("ok", "t2")],
            ),
            node(
                "t2",
                "transform",
                json!({
                    "fields": { "summary": "{{t1.vendor}} owes {{$cents}}" }
                }),
                &[("ok", "sw")],
            ),
            node(
                "sw",
                "switch",
                json!({
                    "cases": [
                        { "key": "big", "expr": "$cents >= 2000" },
                        { "key": "small", "expr": "$cents < 2000" }
                    ]
                }),
                &[],
            ),
        ],
    );

    // Preview next node (`t2`) resolves templates against live `results`.
    let preview = h
        .engine
        .debug_preview(job.id, Some(updated_def.clone()), None)
        .await
        .unwrap();
    assert_eq!(preview.node_id.as_deref(), Some("t2"));
    assert_eq!(preview.branch.as_deref(), Some("ok"));
    assert_eq!(preview.error, None);
    assert_eq!(
        preview.resolved_input,
        Some(json!({
            "eval_expressions": false,
            "fields": { "summary": "Acme owes 2500" }
        }))
    );

    // Preview switch explicitly too.
    let sw_preview = h
        .engine
        .debug_preview(job.id, Some(updated_def.clone()), Some("sw".into()))
        .await
        .unwrap();
    assert_eq!(sw_preview.node_id.as_deref(), Some("sw"));
    assert_eq!(
        sw_preview.resolved_input.unwrap()["matched_branch"],
        json!("big")
    );

    // `transform` with a base and `merge` preview what they will output.
    let preview = async |key: &str, input: serde_json::Value| {
        let mut definition = updated_def.clone();
        let step = definition.nodes.get_mut("t2").unwrap();
        step.node_key = key.into();
        step.input = rr(input);
        let preview = h
            .engine
            .debug_preview(job.id, Some(definition), Some("t2".into()))
            .await
            .unwrap();
        preview
            .resolved_input
            .ok_or(preview.error.unwrap_or_default())
    };
    let whole = json!({ "vendor": "Acme", "cents": 2500 });
    assert_eq!(
        preview("transform", json!({ "base": "{{$parsed ?? $}}" })).await,
        Ok(json!({ "eval_expressions": false, "base": whole }))
    );
    assert_eq!(
        preview(
            "transform",
            json!({ "eval_expressions": true, "base": "$", "fields": { "vendor": "lower($vendor)" } })
        )
        .await,
        Ok(json!({ "eval_expressions": true, "base": whole, "fields": { "vendor": "acme" } }))
    );
    for (input, expected) in [
        (json!({}), "requires `base` or `fields`"),
        (
            json!({ "base": "{{$}}", "fields": [1] }),
            "`fields` must be a map",
        ),
        (
            json!({ "base": "{{$cents}}", "fields": { "a": 1 } }),
            "`base` must resolve to a map",
        ),
    ] {
        let error = preview("transform", input).await.unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    for (input, expected) in [
        (json!({}), whole.clone()),
        (json!({ "value": "" }), whole.clone()),
        (json!({ "value": "{{$parsed ?? $cents}}" }), json!(2500)),
        (json!({ "value": "{{$parsed}}" }), json!(null)),
    ] {
        assert_eq!(
            preview("merge", input).await,
            Ok(json!({ "value": expected }))
        );
    }

    // Missing fields preview as they run: null in `transform`, false in `switch`.
    let mut missing_def = updated_def.clone();
    missing_def.nodes.get_mut("t2").unwrap().input = rr(json!({
        "eval_expressions": true,
        "fields": { "gone": "$nope.x", "text": "[{{$nope}}]" }
    }));
    missing_def.nodes.get_mut("sw").unwrap().input = rr(json!({
        "cases": [
            { "key": "big", "expr": "$nope > 10" },
            { "key": "bad", "expr": "contains(42, \"x\")" }
        ]
    }));
    let preview = h
        .engine
        .debug_preview(job.id, Some(missing_def.clone()), Some("t2".into()))
        .await
        .unwrap();
    assert_eq!(
        preview.resolved_input.unwrap()["fields"],
        json!({ "gone": null, "text": "[]" })
    );
    let preview = h
        .engine
        .debug_preview(job.id, Some(missing_def), Some("sw".into()))
        .await
        .unwrap()
        .resolved_input
        .unwrap();
    assert_eq!(preview["matched_branch"], json!("default"));
    assert_eq!(preview["cases"][0]["error"], json!(null));
    assert!(preview["cases"][1]["error"].is_string());

    // Step forward with hot-swapped definition: runs ONLY t2 (not start or t1 again).
    h.engine
        .debug_advance(
            job.id,
            DebugAdvanceAction::Step,
            Some(updated_def.clone()),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();

    let after_t2 = h.jobs.get(job.id).await.unwrap().unwrap();
    assert_eq!(after_t2.status, JobStatus::DebugPaused);
    assert_eq!(after_t2.current_node_id, "t2");
    let trace: Vec<NodeTraceEntry> = serde_json::from_str(&after_t2.trace_json).unwrap();
    let trace_ids: Vec<&str> = trace.iter().map(|t| t.node_id.as_str()).collect();
    assert_eq!(trace_ids, ["start", "t1", "t2"]);

    // Edit t2's template and click Re-run current node -> only t2 runs again.
    let mut edited_t2_def = updated_def.clone();
    edited_t2_def.nodes.get_mut("t2").unwrap().input = rr(json!({
        "fields": { "summary": "UPDATED {{t1.vendor}}={{$cents}}" }
    }));
    h.engine
        .debug_advance(
            job.id,
            DebugAdvanceAction::RerunCurrent,
            Some(edited_t2_def),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();

    let after_rerun = h.jobs.get(job.id).await.unwrap().unwrap();
    assert_eq!(after_rerun.status, JobStatus::DebugPaused);
    assert_eq!(after_rerun.current_node_id, "t2");
    let results2: HashMap<String, StoredNodeResult> =
        serde_json::from_str(&after_rerun.results_json).unwrap();
    assert_eq!(
        serde_json::to_value(&results2["t2"].value).unwrap(),
        json!({ "summary": "UPDATED Acme=2500" })
    );
    let trace2: Vec<NodeTraceEntry> = serde_json::from_str(&after_rerun.trace_json).unwrap();
    let trace2_ids: Vec<&str> = trace2.iter().map(|t| t.node_id.as_str()).collect();
    assert_eq!(trace2_ids, ["start", "t1", "t2", "t2"]);

    // Stop debug deletes job + workspace and leaves zero history rows.
    assert!(
        !h.workspaces
            .open_job(job.id)
            .list_files()
            .await
            .unwrap()
            .is_empty()
    );
    h.engine.stop_debug(job.id).await.unwrap();
    assert!(h.jobs.get(job.id).await.unwrap().is_none());
    assert!(
        h.jobs
            .list_history(&HistoryFilter::default())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        h.workspaces
            .open_job(job.id)
            .list_files()
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn bypass_dedup_skips_dedup_keys_table() {
    let h = Harness::new(register_all).await;
    let dedup_repo = DedupRepo::new(h.db.clone());
    // Seed an already-seen key in scope "inbox".
    dedup_repo
        .check_and_insert("inbox", "msg-1", None, None, caviar_storage::time::now())
        .await
        .unwrap();

    let wf = h
        .workflow(
            "dedup-wf",
            &[],
            vec![
                node(
                    "d1",
                    "deduplicate",
                    json!({ "scope": "inbox", "key": "msg-1" }),
                    &[("new", "d2")],
                ),
                node(
                    "d2",
                    "deduplicate",
                    json!({
                        "scope": "inbox",
                        "items": [
                            { "id": "msg-1" },
                            { "id": "msg-2" }
                        ],
                        "key_path": "id"
                    }),
                    &[],
                ),
            ],
        )
        .await;

    let debug = DebugState {
        bypass_dedup: true,
        ..DebugState::default()
    };
    let job = h
        .engine
        .start_debug(wf, None, &rr(json!({})), &debug)
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();

    let paused = h.jobs.get(job.id).await.unwrap().unwrap();
    assert_eq!(paused.status, JobStatus::DebugPaused);
    assert_eq!(paused.current_node_id, "d2");
    let results: HashMap<String, StoredNodeResult> =
        serde_json::from_str(&paused.results_json).unwrap();
    assert_eq!(results["d1"].branch, "new");
    assert_eq!(results["d2"].branch, "has_new");
    assert_eq!(
        serde_json::to_value(&results["d2"].value).unwrap()["count"],
        json!(2)
    );
    // `msg-2` must NOT have been inserted into `dedup_keys`.
    let remaining = dedup_repo.list(Some("inbox"), 10, 0).await.unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].key, "msg-1");
}

#[tokio::test]
async fn suppress_events_records_events_and_blocks_downstream_workflows() {
    let h = Harness::new(register_all).await;
    // Subscriber workflow listening to both custom.ping and finance.invoice.created.
    let _sub = h
        .workflow(
            "listener",
            &["custom.ping", "finance.invoice.created"],
            vec![node("s", "start", json!({}), &[])],
        )
        .await;
    let emitter = h
        .workflow(
            "emitter",
            &[],
            vec![
                node(
                    "emit",
                    "emit_event",
                    json!({ "events": "custom.ping", "data": { "hello": "world" } }),
                    &[("ok", "inv")],
                ),
                node(
                    "inv",
                    "finance_create_invoice",
                    json!({
                        "provider": "Debug Corp",
                        "amount_cents": 1250,
                        "currency": "EUR",
                        "invoice_date": "2026-05-01"
                    }),
                    &[],
                ),
            ],
        )
        .await;

    let debug = DebugState {
        suppress_events: true,
        ..DebugState::default()
    };
    let job = h
        .engine
        .start_debug(emitter, None, &rr(json!({})), &debug)
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();

    // No operational jobs spawned or archived for the listener workflow.
    assert!(h.jobs.list(&JobFilter::default()).await.unwrap().is_empty());
    assert!(
        h.jobs
            .list_history(&HistoryFilter::default())
            .await
            .unwrap()
            .is_empty()
    );

    // Custom event was captured in suppressed_events.
    let paused = h.jobs.get(job.id).await.unwrap().unwrap();
    let state: DebugState =
        serde_json::from_str(paused.debug_state_json.as_deref().unwrap()).unwrap();
    assert_eq!(state.suppressed_events.len(), 1);
    assert_eq!(state.suppressed_events[0].node_id, "emit");
    assert_eq!(state.suppressed_events[0].name, "custom.ping");
    assert_eq!(state.suppressed_events[0].data, json!({ "hello": "world" }));
}

#[tokio::test]
async fn debug_waiting_user_is_isolated_from_action_needed_and_resumes_inline() {
    let h = Harness::new(register_all).await;
    let _alert = h
        .workflow(
            "alert-listener",
            &["system.job.waiting_user"],
            vec![node("s", "start", json!({}), &[])],
        )
        .await;
    let wf = h
        .workflow(
            "human-debug",
            &[],
            vec![
                node(
                    "ask",
                    "await_validation",
                    json!({ "title": "Confirm?", "message": "Check output" }),
                    &[("approved", "done")],
                ),
                node(
                    "done",
                    "transform",
                    json!({ "fields": { "ok": true } }),
                    &[],
                ),
            ],
        )
        .await;

    let job = h
        .engine
        .start_debug(wf, None, &rr(json!({})), &DebugState::default())
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();

    let waiting = h.jobs.get(job.id).await.unwrap().unwrap();
    assert_eq!(waiting.status, JobStatus::WaitingUser);
    assert_eq!(h.jobs.count_waiting_user().await.unwrap(), 0);
    assert!(h.jobs.list(&JobFilter::default()).await.unwrap().is_empty());
    assert!(
        h.jobs
            .list_history(&HistoryFilter::default())
            .await
            .unwrap()
            .is_empty()
    );

    // Resume inline just like the Studio DebugPanel will.
    h.engine
        .resume(
            job.id,
            &rr(json!({ "approved": true, "note": "looks good" })),
        )
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();

    let paused = h.jobs.get(job.id).await.unwrap().unwrap();
    assert_eq!(paused.status, JobStatus::DebugPaused);
    assert_eq!(paused.current_node_id, "done");
}

#[tokio::test]
async fn time_functions_use_the_configured_timezone_in_runs_and_previews() {
    let h = Harness::new(register_all).await;
    h.set_config(json!({ "general": { "timezone": "Asia/Kolkata" } }))
        .await;
    let fields = json!({ "fields": { "clock": "{{now()}}" } });
    let wf = h
        .workflow("clock", &[], vec![node("t1", "transform", fields, &[])])
        .await;
    let debug = DebugState {
        breakpoints: HashSet::from(["t1".into()]),
        step_mode: false,
        bypass_dedup: true,
        suppress_events: true,
        paused_node_id: None,
        suppressed_events: Vec::new(),
    };
    let job = h
        .engine
        .start_debug(wf, None, &rr(json!({})), &debug)
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();

    let ran = h.live_result(job.id, "t1").await;
    let preview = h
        .engine
        .debug_preview(job.id, None, Some("t1".into()))
        .await
        .unwrap();
    let previewed = preview.resolved_input.unwrap()["fields"].clone();
    for output in [ran, previewed] {
        let clock = output["clock"].as_str().unwrap();
        assert!(clock.ends_with("+05:30"), "{clock}");
    }
}
