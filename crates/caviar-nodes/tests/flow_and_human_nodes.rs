mod common;

use caviar_protocol::jobs::JobStatus;
use common::{Harness, node};
use serde_json::{Value, json};

async fn harness() -> Harness {
    Harness::new(|r| caviar_nodes::register_flow_and_human_nodes(r).unwrap()).await
}

fn end(id: &str, output: Value) -> caviar_core::workflow::WorkflowNode {
    node(id, "end", json!({ "output": output }), &[])
}

// 1
#[tokio::test]
async fn switch_routes_by_expression() {
    let h = harness().await;
    let wf = h
        .workflow(
            "router",
            &[],
            vec![
                node("start", "start", json!({}), &[("ok", "route")]),
                node(
                    "route",
                    "switch",
                    json!({ "cases": [
                        { "key": "pdf", "label": "PDF", "expr": "$action == \"parse_pdf\"" },
                        { "key": "big", "expr": "{{ $amount > 100 }}" },
                    ] }),
                    &[
                        ("pdf", "pdf_end"),
                        ("big", "big_end"),
                        ("default", "fallback"),
                    ],
                ),
                end("pdf_end", json!({ "route": "pdf" })),
                end(
                    "big_end",
                    json!({ "route": "big", "amount": "{{$amount}}" }),
                ),
                node("fallback", "end", json!({}), &[]),
            ],
        )
        .await;

    let job = h
        .run(wf, json!({ "action": "parse_pdf", "amount": 500 }))
        .await;
    assert_eq!(
        h.output(job).await,
        json!({ "route": "pdf" }),
        "first match wins"
    );
    assert_eq!(h.branch(job, "route").await, "pdf");

    let job = h.run(wf, json!({ "action": "other", "amount": 500 })).await;
    assert_eq!(
        h.output(job).await,
        json!({ "route": "big", "amount": 500 })
    );

    // Missing fields make cases false; `end` without output passes the switch value on.
    let job = h.run(wf, json!({ "note": "nothing to see" })).await;
    assert_eq!(h.branch(job, "route").await, "default");
    assert_eq!(h.output(job).await, json!({ "note": "nothing to see" }));

    // Cases that cannot use null are false; other type errors still fail the node.
    let strict = h
        .workflow(
            "null-safe router",
            &[],
            vec![
                node(
                    "route",
                    "switch",
                    json!({ "cases": [
                        { "key": "big", "expr": "$amount > 10" },
                        { "key": "edp", "expr": "contains(lower($vendor), \"edp\")" },
                        { "key": "flag", "expr": "$urgent" },
                        { "key": "code", "expr": "contains($input.code, \"x\")" },
                    ] }),
                    &[("default", "fallback")],
                ),
                node("fallback", "end", json!({}), &[]),
            ],
        )
        .await;
    let job = h.run(strict, json!({})).await;
    assert_eq!(h.branch(job, "route").await, "default");
    let job = h.run(strict, json!({ "code": 42 })).await;
    let error = h.live(job).await.last_error.unwrap();
    assert!(error.contains("case `code`: type error"), "{error}");

    // A wired branch that is not a declared case fails validation.
    let bad = h
        .workflow(
            "bad router",
            &[],
            vec![
                node(
                    "route",
                    "switch",
                    json!({ "cases": [{ "key": "a", "expr": "true" }] }),
                    &[("b", "x")],
                ),
                end("x", json!({})),
            ],
        )
        .await;
    assert!(
        h.engine
            .trigger_manual(bad, &common::rr(json!({})))
            .await
            .is_err()
    );
}

