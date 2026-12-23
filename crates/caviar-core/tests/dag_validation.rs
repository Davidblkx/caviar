//! Static workflow validation against a registry of lightweight mock nodes.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use caviar_core::events::EventCatalog;
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType, NodeOutcome,
    NodeRegistry,
};
use caviar_core::workflow::{
    NodeUiPosition, WorkflowDefinition, WorkflowNode, WorkflowRecord, audit_workflows_on_startup,
    validate_workflow,
};
use caviar_protocol::workflows::{ValidationIssue, WorkflowStatus};
use caviar_storage::workflows::WorkflowRepo;
use rr_value::{RRValue, rr_value};
use uuid::Uuid;

/// Mock node with fixed inputs and branches; `switch` derives branches from `cases`.
struct Mock {
    key: &'static str,
    inputs: Vec<NodeField>,
    branches: Vec<&'static str>,
}

#[async_trait]
impl Node for Mock {
    fn key(&self) -> &'static str {
        self.key
    }
    fn name(&self) -> &'static str {
        self.key
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "mock"
    }
    fn inputs(&self) -> Vec<NodeField> {
        self.inputs.clone()
    }
    fn branches(&self, input: &RRValue) -> Vec<NodeBranch> {
        if self.key == "switch" {
            let mut out: Vec<NodeBranch> = input
                .get("cases")
                .and_then(RRValue::as_array)
                .into_iter()
                .flatten()
                .filter_map(|c| c.get("key").and_then(RRValue::as_str))
                .map(|k| NodeBranch::new(k, k, "case"))
                .collect();
            out.push(NodeBranch::new("default", "Default", "no case matched"));
            return out;
        }
        self.branches
            .iter()
            .map(|b| NodeBranch::new(b, b, ""))
            .collect()
    }
    async fn run(&self, _: &NodeContext, input: RRValue) -> NodeOutcome {
        NodeOutcome::next("ok", input)
    }
}

fn registry() -> NodeRegistry {
    let mut registry = NodeRegistry::new();
    let mock = |key, inputs, branches| {
        Arc::new(Mock {
            key,
            inputs,
            branches,
        }) as Arc<dyn Node>
    };
    registry
        .register(mock("start", vec![], vec!["ok"]))
        .unwrap();
    registry.register(mock("end", vec![], vec![])).unwrap();
    registry
        .register(mock("transform", vec![], vec!["ok"]))
        .unwrap();
    registry
        .register(mock(
            "task",
            vec![
                NodeField::required("text", NodeFieldType::String, "required text"),
                NodeField::required("mode", NodeFieldType::String, "has a default")
                    .with_default("fast"),
            ],
            vec!["ok", "empty"],
        ))
        .unwrap();
    registry
        .register(mock(
            "switch",
            vec![NodeField::required("cases", NodeFieldType::Array, "cases")],
            vec![],
        ))
        .unwrap();
    registry
}

fn node(id: &str, key: &str, input: RRValue, branches: &[(&str, &str)]) -> (String, WorkflowNode) {
    (
        id.to_owned(),
        WorkflowNode {
            id: id.into(),
            label: id.into(),
            node_key: key.into(),
            input,
            branches: branches
                .iter()
                .map(|(b, t)| (b.to_string(), t.to_string()))
                .collect(),
            retry_override: None,
            ui: NodeUiPosition::default(),
            output_type_id: None,
        },
    )
}

fn task(id: &str, branches: &[(&str, &str)]) -> (String, WorkflowNode) {
    node(
        id,
        "task",
        rr_value!({ text: "{{$input.subject ?? \"\"}}" }),
        branches,
    )
}

fn def(nodes: Vec<(String, WorkflowNode)>) -> WorkflowDefinition {
    WorkflowDefinition {
        entry_node_id: None,
        nodes: nodes.into_iter().collect::<BTreeMap<_, _>>(),
    }
}

fn validate(definition: &WorkflowDefinition) -> Result<String, Vec<ValidationIssue>> {
    validate_workflow(definition, None, &[], &registry(), &EventCatalog::new())
}

fn issues_for(definition: &WorkflowDefinition) -> Vec<ValidationIssue> {
    validate(definition).expect_err("expected validation issues")
}

fn has_issue(issues: &[ValidationIssue], node: Option<&str>, field_prefix: &str) -> bool {
    issues.iter().any(|i| {
        i.node_id.as_deref() == node
            && i.field
                .as_deref()
                .unwrap_or_default()
                .starts_with(field_prefix)
    })
}

