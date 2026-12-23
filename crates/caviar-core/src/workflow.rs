//! Workflow graphs and their static validation.
//!
//! A workflow is a DAG of [`WorkflowNode`]s. Each node runs a registered [`Node`] and wires
//! each of its branches to at most one next node. Drafts with problems can always be saved;
//! only a workflow that passes [`validate_workflow`] may be `active`.
//!
//! [`Node`]: crate::node::Node

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::str::FromStr;

use caviar_protocol::workflows::{ValidationIssue, WorkflowStatus};
use caviar_storage::StorageError;
use caviar_storage::workflows::{WorkflowRepo, WorkflowRow};
use chrono::{DateTime, Utc};
use rr_value::RRValue;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::events::{EventCatalog, is_reserved};
use crate::expr::parse_expr;
use crate::interpolate::validate_template;
use crate::node::{NodeRegistry, ON_ERROR_BRANCH, RetryPolicy};
use crate::transform::{TRANSFORM_NEEDS_INPUT, configured};

/// Node key of the optional explicit entry marker.
pub const START_NODE: &str = "start";
/// Node key of the dynamic branching node, whose case expressions are validated.
pub const SWITCH_NODE: &str = "switch";
/// Node key of the map builder, which needs `base` or `fields`.
pub const TRANSFORM_NODE: &str = "transform";
/// Branch every `switch` has besides its cases.
pub const SWITCH_DEFAULT_BRANCH: &str = "default";

/// A switch case expression, bare (`$a > 1`) or wrapped as a template (`{{ $a > 1 }}`).
pub fn switch_case_expression(expr: &str) -> &str {
    let trimmed = expr.trim();
    trimmed
        .strip_prefix("{{")
        .and_then(|s| s.strip_suffix("}}"))
        .map(str::trim)
        .unwrap_or(trimmed)
}