// 2
#[tokio::test]
async fn emit_event_single_multi_split_and_empty() {
    let h = harness().await;
    let one = h
        .workflow(
            "one",
            &["custom.one"],
            vec![node("s", "start", json!({}), &[])],
        )
        .await;
    let two = h
        .workflow(
            "two",
            &["custom.two"],
            vec![node("s", "start", json!({}), &[])],
        )
        .await;
    let items = h
        .workflow(
            "items",
            &["custom.item"],
            vec![node("s", "start", json!({}), &[])],
        )
        .await;
    let emitter = |events: Value, data: Value, split: bool| {
        vec![
            node(
                "emit",
                "emit_event",
                json!({ "events": events, "data": data, "split_array": split, "context": { "batch": "{{$input.batch}}" } }),
                &[("ok", "done"), ("empty", "done")],
            ),
            node("done", "end", json!({}), &[]),
        ]
    };

    let single = h
        .workflow(
            "single",
            &[],
            emitter(json!("custom.one"), json!({ "x": "{{$input.x}}" }), false),
        )
        .await;
    let job = h.run(single, json!({ "x": 1, "batch": "-" })).await;
    assert_eq!(h.output(job).await, json!({ "emitted_count": 1 }));
    let heard = h.history_of(one).await;
    assert_eq!(heard.len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(&heard[0].output_json).unwrap(),
        json!({ "x": 1 })
    );

    let multi = h
        .workflow(
            "multi",
            &[],
            emitter(json!(["custom.one", "custom.two"]), json!({}), false),
        )
        .await;
    let job = h.run(multi, json!({ "batch": "-" })).await;
    assert_eq!(h.output(job).await, json!({ "emitted_count": 2 }));
    assert_eq!(
        (h.history_of(one).await.len(), h.history_of(two).await.len()),
        (2, 1)
    );

    let split = h
        .workflow(
            "split",
            &[],
            emitter(json!("custom.item"), json!("{{$input.rows}}"), true),
        )
        .await;
    let job = h
        .run(split, json!({ "rows": ["a", "b", "c"], "batch": "b1" }))
        .await;
    assert_eq!(h.branch(job, "emit").await, "ok");
    assert_eq!(h.output(job).await, json!({ "emitted_count": 3 }));
    let mut payloads: Vec<Value> = h
        .history_of(items)
        .await
        .iter()
        .map(|r| serde_json::from_str(&r.output_json).unwrap())
        .collect();
    payloads.sort_by_key(|p| p["index"].as_i64());
    assert_eq!(
        payloads,
        [
            json!({ "item": "a", "index": 0, "total": 3, "context": { "batch": "b1" } }),
            json!({ "item": "b", "index": 1, "total": 3, "context": { "batch": "b1" } }),
            json!({ "item": "c", "index": 2, "total": 3, "context": { "batch": "b1" } }),
        ]
    );

    let job = h.run(split, json!({ "rows": [], "batch": "b2" })).await;
    assert_eq!(h.branch(job, "emit").await, "empty");
    assert_eq!(h.output(job).await, json!({ "emitted_count": 0 }));
    assert_eq!(h.history_of(items).await.len(), 3);

    // Splitting a non-array and emitting a reserved name fail the job.
    let job = h.run(split, json!({ "rows": "nope", "batch": "b3" })).await;
    assert!(
        h.live(job)
            .await
            .last_error
            .unwrap()
            .contains("needs `data` to be an array")
    );
    let spoof = h
        .workflow(
            "spoof",
            &[],
            emitter(json!("finance.invoice.paid"), json!({}), false),
        )
        .await;
    let job = h.run(spoof, json!({ "batch": "-" })).await;
    assert!(h.live(job).await.last_error.unwrap().contains("reserved"));
}