fn switch(id: &str, branches: &[(&str, &str)]) -> (String, WorkflowNode) {
    node(
        id,
        "switch",
        rr_value!({ cases: [
            { key: "big", label: "Big", expr: "$amount > 100" },
            { key: "small", label: "Small", expr: "$amount <= 100" },
        ] }),
        branches,
    )
}

#[test]
fn valid_dags_pass() {
    // Implicit entry and end: a -> b -> c.
    let linear = def(vec![
        task("a", &[("ok", "b")]),
        task("b", &[("ok", "c")]),
        task("c", &[]),
    ]);
    assert_eq!(validate(&linear).unwrap(), "a");

    // Explicit start/end with switch branching and an on_error handler.
    let branching = def(vec![
        node("begin", "start", rr_value!({}), &[("ok", "route")]),
        switch(
            "route",
            &[("big", "review"), ("small", "done"), ("default", "done")],
        ),
        task("review", &[("ok", "done"), ("on_error", "fallback")]),
        task("fallback", &[]),
        node("done", "end", rr_value!({}), &[]),
    ]);
    assert_eq!(validate(&branching).unwrap(), "begin");

    // Diamond: two paths joining is still a DAG.
    let diamond = def(vec![
        switch("s", &[("big", "x"), ("small", "y")]),
        task("x", &[("ok", "z")]),
        task("y", &[("ok", "z")]),
        task("z", &[]),
    ]);
    assert_eq!(validate(&diamond).unwrap(), "s");
}

#[test]
fn cycles_and_self_loops_fail() {
    let cycle = def(vec![
        task("start_here", &[("ok", "a")]),
        task("a", &[("ok", "b")]),
        task("b", &[("ok", "a")]),
    ]);
    let issues = issues_for(&cycle);
    assert!(
        issues
            .iter()
            .any(|i| i.message.contains("cycles") && i.message.contains("a, b"))
    );

    let self_loop = def(vec![task("a", &[("ok", "a")])]);
    let issues = issues_for(&self_loop);
    assert!(has_issue(&issues, Some("a"), "branches.ok"));
    assert!(issues.iter().any(|i| i.message.contains("cycles")));
}

#[test]
fn transform_needs_base_or_fields() {
    let issues = |input: RRValue| {
        validate(&def(vec![node("t", "transform", input, &[])]))
            .err()
            .unwrap_or_default()
    };
    for input in [
        rr_value!({}),
        rr_value!({ base: RRValue::None, fields: RRValue::None }),
        rr_value!({ base: "  ", eval_expressions: true }),
    ] {
        assert!(has_issue(&issues(input), Some("t"), "input"));
    }
    for fields in [rr_value!("{{$}}"), rr_value!([1])] {
        let found = issues(rr_value!({ base: "{{$}}", fields: fields }));
        assert!(has_issue(&found, Some("t"), "input.fields"));
    }
    for input in [
        rr_value!({ base: "{{$}}" }),
        rr_value!({ base: [1, 2] }),
        rr_value!({ fields: {} }),
        rr_value!({ base: "{{$}}", fields: { a: 1 } }),
    ] {
        assert_eq!(issues(input), vec![]);
    }
}

