//! Verifies that every starter workflow JSON documented in `docs/workflows/README.md`
//! deserializes as `WorkflowInput` and passes static DAG validation cleanly.

mod common;

use caviar_core::events::EventCatalog;
use caviar_core::workflow::{WorkflowDefinition, validate_workflow};
use caviar_nodes::build_default_registry;
use caviar_protocol::workflows::WorkflowInput;

fn extract_json_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut in_json = false;
    let mut current = String::new();
    for line in markdown.lines() {
        if !in_json && line.trim() == "```json" {
            in_json = true;
            current.clear();
        } else if in_json && line.trim() == "```" {
            in_json = false;
            blocks.push(std::mem::take(&mut current));
        } else if in_json {
            current.push_str(line);
            current.push('\n');
        }
    }
    blocks
}

#[test]
fn documented_starter_workflows_are_valid() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/workflows/README.md");
    let doc = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    let blocks = extract_json_blocks(&doc);
    assert_eq!(
        blocks.len(),
        6,
        "expected 6 workflow JSON examples in docs/workflows/README.md"
    );

    let registry = build_default_registry(common::http()).expect("registry builds");
    let catalog = EventCatalog::new();

    for (index, raw) in blocks.iter().enumerate() {
        let input: WorkflowInput = serde_json::from_str(raw)
            .unwrap_or_else(|e| panic!("workflow example #{index} is invalid JSON: {e}"));
        let definition: WorkflowDefinition = serde_json::to_value(&input.definition)
            .and_then(serde_json::from_value)
            .unwrap_or_else(|e| panic!("workflow `{}` definition failed: {e}", input.name));
        let issues = validate_workflow(
            &definition,
            input.cron.as_deref(),
            &input.subscribed_events,
            &registry,
            &catalog,
        );
        assert!(
            issues.is_ok(),
            "workflow `{}` failed validation: {:?}",
            input.name,
            issues.unwrap_err()
        );
    }
}