// 3
#[tokio::test]
async fn deduplicate_single_and_array_modes() {
    let h = harness().await;
    let single = h
        .workflow(
            "single",
            &[],
            vec![
                node(
                    "seen",
                    "deduplicate",
                    json!({ "key": "{{$input.id}}" }),
                    &[("new", "fresh"), ("duplicate", "dup")],
                ),
                end("fresh", json!({ "result": "new", "key": "{{seen.key}}" })),
                end("dup", json!({ "result": "duplicate" })),
            ],
        )
        .await;
    let job = h.run(single, json!({ "id": "msg-1" })).await;
    assert_eq!(
        h.output(job).await,
        json!({ "result": "new", "key": "msg-1" })
    );
    let job = h.run(single, json!({ "id": "msg-1" })).await;
    assert_eq!(h.output(job).await, json!({ "result": "duplicate" }));
    let job = h.run(single, json!({ "id": 42 })).await;
    assert_eq!(h.output(job).await["key"], "42", "numbers are keys too");

    let array = h
        .workflow(
            "rows",
            &[],
            vec![
                node(
                    "filter",
                    "deduplicate",
                    json!({ "items": "{{$input.rows}}", "key_path": "ref", "scope": "bank-import" }),
                    &[("has_new", "out"), ("empty", "out")],
                ),
                node("out", "end", json!({}), &[]),
            ],
        )
        .await;
    let job = h
        .run(array, json!({ "rows": [{ "ref": "a" }, { "ref": "b" }] }))
        .await;
    assert_eq!(h.branch(job, "filter").await, "has_new");
    assert_eq!(h.output(job).await["count"], 2);

    let job = h
        .run(
            array,
            json!({ "rows": [{ "ref": "b", "n": 2 }, { "ref": "c", "n": 3 }] }),
        )
        .await;
    assert_eq!(
        h.output(job).await,
        json!({ "items": [{ "ref": "c", "n": 3 }], "count": 1, "skipped_count": 1 })
    );

    let job = h
        .run(array, json!({ "rows": [{ "ref": "a" }, { "ref": "c" }] }))
        .await;
    assert_eq!(h.branch(job, "filter").await, "empty");
    assert_eq!(
        h.output(job).await,
        json!({ "items": [], "count": 0, "skipped_count": 2 })
    );

    let job = h
        .run(array, json!({ "rows": [{ "ref": "z" }, { "other": 1 }] }))
        .await;
    assert!(
        h.live(job)
            .await
            .last_error
            .unwrap()
            .contains("item 1 has no usable key at `ref`")
    );
}

#[tokio::test]
async fn deduplicate_rejects_an_out_of_range_ttl() {
    let h = harness().await;
    let wf = h
        .workflow(
            "ttl",
            &[],
            vec![
                node(
                    "seen",
                    "deduplicate",
                    json!({ "key": "k", "ttl_secs": "{{$input.ttl}}" }),
                    &[("new", "done"), ("duplicate", "done")],
                ),
                node("done", "end", json!({}), &[]),
            ],
        )
        .await;
    // Too large for a duration, and too large to add to the current time.
    for ttl in [i64::MAX, i64::MAX / 1000] {
        let job = h.run(wf, json!({ "ttl": ttl })).await;
        assert_eq!(h.status(job).await, JobStatus::Failed);
        assert!(
            h.live(job)
                .await
                .last_error
                .unwrap()
                .contains("`ttl_secs` is too large")
        );
    }
    let job = h.run(wf, json!({ "ttl": 60 })).await;
    assert_eq!(h.branch(job, "seen").await, "new");
}

// 4
#[tokio::test]
async fn delay_waits_then_continues() {
    let h = harness().await;
    let wf = h
        .workflow(
            "wait",
            &[],
            vec![
                node("start", "start", json!({}), &[("ok", "nap")]),
                node(
                    "nap",
                    "delay",
                    json!({ "duration_secs": "{{$secs}}" }),
                    &[("ok", "done")],
                ),
                node("done", "end", json!({}), &[]),
            ],
        )
        .await;
    let job = h.run(wf, json!({ "secs": 3600, "keep": "me" })).await;
    let waiting = h.live(job).await;
    assert_eq!(waiting.status, JobStatus::WaitingTime);
    let wake = waiting.next_run_at.unwrap();
    let delta = wake - chrono::Utc::now();
    assert!(delta > chrono::TimeDelta::minutes(59) && delta <= chrono::TimeDelta::minutes(60));
    assert!(!h.engine.tick_at(chrono::Utc::now()).await.unwrap());
    assert!(h.engine.tick_at(wake).await.unwrap());
    h.engine.run_until_idle().await.unwrap();
    assert_eq!(h.output(job).await, json!({ "secs": 3600, "keep": "me" }));

    let past = h
        .workflow(
            "until",
            &[],
            vec![
                node(
                    "nap",
                    "delay",
                    json!({ "until": "2001-01-01T00:00:00Z" }),
                    &[("ok", "done")],
                ),
                end("done", json!({ "woke": true })),
            ],
        )
        .await;
    let job = h.run(past, json!({})).await;
    assert_eq!(h.output(job).await, json!({ "woke": true }));

    let job = h.run(wf, json!({ "secs": -5 })).await;
    assert_eq!(h.status(job).await, JobStatus::Failed);
}

