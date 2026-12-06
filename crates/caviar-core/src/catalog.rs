//! Stateless trigger & node handler catalogs and workflow definition validation.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use caviar_protocol::{
    CatalogResponse, NodeTypeDescriptor, TriggerTypeDescriptor, WorkflowDefinition,
};
use serde_json::Value as JsonValue;
use thiserror::Error;

use crate::engine::TriggerContext;
use crate::template::{TemplateError, validate_and_collect_step_refs};
use crate::workflow::{NodeContext, NodeOutcome, TriggerError, TriggerReport};

/// Stateless processing node registered in [`NodeCatalog`].
///
/// Receives the step's template-resolved JSON `config` on each execution so edits
/// to DB-backed workflows take effect immediately without restarting the server.
#[async_trait]
pub trait NodeHandler: Send + Sync {
    /// Static metadata and configuration schema for this node type.
    fn descriptor(&self) -> NodeTypeDescriptor;

    /// Executes this node against `ctx` using the resolved `config` JSON.
    async fn execute(&self, ctx: &NodeContext, config: &JsonValue) -> NodeOutcome;
}

/// Stateless trigger type registered in [`TriggerCatalog`].
#[async_trait]
pub trait TriggerHandler: Send + Sync {
    /// Static metadata and configuration schema for this trigger type.
    fn descriptor(&self) -> TriggerTypeDescriptor;

    /// Runs one poll/activation for a workflow using its DB-stored `config` JSON.
    async fn run(
        &self,
        ctx: &TriggerContext,
        config: &JsonValue,
    ) -> Result<TriggerReport, TriggerError>;
}

/// Registry of all built-in (and future plugin) node types available to DB workflows.
#[derive(Default, Clone)]
pub struct NodeCatalog {
    handlers: HashMap<String, Arc<dyn NodeHandler>>,
}

impl NodeCatalog {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a [`NodeHandler`] under its [`NodeTypeDescriptor::type_id`].
    pub fn register(&mut self, handler: Arc<dyn NodeHandler>) {
        let id = handler.descriptor().type_id;
        self.handlers.insert(id, handler);
    }

    /// Looks up a handler by `type_id`.
    #[must_use]
    pub fn get(&self, type_id: &str) -> Option<Arc<dyn NodeHandler>> {
        self.handlers.get(type_id).cloned()
    }

    /// Returns all registered node type descriptors sorted by `type_id`.
    #[must_use]
    pub fn descriptors(&self) -> Vec<NodeTypeDescriptor> {
        let mut items: Vec<NodeTypeDescriptor> =
            self.handlers.values().map(|h| h.descriptor()).collect();
        items.sort_by(|a, b| a.type_id.cmp(&b.type_id));
        items
    }
}

/// Registry of all trigger types available to DB workflows.
#[derive(Default, Clone)]
pub struct TriggerCatalog {
    handlers: HashMap<String, Arc<dyn TriggerHandler>>,
}

impl TriggerCatalog {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a [`TriggerHandler`] under its [`TriggerTypeDescriptor::type_id`].
    pub fn register(&mut self, handler: Arc<dyn TriggerHandler>) {
        let id = handler.descriptor().type_id;
        self.handlers.insert(id, handler);
    }

    /// Looks up a trigger handler by `type_id`.
    #[must_use]
    pub fn get(&self, type_id: &str) -> Option<Arc<dyn TriggerHandler>> {
        self.handlers.get(type_id).cloned()
    }

    /// Returns all registered trigger type descriptors sorted by `type_id`.
    #[must_use]
    pub fn descriptors(&self) -> Vec<TriggerTypeDescriptor> {
        let mut items: Vec<TriggerTypeDescriptor> =
            self.handlers.values().map(|h| h.descriptor()).collect();
        items.sort_by(|a, b| a.type_id.cmp(&b.type_id));
        items
    }
}

/// Builds a [`CatalogResponse`] DTO from the active trigger and node catalogs.
#[must_use]
pub fn build_catalog_response(triggers: &TriggerCatalog, nodes: &NodeCatalog) -> CatalogResponse {
    CatalogResponse {
        trigger_types: triggers.descriptors(),
        node_types: nodes.descriptors(),
    }
}

/// Validation errors returned when creating or updating a [`WorkflowDefinition`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WorkflowValidationError {
    #[error("workflow id '{0}' must be non-empty and contain only [a-zA-Z0-9_-]")]
    InvalidWorkflowId(String),

    #[error("workflow name must not be empty")]
    EmptyName,

    #[error("unknown trigger type '{0}'")]
    UnknownTriggerType(String),

    #[error("workflow must have at least one step")]
    EmptySteps,

    #[error("step id '{0}' must be non-empty and contain only [a-zA-Z0-9_-]")]
    InvalidStepId(String),

    #[error("duplicate step id '{0}'")]
    DuplicateStepId(String),

    #[error("step '{step_id}' references unknown node type '{node_type}'")]
    UnknownNodeType { step_id: String, node_type: String },

    #[error("step '{step_id}' has invalid template: {source}")]
    InvalidTemplate {
        step_id: String,
        source: TemplateError,
    },

    #[error("step '{step_id}' references step '{referenced_step}' which does not precede it")]
    UnknownOrForwardStepRef {
        step_id: String,
        referenced_step: String,
    },
}