/// Canvas position of a node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct NodeUiPosition {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowNode {
    /// Unique within the workflow; used in `{{node_id.field}}` references.
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// Registered `Node::key()`.
    pub node_key: String,
    /// Configured inputs, possibly containing `{{ ... }}` templates.
    #[serde(default = "RRValue::empty_map")]
    pub input: RRValue,
    /// Branch key → id of the next node.
    #[serde(default)]
    pub branches: BTreeMap<String, String>,
    #[serde(default)]
    pub retry_override: Option<RetryPolicy>,
    #[serde(default)]
    pub ui: NodeUiPosition,
    /// Complex Type describing this node's output (a hint for Studio and LLM nodes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_type_id: Option<Uuid>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDefinition {
    #[serde(default)]
    pub entry_node_id: Option<String>,
    #[serde(default)]
    pub nodes: BTreeMap<String, WorkflowNode>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowRecord {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub status: WorkflowStatus,
    pub validation_errors: Vec<ValidationIssue>,
    pub cron: Option<String>,
    pub subscribed_events: Vec<String>,
    /// Complex Type of the run input (`$input`).
    pub input_type_id: Option<Uuid>,
    /// Folder the workflow is shown in (`None` = root).
    pub folder_id: Option<Uuid>,
    pub definition: WorkflowDefinition,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl WorkflowRecord {
    pub fn from_row(row: WorkflowRow) -> Result<Self, serde_json::Error> {
        Ok(Self {
            definition: serde_json::from_str(&row.definition_json)?,
            id: row.id,
            name: row.name,
            description: row.description,
            status: row.status,
            validation_errors: row.validation_errors,
            cron: row.cron,
            subscribed_events: row.subscribed_events,
            input_type_id: row.input_type_id,
            folder_id: row.folder_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }

    pub fn to_row(&self) -> Result<WorkflowRow, serde_json::Error> {
        Ok(WorkflowRow {
            id: self.id,
            name: self.name.clone(),
            description: self.description.clone(),
            status: self.status,
            validation_errors: self.validation_errors.clone(),
            cron: self.cron.clone(),
            subscribed_events: self.subscribed_events.clone(),
            input_type_id: self.input_type_id,
            folder_id: self.folder_id,
            definition_json: serde_json::to_string(&self.definition)?,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

impl WorkflowRecord {
    /// Replaces the Complex Types the workflow refers to: its input type, its nodes' output
    /// types and any id inside a node's input (such as an LLM node's `output_type_id`, also
    /// within a template). Types not in `ids` are kept.
    pub fn remap_types(&mut self, ids: &HashMap<Uuid, Uuid>) {
        let remap = |id: Uuid| ids.get(&id).copied().unwrap_or(id);
        self.input_type_id = self.input_type_id.map(remap);
        for node in self.definition.nodes.values_mut() {
            node.output_type_id = node.output_type_id.map(remap);
            remap_ids(&mut node.input, ids);
        }
    }
}

/// Replaces ids found in strings, however deep.
fn remap_ids(value: &mut RRValue, ids: &HashMap<Uuid, Uuid>) {
    match value {
        RRValue::Map(map) => map.values_mut().for_each(|v| remap_ids(v, ids)),
        RRValue::Array(items) => items.iter_mut().for_each(|v| remap_ids(v, ids)),
        _ => {
            let Some(text) = value.as_str() else { return };
            let mut next = text.to_owned();
            for (from, to) in ids {
                next = next.replace(&from.to_string(), &to.to_string());
            }
            if next != text {
                *value = RRValue::from(next);
            }
        }
    }
}

fn is_valid_node_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !matches!(id, "true" | "false" | "null")
}

/// Parses a standard 5-field cron expression (`min hour day-of-month month day-of-week`)
/// or an alias such as `@daily`.
pub fn parse_cron(expr: &str) -> Result<croner::Cron, String> {
    let expr = expr.trim();
    if !expr.starts_with('@') {
        let fields = expr.split_whitespace().count();
        if fields != 5 {
            return Err(format!(
                "expected 5 fields (minute hour day-of-month month day-of-week), found {fields}"
            ));
        }
    }
    croner::Cron::from_str(expr).map_err(|e| e.to_string())
}

/// The node a new job starts at: `entry_node_id` if set, else the single `start` node, else
/// the single node nothing points to.
pub fn resolve_entry(definition: &WorkflowDefinition) -> Result<String, ValidationIssue> {
    if let Some(id) = &definition.entry_node_id {
        return if definition.nodes.contains_key(id) {
            Ok(id.clone())
        } else {
            Err(ValidationIssue::field(
                "entry_node_id",
                format!("entry node `{id}` does not exist"),
            ))
        };
    }
    let starts: Vec<&String> = definition
        .nodes
        .values()
        .filter(|n| n.node_key == START_NODE)
        .map(|n| &n.id)
        .collect();
    match starts.as_slice() {
        [single] => return Ok((*single).clone()),
        [] => {}
        many => {
            return Err(ValidationIssue::workflow(format!(
                "only one `start` node is allowed, found {}",
                many.len()
            )));
        }
    }
    let targets: std::collections::HashSet<&String> = definition
        .nodes
        .values()
        .flat_map(|n| n.branches.values())
        .collect();
    let roots: Vec<&String> = definition
        .nodes
        .keys()
        .filter(|id| !targets.contains(id))
        .collect();
    match roots.as_slice() {
        [single] => Ok((*single).clone()),
        [] => Err(ValidationIssue::workflow(
            "no entry node: every node has an incoming edge",
        )),
        many => Err(ValidationIssue::workflow(format!(
            "ambiguous entry: {} nodes have no incoming edge ({}); add a `start` node or set \
             entry_node_id",
            many.len(),
            many.iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Node ids that are part of a cycle (empty for a DAG), via Kahn's algorithm.
fn nodes_in_cycles(definition: &WorkflowDefinition) -> Vec<String> {
    let mut in_degree: HashMap<&str, usize> =
        definition.nodes.keys().map(|k| (k.as_str(), 0)).collect();
    for node in definition.nodes.values() {
        for target in node.branches.values() {
            if let Some(d) = in_degree.get_mut(target.as_str()) {
                *d += 1;
            }
        }
    }
    let mut queue: VecDeque<&str> = in_degree
        .iter()
        .filter(|(_, d)| **d == 0)
        .map(|(k, _)| *k)
        .collect();
    while let Some(id) = queue.pop_front() {
        for target in definition.nodes[id].branches.values() {
            if let Some(d) = in_degree.get_mut(target.as_str()) {
                *d -= 1;
                if *d == 0 {
                    queue.push_back(target);
                }
            }
        }
    }
    let mut cyclic: Vec<String> = in_degree
        .into_iter()
        .filter(|(_, d)| *d > 0)
        .map(|(k, _)| k.to_owned())
        .collect();
    cyclic.sort();
    cyclic
}

fn validate_switch_cases(node_id: &str, input: &RRValue, issues: &mut Vec<ValidationIssue>) {
    let Some(cases) = input.get("cases") else {
        return; // Reported as a missing required input.
    };
    let Some(cases) = cases.as_array() else {
        issues.push(ValidationIssue::node(
            node_id,
            Some("input.cases"),
            "must be an array",
        ));
        return;
    };
    let mut keys = std::collections::HashSet::new();
    for (i, case) in cases.iter().enumerate() {
        let field = format!("input.cases.{i}");
        let key = case
            .get("key")
            .and_then(RRValue::as_str)
            .unwrap_or_default();
        if key.trim().is_empty() {
            issues.push(ValidationIssue::node(
                node_id,
                Some(&field),
                "case needs a `key`",
            ));
        } else if key == SWITCH_DEFAULT_BRANCH || key == ON_ERROR_BRANCH {
            issues.push(ValidationIssue::node(
                node_id,
                Some(&field),
                format!("case key `{key}` is reserved"),
            ));
        } else if !keys.insert(key) {
            issues.push(ValidationIssue::node(
                node_id,
                Some(&field),
                format!("duplicate case key `{key}`"),
            ));
        }
        match case.get("expr").and_then(RRValue::as_str) {
            Some(expr) => {
                if let Err(e) = parse_expr(switch_case_expression(expr)) {
                    issues.push(ValidationIssue::node(
                        node_id,
                        Some(&format!("{field}.expr")),
                        e.to_string(),
                    ));
                }
            }
            None => issues.push(ValidationIssue::node(
                node_id,
                Some(&format!("{field}.expr")),
                "case needs an `expr` string",
            )),
        }
    }
}

/// Validates a workflow and returns its entry node id, or every problem found.
pub fn validate_workflow(
    definition: &WorkflowDefinition,
    cron: Option<&str>,
    subscribed_events: &[String],
    registry: &NodeRegistry,
    events: &EventCatalog,
) -> Result<String, Vec<ValidationIssue>> {
    let mut issues = Vec::new();

    if definition.nodes.is_empty() {
        issues.push(ValidationIssue::workflow("workflow has no nodes"));
    }

    for (key, node) in &definition.nodes {
        if node.id != *key {
            issues.push(ValidationIssue::node(
                key,
                Some("id"),
                format!("node id `{}` does not match its key `{key}`", node.id),
            ));
        }
        if !is_valid_node_id(key) {
            issues.push(ValidationIssue::node(
                key,
                Some("id"),
                "node ids must start with a letter or `_` and contain only letters, digits, \
                 `_` and `-`",
            ));
        }

        let input_is_map = node.input.is_map() || node.input.is_none();
        if !input_is_map {
            issues.push(ValidationIssue::node(
                key,
                Some("input"),
                "input must be an object",
            ));
        }
        if let Err(e) = validate_template(&node.input) {
            issues.push(ValidationIssue::node(key, Some("input"), e.to_string()));
        }

        match registry.get(&node.node_key) {
            None => issues.push(ValidationIssue::node(
                key,
                Some("node_key"),
                format!("unknown node type `{}`", node.node_key),
            )),
            Some(registered) => {
                for field in registered.inputs() {
                    let present = node.input.get(&field.name).is_some_and(|v| !v.is_none());
                    if field.required && field.default.is_none() && !present {
                        issues.push(ValidationIssue::node(
                            key,
                            Some(&format!("input.{}", field.name)),
                            format!("required input `{}` is missing", field.name),
                        ));
                    }
                }
                let branches = registered.branches(&node.input);
                for branch in node.branches.keys() {
                    if branch != ON_ERROR_BRANCH && !branches.iter().any(|b| &b.key == branch) {
                        issues.push(ValidationIssue::node(
                            key,
                            Some(&format!("branches.{branch}")),
                            format!(
                                "`{}` has no branch `{branch}` (available: {})",
                                node.node_key,
                                branches
                                    .iter()
                                    .map(|b| b.key.as_str())
                                    .chain([ON_ERROR_BRANCH])
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        ));
                    }
                }
            }
        }

        if node.node_key == SWITCH_NODE {
            validate_switch_cases(key, &node.input, &mut issues);
        }
        if node.node_key == TRANSFORM_NODE {
            let fields = node.input.get("fields").filter(|v| !v.is_none());
            if fields.is_none() && configured(&node.input, "base").is_none() {
                issues.push(ValidationIssue::node(
                    key,
                    Some("input"),
                    TRANSFORM_NEEDS_INPUT,
                ));
            }
            if fields.is_some_and(|v| !v.is_map()) {
                issues.push(ValidationIssue::node(
                    key,
                    Some("input.fields"),
                    "`fields` must be a map",
                ));
            }
        }

        for (branch, target) in &node.branches {
            let field = format!("branches.{branch}");
            if target == key {
                issues.push(ValidationIssue::node(
                    key,
                    Some(&field),
                    "a node cannot connect to itself",
                ));
            } else if !definition.nodes.contains_key(target) {
                issues.push(ValidationIssue::node(
                    key,
                    Some(&field),
                    format!("target node `{target}` does not exist"),
                ));
            }
        }
    }

    let cyclic = nodes_in_cycles(definition);
    if !cyclic.is_empty() {
        issues.push(ValidationIssue::workflow(format!(
            "workflows must not contain cycles; these nodes form a loop: {}",
            cyclic.join(", ")
        )));
    }

    let entry = if definition.nodes.is_empty() {
        None
    } else {
        match resolve_entry(definition) {
            Ok(entry) => Some(entry),
            Err(issue) => {
                // A self-loop or cycle already explains a missing root.
                if cyclic.is_empty() {
                    issues.push(issue);
                }
                None
            }
        }
    };

    if let Some(expr) = cron.map(str::trim).filter(|c| !c.is_empty())
        && let Err(e) = parse_cron(expr)
    {
        issues.push(ValidationIssue::field(
            "cron",
            format!("invalid cron `{expr}`: {e}"),
        ));
    }

    for (i, name) in subscribed_events.iter().enumerate() {
        let field = format!("subscribed_events.{i}");
        if name.trim().is_empty() {
            issues.push(ValidationIssue::field(
                &field,
                "event name must not be empty",
            ));
        } else if name.contains("{{") {
            issues.push(ValidationIssue::field(
                &field,
                "event names cannot be templates",
            ));
        } else if is_reserved(name) && events.get_builtin(name).is_none() {
            issues.push(ValidationIssue::field(
                &field,
                format!("`{name}` uses a reserved prefix but is not a built-in event"),
            ));
        }
    }

    match (issues.is_empty(), entry) {
        (true, Some(entry)) => Ok(entry),
        (true, None) => Err(vec![ValidationIssue::workflow(
            "workflow has no entry node",
        )]),
        (false, _) => Err(issues),
    }
}

/// Marks every `active` workflow that no longer validates (e.g. after an upgrade changed a
/// node's inputs) as `invalid`, storing the diagnostics. Returns how many were changed.
pub async fn audit_workflows_on_startup(
    repo: &WorkflowRepo,
    registry: &NodeRegistry,
    events: &EventCatalog,
) -> Result<usize, StorageError> {
    let mut invalidated = 0;
    for row in repo.list().await? {
        if row.status != WorkflowStatus::Active {
            continue;
        }
        let (id, name) = (row.id, row.name.clone());
        let issues = match WorkflowRecord::from_row(row) {
            Err(e) => vec![ValidationIssue::workflow(format!(
                "stored definition cannot be read: {e}"
            ))],
            Ok(record) => match validate_workflow(
                &record.definition,
                record.cron.as_deref(),
                &record.subscribed_events,
                registry,
                events,
            ) {
                Ok(_) => continue,
                Err(issues) => issues,
            },
        };
        tracing::warn!(
            workflow_id = %id,
            workflow = %name,
            issues = %issues.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "),
            "active workflow failed validation at startup; marking it invalid"
        );
        repo.set_status_and_errors(
            id,
            WorkflowStatus::Invalid,
            &issues,
            caviar_storage::time::now(),
        )
        .await?;
        invalidated += 1;
    }
    Ok(invalidated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_id_rules() {
        for ok in ["a", "_x", "parse_pdf", "step-2", "A1"] {
            assert!(is_valid_node_id(ok), "{ok}");
        }
        for bad in ["", "1a", "$a", "a.b", "a b", "true", "null", "é"] {
            assert!(!is_valid_node_id(bad), "{bad}");
        }
    }

    #[test]
    fn cron_requires_five_fields() {
        assert!(parse_cron("0 9 * * 1").is_ok());
        assert!(parse_cron("*/15 * * * *").is_ok());
        assert!(parse_cron("@daily").is_ok());
        assert!(parse_cron("0 0 9 * * 1").is_err()); // 6 fields (seconds)
        assert!(parse_cron("0 9 * *").is_err());
        assert!(parse_cron("61 * * * *").is_err());
        assert!(parse_cron("not a cron").is_err());
    }

    #[test]
    fn definition_json_defaults() {
        let def: WorkflowDefinition =
            serde_json::from_str(r#"{ "nodes": { "a": { "id": "a", "node_key": "start" } } }"#)
                .unwrap();
        let node = &def.nodes["a"];
        assert_eq!(node.input, RRValue::empty_map());
        assert!(node.branches.is_empty() && node.retry_override.is_none());
        assert_eq!(node.ui, NodeUiPosition::default());
    }
}