// 5
#[tokio::test]
async fn transform_templates_and_expressions() {
    let h = harness().await;
    let wf = h
        .workflow(
            "shape",
            &[],
            vec![
                node("start", "start", json!({}), &[("ok", "calc")]),
                node(
                    "calc",
                    "transform",
                    json!({ "eval_expressions": true, "fields": {
                        "amount_cents": "to_cents($price)",
                        "label": "{{$name}} ({{$input.price}})",
                        "upper": "upper($name)",
                        "fixed": 5,
                    } }),
                    &[("ok", "plain")],
                ),
                node("plain", "transform", json!({ "fields": { "cents": "{{$amount_cents}}", "raw": "to_cents($price)" } }), &[]),
            ],
        )
        .await;
    let job = h.run(wf, json!({ "price": "19.99", "name": "Lamp" })).await;
    // Without eval_expressions, strings are templates; plain text stays text.
    assert_eq!(
        h.output(job).await,
        json!({ "cents": 1999, "raw": "to_cents($price)" })
    );
    let trace: Vec<Value> = serde_json::from_str(&h.history(job).await.trace_json).unwrap();
    assert_eq!(trace.len(), 3);

    let calc_only = h
        .workflow(
            "calc",
            &[],
            vec![node(
                "calc",
                "transform",
                json!({ "eval_expressions": true, "fields": {
                    "amount_cents": "to_cents($input.price)", "label": "{{$input.name}}!", "fixed": 5,
                } }),
                &[],
            )],
        )
        .await;
    let job = h
        .run(calc_only, json!({ "price": "19.99", "name": "Lamp" }))
        .await;
    assert_eq!(
        h.output(job).await,
        json!({ "amount_cents": 1999, "label": "Lamp!", "fixed": 5 })
    );

    let job = h
        .run(calc_only, json!({ "price": "abc", "name": "x" }))
        .await;
    assert!(
        h.live(job)
            .await
            .last_error
            .unwrap()
            .contains("field `amount_cents`")
    );
}

#[tokio::test]
async fn transform_outputs_null_for_missing_fields() {
    let h = harness().await;
    for (eval, missing) in [(true, "$nope.deep"), (false, "{{$nope.deep}}")] {
        let wf = h
            .workflow(
                &format!("optional {eval}"),
                &[],
                vec![node(
                    "shape",
                    "transform",
                    json!({ "eval_expressions": eval, "fields": {
                        "gone": missing,
                        "skipped": "{{not_run.value}}",
                        "text": "Tracking: {{$nope}}",
                    } }),
                    &[],
                )],
            )
            .await;
        let job = h.run(wf, json!({ "other": 1 })).await;
        assert_eq!(
            h.output(job).await,
            json!({ "gone": null, "skipped": null, "text": "Tracking: " })
        );
    }
}

/// Output of a single `transform` or `merge` run with `input` as the previous output.
async fn after_start(h: &Harness, key: &str, config: Value, input: Value) -> Result<Value, String> {
    let nodes = vec![
        node("start", "start", json!({}), &[("ok", "step")]),
        node("step", key, config, &[]),
    ];
    let wf = h.workflow(key, &[], nodes).await;
    let job = h.run(wf, input).await;
    match h.jobs.get(job).await.unwrap() {
        Some(live) => Err(live.last_error.unwrap()),
        None => Ok(h.output(job).await),
    }
}