/// Validates a [`WorkflowDefinition`] against the registered catalogs and template rules.
pub fn validate_workflow_definition(
    workflow: &WorkflowDefinition,
    triggers: &TriggerCatalog,
    nodes: &NodeCatalog,
) -> Result<(), WorkflowValidationError> {
    if !is_valid_slug(&workflow.id) {
        return Err(WorkflowValidationError::InvalidWorkflowId(
            workflow.id.clone(),
        ));
    }
    if workflow.name.trim().is_empty() {
        return Err(WorkflowValidationError::EmptyName);
    }
    if triggers.get(&workflow.trigger.trigger_type).is_none() {
        return Err(WorkflowValidationError::UnknownTriggerType(
            workflow.trigger.trigger_type.clone(),
        ));
    }
    if workflow.steps.is_empty() {
        return Err(WorkflowValidationError::EmptySteps);
    }

    let mut seen_steps = HashSet::new();
    for step in &workflow.steps {
        if !is_valid_slug(&step.id) {
            return Err(WorkflowValidationError::InvalidStepId(step.id.clone()));
        }
        if seen_steps.contains(&step.id) {
            return Err(WorkflowValidationError::DuplicateStepId(step.id.clone()));
        }
        if nodes.get(&step.node_type).is_none() {
            return Err(WorkflowValidationError::UnknownNodeType {
                step_id: step.id.clone(),
                node_type: step.node_type.clone(),
            });
        }

        let mut refs = validate_and_collect_step_refs(&step.config).map_err(|source| {
            WorkflowValidationError::InvalidTemplate {
                step_id: step.id.clone(),
                source,
            }
        })?;
        if let Some(when_expr) = &step.when {
            let when_refs = validate_and_collect_step_refs(&JsonValue::String(when_expr.clone()))
                .map_err(|source| WorkflowValidationError::InvalidTemplate {
                step_id: step.id.clone(),
                source,
            })?;
            refs.extend(when_refs);
        }

        for referenced_step in refs {
            if !seen_steps.contains(&referenced_step) {
                return Err(WorkflowValidationError::UnknownOrForwardStepRef {
                    step_id: step.id.clone(),
                    referenced_step,
                });
            }
        }

        seen_steps.insert(step.id.clone());
    }

    Ok(())
}

fn is_valid_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use caviar_protocol::{WorkflowStepDef, WorkflowTriggerDef};
    use serde_json::json;

    struct DummyTrigger;
    #[async_trait]
    impl TriggerHandler for DummyTrigger {
        fn descriptor(&self) -> TriggerTypeDescriptor {
            TriggerTypeDescriptor {
                type_id: "dummy_trigger".to_string(),
                display_name: "Dummy".to_string(),
                description: "test".to_string(),
                supports_schedule: true,
                config_schema: vec![],
                outputs_schema: vec![],
            }
        }

        async fn run(
            &self,
            _ctx: &TriggerContext,
            _config: &JsonValue,
        ) -> Result<TriggerReport, TriggerError> {
            Ok(TriggerReport::default())
        }
    }

    struct DummyNode(&'static str);
    #[async_trait]
    impl NodeHandler for DummyNode {
        fn descriptor(&self) -> NodeTypeDescriptor {
            NodeTypeDescriptor {
                type_id: self.0.to_string(),
                display_name: self.0.to_string(),
                description: "test".to_string(),
                config_schema: vec![],
                outputs_schema: vec![],
            }
        }

        async fn execute(&self, _ctx: &NodeContext, _config: &JsonValue) -> NodeOutcome {
            NodeOutcome::Continue
        }
    }

    #[test]
    fn validates_step_order_and_rejects_forward_references() {
        let mut triggers = TriggerCatalog::new();
        triggers.register(Arc::new(DummyTrigger));

        let mut nodes = NodeCatalog::new();
        nodes.register(Arc::new(DummyNode("extract")));
        nodes.register(Arc::new(DummyNode("notify")));

        let valid = WorkflowDefinition {
            id: "wf_1".to_string(),
            name: "Valid WF".to_string(),
            enabled: true,
            version: 1,
            trigger: WorkflowTriggerDef {
                trigger_type: "dummy_trigger".to_string(),
                schedule_secs: Some(60),
                config: json!({}),
            },
            steps: vec![
                WorkflowStepDef {
                    id: "step_a".to_string(),
                    node_type: "extract".to_string(),
                    name: "A".to_string(),
                    config: json!({ "text": "{{ trigger.body_text }}" }),
                    retry_policy: None,
                    when: None,
                },
                WorkflowStepDef {
                    id: "step_b".to_string(),
                    node_type: "notify".to_string(),
                    name: "B".to_string(),
                    config: json!({ "text": "{{ steps.step_a.amount }}" }),
                    retry_policy: None,
                    when: Some("{{ steps.step_a.amount }}".to_string()),
                },
            ],
            created_at_ms: 0,
            updated_at_ms: 0,
        };
        assert!(validate_workflow_definition(&valid, &triggers, &nodes).is_ok());

        let mut bad = valid.clone();
        bad.steps[0].config = json!({ "text": "{{ steps.step_b.amount }}" });
        assert_eq!(
            validate_workflow_definition(&bad, &triggers, &nodes),
            Err(WorkflowValidationError::UnknownOrForwardStepRef {
                step_id: "step_a".to_string(),
                referenced_step: "step_b".to_string(),
            })
        );
    }
}