#[test]
fn targeted_issues() {
    // Unknown node type.
    let issues = issues_for(&def(vec![node("a", "teleport", rr_value!({}), &[])]));
    assert!(has_issue(&issues, Some("a"), "node_key"));

    // Unknown branch key and missing branch target.
    let issues = issues_for(&def(vec![
        task("a", &[("maybe", "b"), ("ok", "ghost")]),
        task("b", &[]),
    ]));
    assert!(has_issue(&issues, Some("a"), "branches.maybe"));
    assert!(has_issue(&issues, Some("a"), "branches.ok"));

    // Missing required input (a defaulted one is fine), and null counts as missing.
    let issues = issues_for(&def(vec![node(
        "a",
        "task",
        rr_value!({ text: RRValue::None }),
        &[],
    )]));
    assert!(has_issue(&issues, Some("a"), "input.text"));
    assert!(!has_issue(&issues, Some("a"), "input.mode"));

    // Invalid switch expression, duplicate and reserved case keys.
    let bad_switch = node(
        "s",
        "switch",
        rr_value!({ cases: [
            { key: "a", expr: "$amount >" },
            { key: "a", expr: "true" },
            { key: "default", expr: "true" },
        ] }),
        &[],
    );
    let issues = issues_for(&def(vec![bad_switch]));
    assert!(has_issue(&issues, Some("s"), "input.cases.0.expr"));
    assert!(
        issues
            .iter()
            .any(|i| i.message.contains("duplicate case key"))
    );
    assert!(issues.iter().any(|i| i.message.contains("reserved")));

    // Invalid template.
    let issues = issues_for(&def(vec![node(
        "a",
        "task",
        rr_value!({ text: "{{$input.x" }),
        &[],
    )]));
    assert!(has_issue(&issues, Some("a"), "input"));

    // Invalid id / mismatched key.
    let mut bad_id = task("1bad", &[]);
    bad_id.1.id = "other".into();
    let issues = issues_for(&def(vec![bad_id]));
    assert!(
        issues
            .iter()
            .filter(|i| i.field.as_deref() == Some("id"))
            .count()
            == 2
    );

    // Invalid 5-field cron and unknown reserved subscription.
    let ok = def(vec![task("a", &[])]);
    let issues = validate_workflow(
        &ok,
        Some("0 0 9 * * 1"),
        &[
            "system.nonexistent".into(),
            "custom.fine".into(),
            " ".into(),
        ],
        &registry(),
        &EventCatalog::new(),
    )
    .unwrap_err();
    assert!(has_issue(&issues, None, "cron"));
    assert!(has_issue(&issues, None, "subscribed_events.0"));
    assert!(!has_issue(&issues, None, "subscribed_events.1"));
    assert!(has_issue(&issues, None, "subscribed_events.2"));
    assert!(
        validate_workflow(
            &ok,
            Some("*/5 * * * *"),
            &["system.job.failed".into()],
            &registry(),
            &EventCatalog::new()
        )
        .is_ok()
    );

    // Empty workflow.
    let issues = issues_for(&def(vec![]));
    assert!(issues.iter().any(|i| i.message.contains("no nodes")));
}

#[test]
fn entry_resolution() {
    let mut two_roots = def(vec![
        task("a", &[("ok", "c")]),
        task("b", &[("ok", "c")]),
        task("c", &[]),
    ]);
    let issues = issues_for(&two_roots);
    assert!(issues.iter().any(|i| i.message.contains("ambiguous entry")));

    two_roots.entry_node_id = Some("b".into());
    assert_eq!(validate(&two_roots).unwrap(), "b");

    two_roots.entry_node_id = Some("ghost".into());
    assert!(has_issue(&issues_for(&two_roots), None, "entry_node_id"));

    let two_starts = def(vec![
        node("s1", "start", rr_value!({}), &[("ok", "t")]),
        node("s2", "start", rr_value!({}), &[("ok", "t")]),
        task("t", &[]),
    ]);
    assert!(
        issues_for(&two_starts)
            .iter()
            .any(|i| i.message.contains("only one `start`"))
    );
}

#[tokio::test]
async fn startup_audit_invalidates_broken_active_workflows() {
    let pool = caviar_storage::connect_in_memory().await.unwrap();
    let repo = WorkflowRepo::new(pool);
    let now = caviar_storage::time::now();
    let record = |name: &str, status, definition| WorkflowRecord {
        id: Uuid::now_v7(),
        name: name.into(),
        description: String::new(),
        status,
        validation_errors: vec![],
        cron: None,
        subscribed_events: vec![],
        input_type_id: None,
        folder_id: None,
        definition,
        created_at: now,
        updated_at: now,
    };

    let good = record("good", WorkflowStatus::Active, def(vec![task("a", &[])]));
    // Was valid when saved, but `teleport` no longer exists after an "upgrade".
    let broken = record(
        "broken",
        WorkflowStatus::Active,
        def(vec![node("a", "teleport", rr_value!({}), &[])]),
    );
    // Drafts are never touched.
    let draft = record(
        "draft",
        WorkflowStatus::Inactive,
        def(vec![node("a", "teleport", rr_value!({}), &[])]),
    );
    for wf in [&good, &broken, &draft] {
        repo.create(&wf.to_row().unwrap()).await.unwrap();
    }

    let changed = audit_workflows_on_startup(&repo, &registry(), &EventCatalog::new())
        .await
        .unwrap();
    assert_eq!(changed, 1);

    let load = |id| {
        let repo = repo.clone();
        async move { WorkflowRecord::from_row(repo.get(id).await.unwrap().unwrap()).unwrap() }
    };
    assert_eq!(load(good.id).await.status, WorkflowStatus::Active);
    let broken = load(broken.id).await;
    assert_eq!(broken.status, WorkflowStatus::Invalid);
    assert!(has_issue(&broken.validation_errors, Some("a"), "node_key"));
    assert_eq!(load(draft.id).await.status, WorkflowStatus::Inactive);
}