#[tokio::test]
async fn transform_passes_base_through() {
    let h = harness().await;
    let input = json!({ "vendor": "EDP", "total": "19.99", "nested": { "a": 1 }, "gone": null });

    // `fields` override and add keys; the rest of `base` stays.
    let config =
        json!({ "base": "{{$}}", "fields": { "vendor": "{{lower($vendor)}}", "extra": 5 } });
    assert_eq!(
        after_start(&h, "transform", config, input.clone()).await,
        Ok(
            json!({ "vendor": "edp", "total": "19.99", "nested": { "a": 1 }, "gone": null, "extra": 5 })
        )
    );

    // An expression `base`, unwrapping `parsed` when there is one.
    let config = json!({ "eval_expressions": true, "base": "$parsed ?? $",
                         "fields": { "cents": "to_cents($parsed.total ?? $total)" } });
    for input in [
        json!({ "total": "1.50" }),
        json!({ "parsed": { "total": "1.50" } }),
    ] {
        assert_eq!(
            after_start(&h, "transform", config.clone(), input).await,
            Ok(json!({ "total": "1.50", "cents": 150 }))
        );
    }

    // A literal map is resolved recursively.
    let config = json!({ "base": { "v": "{{$vendor}}" }, "fields": { "w": 1 } });
    assert_eq!(
        after_start(&h, "transform", config, input.clone()).await,
        Ok(json!({ "v": "EDP", "w": 1 }))
    );

    // Without overrides, any value passes through.
    let input = json!({ "map": { "a": 1 }, "list": [1, 2], "text": "x", "number": 7 });
    for key in ["map", "list", "text", "number"] {
        let base = format!("{{{{$.{key}}}}}");
        for config in [
            json!({ "base": base }),
            json!({ "base": base, "fields": {} }),
        ] {
            assert_eq!(
                after_start(&h, "transform", config, input.clone()).await,
                Ok(input[key].clone())
            );
        }
    }

    // Only a map can take fields, and something has to be configured.
    for base in ["{{$list}}", "{{$text}}", "{{$missing}}"] {
        let config = json!({ "base": base, "fields": { "a": 1 } });
        let error = after_start(&h, "transform", config, input.clone())
            .await
            .unwrap_err();
        assert!(error.contains("`base` must resolve to a map"), "{error}");
    }
    for config in [json!({}), json!({ "base": " " })] {
        let wf = h
            .workflow("empty", &[], vec![node("step", "transform", config, &[])])
            .await;
        let error = h.engine.trigger_manual(wf, &common::rr(json!({}))).await;
        let error = format!("{:?}", error.unwrap_err());
        assert!(error.contains("requires `base` or `fields`"), "{error}");
    }
    let config = json!({ "eval_expressions": true, "base": "to_cents($text)" });
    let error = after_start(&h, "transform", config, input)
        .await
        .unwrap_err();
    assert!(error.contains("base: "), "{error}");
}

#[tokio::test]
async fn merge_converges_branches() {
    let h = harness().await;
    // Path A leaves an LLM-like `{ parsed: … }`, path B the fields themselves.
    let converging = |merge: Value, output: &str| {
        vec![
            node("start", "start", json!({}), &[("ok", "route")]),
            node(
                "route",
                "switch",
                json!({ "cases": [{ "key": "a", "expr": "$path == \"a\"" }] }),
                &[("a", "path_a"), ("default", "path_b")],
            ),
            node(
                "path_a",
                "transform",
                json!({ "fields": { "parsed": { "provider": "from a" } } }),
                &[("ok", "merge")],
            ),
            node(
                "path_b",
                "transform",
                json!({ "fields": { "provider": "from b" } }),
                &[("ok", "merge")],
            ),
            node("merge", "merge", merge, &[("ok", "between")]),
            node(
                "between",
                "transform",
                json!({ "fields": {} }),
                &[("ok", "end")],
            ),
            end("end", json!(output)),
        ]
    };

    // By default the previous output is passed on as it is, whichever path ran.
    for config in [
        json!({}),
        json!({ "value": null }),
        json!({ "value": "  " }),
    ] {
        let wf = h
            .workflow("default", &[], converging(config, "{{merge}}"))
            .await;
        let job = h.run(wf, json!({ "path": "a" })).await;
        assert_eq!(
            h.output(job).await,
            json!({ "parsed": { "provider": "from a" } })
        );
        let job = h.run(wf, json!({ "path": "b" })).await;
        assert_eq!(h.output(job).await, json!({ "provider": "from b" }));
    }

    // An explicit value unifies both shapes.
    let unified = converging(json!({ "value": "{{$parsed ?? $}}" }), "{{merge.provider}}");
    let wf = h.workflow("unified", &[], unified).await;
    for (path, provider) in [("a", "from a"), ("b", "from b")] {
        let job = h.run(wf, json!({ "path": path })).await;
        assert_eq!(h.output(job).await, json!(provider));
        assert_eq!(h.branch(job, "merge").await, "ok");
    }
}

#[tokio::test]
async fn merge_passes_any_value() {
    let h = harness().await;
    let input = json!({ "list": [1, { "a": 2 }], "number": 7, "flag": false });
    for (value, expected) in [
        (json!("{{$list}}"), json!([1, { "a": 2 }])),
        (json!("{{$number}}"), json!(7)),
        (json!("{{$flag}}"), json!(false)),
        // A value that resolves to null does not fall back to `$`.
        (json!("{{$missing}}"), json!(null)),
        (json!({ "n": "{{$number}}" }), json!({ "n": 7 })),
    ] {
        let config = json!({ "value": value });
        assert_eq!(
            after_start(&h, "merge", config, input.clone()).await,
            Ok(expected)
        );
    }
    let config = json!({ "value": "{{to_cents($list)}}" });
    let error = after_start(&h, "merge", config, input).await.unwrap_err();
    assert!(error.contains("field `value`: "), "{error}");
}

#[tokio::test]
async fn null_inputs_fail_only_when_required() {
    let h = harness().await;
    let input = json!({ "events": "custom.x", "data": "{{$nope}}", "split_array": "{{$nope}}" });
    let optional = h
        .workflow(
            "optional null",
            &[],
            vec![node("emit", "emit_event", input, &[])],
        )
        .await;
    let job = h.run(optional, json!({})).await;
    assert_eq!(h.output(job).await, json!({ "emitted_count": 1 }));

    let input = json!({ "events": "{{$nope}}" });
    let required = h
        .workflow(
            "required null",
            &[],
            vec![node("emit", "emit_event", input, &[])],
        )
        .await;
    let job = h.run(required, json!({})).await;
    assert_eq!(h.status(job).await, JobStatus::Failed);
    let error = h.live(job).await.last_error.unwrap();
    assert!(
        error.contains("required input `events` is missing or null"),
        "{error}"
    );
}

// 6
#[tokio::test]
async fn human_nodes_pause_and_resume() {
    let h = harness().await;

    // await_validation
    let wf = h
        .workflow(
            "approve",
            &[],
            vec![
                node(
                    "check",
                    "await_validation",
                    json!({ "title": "Pay {{$input.provider}}?", "message": "Check the amount",
                            "links": [{ "label": "PDF", "url": "/api/v1/files/x" }],
                            "details": { "amount_cents": 4599 } }),
                    &[("approved", "yes"), ("rejected", "no")],
                ),
                node("yes", "end", json!({}), &[]),
                node("no", "end", json!({}), &[]),
            ],
        )
        .await;
    let job = h.run(wf, json!({ "provider": "EDP" })).await;
    let prompt = h.prompt(job).await;
    assert_eq!(
        (prompt["kind"].as_str(), prompt["title"].as_str()),
        (Some("validation"), Some("Pay EDP?"))
    );
    assert_eq!(prompt["links"][0]["label"], "PDF");
    h.resume(job, json!({ "approved": "maybe" })).await;
    assert_eq!(
        h.prompt(job).await["details"]["error"],
        "`approved` must be true or false"
    );
    assert_eq!(h.prompt(job).await["details"]["amount_cents"], 4599);
    h.resume(job, json!({ "approved": true })).await;
    assert_eq!(h.branch(job, "check").await, "approved");
    assert_eq!(h.output(job).await, json!({ "approved": true, "note": "" }));

    let job = h.run(wf, json!({ "provider": "EDP" })).await;
    h.resume(job, json!({ "approved": false, "note": "wrong amount" }))
        .await;
    assert_eq!(h.branch(job, "check").await, "rejected");
    assert_eq!(h.output(job).await["note"], "wrong amount");

    // await_input
    let wf = h
        .workflow(
            "form",
            &[],
            vec![
                node(
                    "ask",
                    "await_input",
                    json!({ "title": "Details", "message": "Fill in", "fields": [
                        { "name": "amount", "label": "Amount", "field_type": "number", "required": true },
                        { "name": "kind", "label": "Kind", "field_type": "select", "required": true, "options": ["energy", "water"] },
                        { "name": "urgent", "label": "Urgent", "field_type": "bool", "default": false },
                        { "name": "note", "label": "Note", "field_type": "text" },
                    ] }),
                    &[("submitted", "done"), ("cancelled", "stop")],
                ),
                node("done", "end", json!({}), &[]),
                end("stop", json!({ "cancelled": true })),
            ],
        )
        .await;
    let job = h.run(wf, json!({})).await;
    let prompt = h.prompt(job).await;
    assert_eq!(prompt["kind"], "input");
    assert_eq!(prompt["fields"].as_array().unwrap().len(), 4);
    h.resume(
        job,
        json!({ "values": { "amount": "12.5", "kind": "gas" } }),
    )
    .await;
    assert_eq!(
        h.prompt(job).await["details"]["error"],
        "`kind` must be one of: energy, water"
    );
    h.resume(job, json!({ "values": { "kind": "water" } }))
        .await;
    assert_eq!(
        h.prompt(job).await["details"]["error"],
        "`amount` is required"
    );
    h.resume(
        job,
        json!({ "values": { "amount": "12.5", "kind": "water", "urgent": "true", "note": 7 } }),
    )
    .await;
    assert_eq!(
        h.output(job).await,
        json!({ "amount": 12.5, "kind": "water", "urgent": true, "note": "7" })
    );
    let job = h.run(wf, json!({})).await;
    h.resume(job, json!({ "values": { "amount": 3, "kind": "energy" } }))
        .await;
    assert_eq!(
        h.output(job).await,
        json!({ "amount": 3, "kind": "energy", "urgent": false, "note": null })
    );
    let job = h.run(wf, json!({})).await;
    h.resume(job, json!({ "cancelled": true })).await;
    assert_eq!(h.output(job).await, json!({ "cancelled": true }));

    // file_upload
    let wf = h
        .workflow(
            "upload",
            &[],
            vec![
                node(
                    "upload",
                    "file_upload",
                    json!({ "title": "Upload invoice", "message": "PDF only", "accepted_extensions": ["PDF", ".csv"] }),
                    &[("uploaded", "done")],
                ),
                node("done", "end", json!({}), &[]),
            ],
        )
        .await;
    let job = h.run(wf, json!({})).await;
    let prompt = h.prompt(job).await;
    assert_eq!(prompt["accepted_extensions"], json!([".pdf", ".csv"]));
    assert_eq!(prompt["allow_multiple_files"], false);

    let ws = h.workspaces.open_job(job);
    ws.write_bytes("uploads/invoice.pdf", b"%PDF-1.4 synthetic")
        .await
        .unwrap();
    ws.write_bytes("uploads/photo.png", b"png").await.unwrap();
    let file = |name: &str| json!({ "filename": name, "rel_path": format!("uploads/{name}"), "size_bytes": 18 });

    h.resume(job, json!({ "files": [file("photo.png")] })).await;
    assert!(
        h.prompt(job).await["details"]["error"]
            .as_str()
            .unwrap()
            .contains("not an accepted file type")
    );
    h.resume(job, json!({ "files": [file("missing.pdf")] }))
        .await;
    assert!(
        h.prompt(job).await["details"]["error"]
            .as_str()
            .unwrap()
            .contains("not in the job workspace")
    );
    h.resume(
        job,
        json!({ "files": [file("invoice.pdf"), file("invoice.pdf")] }),
    )
    .await;
    assert_eq!(
        h.prompt(job).await["details"]["error"],
        "only one file may be uploaded"
    );
    h.resume(
        job,
        json!({ "files": [{ "filename": "x.pdf", "rel_path": "../escape.pdf", "size_bytes": 1 }] }),
    )
    .await;
    assert!(
        h.prompt(job).await["details"]["error"]
            .as_str()
            .unwrap()
            .contains("not in the job workspace")
    );

    h.resume(job, json!({ "files": [file("invoice.pdf")] }))
        .await;
    assert_eq!(h.branch(job, "upload").await, "uploaded");
    assert_eq!(
        h.output(job).await,
        json!({ "files": [file("invoice.pdf")] })
    );
}

#[tokio::test]
async fn await_input_date_and_datetime_fields() {
    let h = harness().await;
    h.set_config(json!({ "general": { "timezone": "Europe/Lisbon" } }))
        .await;
    let form = async |name: &str, fields: Value| {
        h.workflow(
            name,
            &[],
            vec![
                node(
                    "ask",
                    "await_input",
                    json!({ "title": "When", "message": "Pick", "fields": fields }),
                    &[("submitted", "done")],
                ),
                node("done", "end", json!({}), &[]),
            ],
        )
        .await
    };
    let wf = form(
        "dates",
        json!([
            { "name": "day", "label": "Day", "field_type": "date", "required": true },
            { "name": "at", "label": "At", "field_type": "datetime" },
        ]),
    )
    .await;

    // Accepted formats come out in the configured timezone (UTC+1 in June).
    for (day, at, out_day, out_at) in [
        (
            json!("2026-12-22"),
            json!("2026-06-15T14:30"),
            "2026-12-22",
            json!("2026-06-15T14:30:00+01:00"),
        ),
        (
            json!("2026-06-15T23:30:00Z"),
            json!("2026-06-15T14:30:45"),
            "2026-06-16",
            json!("2026-06-15T14:30:45+01:00"),
        ),
        (
            json!(" 2026-12-22 "),
            json!("2026-12-22T14:30:00.750-05:00"),
            "2026-12-22",
            json!("2026-12-22T19:30:00+00:00"),
        ),
        // Clocks go back: the earlier of the two 01:30s.
        (
            json!("2026-10-25"),
            json!("2026-10-25T01:30"),
            "2026-10-25",
            json!("2026-10-25T01:30:00+01:00"),
        ),
        (json!("2026-12-22"), json!(""), "2026-12-22", Value::Null),
    ] {
        let job = h.run(wf, json!({})).await;
        h.resume(job, json!({ "values": { "day": day, "at": at } }))
            .await;
        assert_eq!(h.output(job).await, json!({ "day": out_day, "at": out_at }));
    }

    // Anything else asks again.
    let job = h.run(wf, json!({})).await;
    let bad_day = "`day` must be a date (YYYY-MM-DD)";
    let bad_at = "`at` must be a datetime (YYYY-MM-DDTHH:MM or RFC 3339)";
    for (values, error) in [
        (json!({ "day": "22/12/2026" }), bad_day),
        (json!({ "day": 20261222 }), bad_day),
        (json!({ "day": "2026-02-30" }), bad_day),
        (json!({ "day": "2026-12-22", "at": "not-a-date" }), bad_at),
        (json!({ "day": "2026-12-22", "at": "2026-12-22" }), bad_at),
        // Clocks go forward: 01:30 does not exist.
        (
            json!({ "day": "2026-12-22", "at": "2026-03-29T01:30" }),
            "`at` is not a valid local datetime in timezone `Europe/Lisbon`",
        ),
        (json!({ "day": " " }), "`day` is required"),
    ] {
        h.resume(job, json!({ "values": values })).await;
        assert_eq!(h.prompt(job).await["details"]["error"], error);
    }

    // Defaults reach the form in the configured timezone and are used for blank answers.
    let wf = form(
        "date defaults",
        json!([
            { "name": "day", "label": "Day", "field_type": "date", "default": "{{$input.at}}" },
            { "name": "at", "label": "At", "field_type": "datetime", "default": "{{$input.at}}" },
            { "name": "current", "label": "Now", "field_type": "datetime", "default": "{{now()}}" },
            { "name": "blank", "label": "Blank", "field_type": "date", "default": " " },
        ]),
    )
    .await;
    let job = h.run(wf, json!({ "at": "2026-06-15T23:30:10Z" })).await;
    let prompt = h.prompt(job).await;
    let default = |i: usize| prompt["fields"][i]["default"].clone();
    assert_eq!(default(0), "2026-06-16");
    assert_eq!(default(1), "2026-06-16T00:30:10+01:00");
    let current = default(2).as_str().unwrap().to_owned();
    assert_eq!(current.len(), "2026-06-16T00:30:10+01:00".len());
    assert_eq!(default(3), Value::Null);
    h.resume(
        job,
        json!({ "values": { "day": "", "current": current.as_str() } }),
    )
    .await;
    assert_eq!(
        h.output(job).await,
        json!({ "day": "2026-06-16", "at": "2026-06-16T00:30:10+01:00", "current": current, "blank": null })
    );

    // An invalid default does not stop the prompt; it is reported when submitted.
    let job = h.run(wf, json!({ "at": "soon" })).await;
    assert_eq!(h.prompt(job).await["fields"][0]["default"], "soon");
    h.resume(job, json!({ "values": {} })).await;
    assert_eq!(h.prompt(job).await["details"]["error"], bad_day);
}
