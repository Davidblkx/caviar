//! Workflow node abstractions: the [`Node`] trait, its execution context and outcomes, and
//! the [`NodeRegistry`] of built-in nodes.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use caviar_storage::SqlitePool;
use chrono::{DateTime, Utc};
use rr_value::RRValue;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::{ConfigFieldSchema, ConfigStore};
use crate::domain::DomainServices;
use crate::event_bus::EventOrigin;
use crate::files::StoredFileService;
use crate::interpolate::{InterpolationScope, JobMetaRef, StoredNodeResult};
use crate::workspace::{WorkspaceHandle, WorkspaceManager};

/// Branch name every node may wire to handle permanent failures.
pub const ON_ERROR_BRANCH: &str = "on_error";

/// Palette group of a node in the studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeCategory {
    Flow,
    Human,
    IoExternal,
    Finance,
    Packages,
    Tickets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeFieldType {
    Int,
    Float,
    String,
    Bool,
    Array,
    Map,
    Any,
}

/// Display/input hint for Studio's field editors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeFieldUnit {
    /// Integer duration stored in seconds. Studio shows an input accepting `30m`, `24h`, `7d`.
    Seconds,
    /// Integer duration stored in hours. Studio shows an input accepting `12h`, `3d`, `1w`.
    Hours,
}

/// A declared input of a node, or a field of a branch's output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeField {
    pub name: String,
    pub value_type: NodeFieldType,
    pub description: String,
    pub required: bool,
    pub default: Option<RRValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<NodeFieldUnit>,
}

impl NodeField {
    pub fn required(name: &str, value_type: NodeFieldType, description: &str) -> Self {
        Self {
            name: name.into(),
            value_type,
            description: description.into(),
            required: true,
            default: None,
            unit: None,
        }
    }

    pub fn optional(name: &str, value_type: NodeFieldType, description: &str) -> Self {
        Self {
            required: false,
            ..Self::required(name, value_type, description)
        }
    }

    pub fn with_default(mut self, default: impl Into<RRValue>) -> Self {
        self.default = Some(default.into());
        self
    }

    pub fn with_unit(mut self, unit: NodeFieldUnit) -> Self {
        self.unit = Some(unit);
        self
    }
}

/// An outgoing branch of a node. Each branch connects to at most one next node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeBranch {
    pub key: String,
    pub label: String,
    pub description: String,
    /// Fields the node outputs when it takes this branch (drives the variable picker).
    pub output: Vec<NodeField>,
}

impl NodeBranch {
    pub fn new(key: &str, label: &str, description: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: description.into(),
            output: Vec::new(),
        }
    }

    pub fn with_output(mut self, output: Vec<NodeField>) -> Self {
        self.output = output;
        self
    }
}

/// Exponential backoff for `NodeOutcome::Retry`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetryPolicy {
    /// Retries allowed after the first attempt (`0` = never retry).
    pub max_attempts: u32,
    pub base_delay_secs: u64,
    pub backoff_multiplier: f64,
    pub max_delay_secs: u64,
}

impl RetryPolicy {
    /// No retries: a `Retry` outcome fails immediately.
    pub fn none() -> Self {
        Self {
            max_attempts: 0,
            base_delay_secs: 0,
            backoff_multiplier: 1.0,
            max_delay_secs: 0,
        }
    }

    /// Default for calls to external services: 3 retries after 30 s, 60 s, 120 s.
    pub fn default_network() -> Self {
        Self {
            max_attempts: 3,
            base_delay_secs: 30,
            backoff_multiplier: 2.0,
            max_delay_secs: 15 * 60,
        }
    }

    /// Delay before retry number `attempt` (1-based): `base * multiplier^(attempt-1)`,
    /// capped at `max_delay_secs`.
    pub fn delay_for_attempt(&self, attempt: u32) -> Duration {
        let exponent = attempt.saturating_sub(1).min(64) as i32;
        let multiplier = if self.backoff_multiplier.is_finite() && self.backoff_multiplier >= 1.0 {
            self.backoff_multiplier
        } else {
            1.0
        };
        let secs = self.base_delay_secs as f64 * multiplier.powi(exponent);
        let capped = secs.min(self.max_delay_secs as f64).max(0.0);
        Duration::from_secs(capped as u64)
    }
}

/// An event emitted by a node; dispatched in the same transaction as the step's result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmittedEvent {
    pub name: String,
    pub data: RRValue,
}

impl EmittedEvent {
    pub fn new(name: impl Into<String>, data: RRValue) -> Self {
        Self {
            name: name.into(),
            data,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserPromptKind {
    Validation,
    Input,
    FileUpload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptLink {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptFieldType {
    Text,
    Number,
    Bool,
    Select,
    /// `YYYY-MM-DD`.
    Date,
    /// RFC 3339 in the configured `general.timezone`.
    Datetime,
}

/// A form field requested by an `await_input` prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptInputField {
    pub name: String,
    pub label: String,
    pub field_type: PromptFieldType,
    #[serde(default)]
    pub required: bool,
    /// Choices for `select` fields.
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub default: Option<RRValue>,
}

/// What a paused job shows in the Action Needed queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserPromptSpec {
    pub kind: UserPromptKind,
    pub title: String,
    pub message: String,
    #[serde(default)]
    pub links: Vec<PromptLink>,
    #[serde(default)]
    pub fields: Vec<PromptInputField>,
    #[serde(default)]
    pub accepted_extensions: Vec<String>,
    #[serde(default)]
    pub allow_multiple_files: bool,
    #[serde(default)]
    pub details: Option<RRValue>,
}

/// The node running one sub-workflow: the engine returns its child's output directly
/// instead of a `for_each` summary.
pub const INVOKE_WORKFLOW_KEY: &str = "invoke_workflow";

/// What a `for_each` step does when a child job fails or is cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChildErrorPolicy {
    /// Cancel the remaining children and fail the step.
    FailFast,
    /// Wait for every child; failures become `null` results plus `errors` entries.
    CollectAll,
}

impl ChildErrorPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FailFast => "fail_fast",
            Self::CollectAll => "collect_all",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "fail_fast" => Some(Self::FailFast),
            "collect_all" => Some(Self::CollectAll),
            _ => None,
        }
    }
}

/// Result of one node execution.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeOutcome {
    /// Continue along `branch` (the job completes if nothing is wired to it).
    Next {
        branch: String,
        value: RRValue,
        events: Vec<EmittedEvent>,
    },
    /// End the job with `value`.
    Complete {
        value: RRValue,
        events: Vec<EmittedEvent>,
    },
    /// Pause until a person responds; the node runs again with `resume_payload` set.
    WaitUser { prompt: UserPromptSpec },
    /// Pause until `wake_at`, then continue along `branch` with `value`.
    WaitUntil {
        wake_at: DateTime<Utc>,
        branch: String,
        value: RRValue,
    },
    /// Transient failure: retried with backoff (or after `after`) while attempts remain.
    Retry {
        reason: String,
        after: Option<Duration>,
        /// Partial output of the attempt (e.g. an unparseable LLM reply), kept in the trace.
        output: Option<RRValue>,
    },
    /// Permanent failure: follows `on_error` if wired, otherwise the job fails.
    Fail {
        reason: String,
        /// Dispatched with the failure (e.g. `system.proton.auth_error`).
        events: Vec<EmittedEvent>,
        /// Partial output of the attempt, kept in the trace for inspection.
        output: Option<RRValue>,
    },
    /// Start one child job of `workflow_id` per item (each item is its `$input`) and wait
    /// for all of them. The step then takes `ok` with `{ results, errors, total,
    /// succeeded, failed }` (or fails, per `on_item_error`).
    SpawnChildren {
        workflow_id: Uuid,
        items: Vec<RRValue>,
        on_item_error: ChildErrorPolicy,
    },
}

impl NodeOutcome {
    pub fn next(branch: &str, value: RRValue) -> Self {
        Self::Next {
            branch: branch.into(),
            value,
            events: Vec::new(),
        }
    }

    pub fn fail(reason: impl Into<String>) -> Self {
        Self::Fail {
            reason: reason.into(),
            events: Vec::new(),
            output: None,
        }
    }

    /// Permanent failure that also emits `events`, atomically with the failure.
    pub fn fail_with_events(reason: impl Into<String>, events: Vec<EmittedEvent>) -> Self {
        Self::Fail {
            reason: reason.into(),
            events,
            output: None,
        }
    }

    pub fn retry(reason: impl Into<String>) -> Self {
        Self::Retry {
            reason: reason.into(),
            after: None,
            output: None,
        }
    }

    /// Transient failure retried after `after` instead of the policy's backoff.
    pub fn retry_after(reason: impl Into<String>, after: Option<Duration>) -> Self {
        Self::Retry {
            reason: reason.into(),
            after,
            output: None,
        }
    }

    /// Attaches the attempt's partial output to a `Retry` or `Fail` outcome so it is
    /// recorded in the trace. Other outcomes are returned unchanged.
    #[must_use]
    pub fn with_output(mut self, value: RRValue) -> Self {
        if let Self::Retry { output, .. } | Self::Fail { output, .. } = &mut self {
            *output = Some(value);
        }
        self
    }
}

/// Shared services available to nodes. Grows with the domain services in M2.
#[derive(Debug, Clone)]
pub struct NodeServices {
    pub db: SqlitePool,
    pub files: Arc<StoredFileService>,
    pub workspaces: Arc<WorkspaceManager>,
}

/// Per-step flags present only while running inside a Studio debug session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebugContext {
    /// `deduplicate` passes items through as unseen and does not write to `dedup_keys`.
    pub bypass_dedup: bool,
    /// Domain mutations and event-emitting nodes must not trigger downstream workflows.
    pub suppress_events: bool,
}

/// Everything a node can see while it runs.
#[derive(Debug, Clone)]
pub struct NodeContext {
    pub job_id: Uuid,
    pub workflow_id: Uuid,
    pub correlation_id: Uuid,
    pub event_depth: u32,
    /// Id of the workflow node being executed.
    pub node_id: String,
    /// Retry attempt of this step (`0` on the first run).
    pub attempt: u32,
    pub workspace: WorkspaceHandle,
    /// Live configuration: read it on each run so edits apply immediately.
    pub config: Arc<ConfigStore>,
    pub services: Arc<NodeServices>,
    /// Finance and package services (mutations emit domain events).
    pub domain: Arc<DomainServices>,
    /// Lineage for events this step causes, so the loop guard sees them.
    pub origin: EventOrigin,
    /// The person's response when resuming from `WaitUser`.
    pub resume_payload: Option<RRValue>,
    /// The job's trigger input (`$input`).
    pub job_input: RRValue,
    /// Output of the node that ran before this one (`$`), if any.
    pub prev_output: Option<RRValue>,
    /// Results of the nodes that already ran, by node id.
    pub node_results: HashMap<String, StoredNodeResult>,
    /// Present only for interactive Studio debug runs (`None` for operational jobs).
    pub debug: Option<DebugContext>,
    /// Configured `general.timezone`, resolved when the step starts.
    pub timezone: chrono_tz::Tz,
}

impl NodeContext {
    /// True when running in a Studio debug session with `bypass_dedup` enabled.
    pub fn bypass_dedup(&self) -> bool {
        self.debug.is_some_and(|d| d.bypass_dedup)
    }

    /// True when running in a Studio debug session with `suppress_events` enabled.
    pub fn suppress_events(&self) -> bool {
        self.debug.is_some_and(|d| d.suppress_events)
    }

    /// What templates and expressions evaluated by the node can reference: the same scope
    /// the engine uses to interpolate the node's input.
    pub fn scope(&self) -> InterpolationScope<'_> {
        InterpolationScope {
            prev_output: self.prev_output.as_ref(),
            job_input: &self.job_input,
            job_meta: JobMetaRef {
                id: self.job_id,
                workflow_id: self.workflow_id,
                correlation_id: self.correlation_id,
            },
            node_results: &self.node_results,
            item: None,
            now: caviar_storage::time::now().with_timezone(&self.timezone),
        }
    }
}

/// A stateless workflow step. One instance serves every job.
#[async_trait]
pub trait Node: Send + Sync {
    /// Stable identifier stored in workflow definitions (e.g. `"switch"`).
    fn key(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn category(&self) -> NodeCategory;
    fn description(&self) -> &'static str;

    /// Settings this node adds to `config.json`.
    fn config_schema(&self) -> Vec<ConfigFieldSchema> {
        Vec::new()
    }

    fn inputs(&self) -> Vec<NodeField>;

    /// Branches for a given configuration (e.g. one per `switch` case).
    fn branches(&self, configured_input: &RRValue) -> Vec<NodeBranch>;

    fn default_retry_policy(&self) -> RetryPolicy {
        RetryPolicy::none()
    }

    /// When `true`, the engine passes the configured input as written, `{{ }}` templates
    /// included, so the node can evaluate expressions itself (e.g. `switch` cases) with
    /// [`NodeContext::scope`].
    fn skips_auto_interpolation(&self) -> bool {
        false
    }

    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome;
}

/// Node metadata for `GET /api/v1/nodes/catalog`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeCatalogEntry {
    pub key: String,
    pub name: String,
    pub category: NodeCategory,
    pub description: String,
    pub inputs: Vec<NodeField>,
    /// Branches for an empty configuration.
    pub branches: Vec<NodeBranch>,
    pub default_retry_policy: RetryPolicy,
    pub config_schema: Vec<ConfigFieldSchema>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RegistryError {
    #[error("a node with key `{0}` is already registered")]
    Duplicate(String),
}

#[derive(Clone, Default)]
pub struct NodeRegistry {
    nodes: HashMap<String, Arc<dyn Node>>,
}

impl std::fmt::Debug for NodeRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut keys: Vec<_> = self.nodes.keys().collect();
        keys.sort();
        f.debug_struct("NodeRegistry")
            .field("nodes", &keys)
            .finish()
    }
}

impl NodeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, node: Arc<dyn Node>) -> Result<(), RegistryError> {
        let key = node.key().to_owned();
        if self.nodes.contains_key(&key) {
            return Err(RegistryError::Duplicate(key));
        }
        self.nodes.insert(key, node);
        Ok(())
    }

    pub fn get(&self, key: &str) -> Option<Arc<dyn Node>> {
        self.nodes.get(key).cloned()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.nodes.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Every node's metadata, sorted by category then key.
    pub fn all_metadata(&self) -> Vec<NodeCatalogEntry> {
        let empty = RRValue::empty_map();
        let mut entries: Vec<_> = self
            .nodes
            .values()
            .map(|node| NodeCatalogEntry {
                key: node.key().into(),
                name: node.name().into(),
                category: node.category(),
                description: node.description().into(),
                inputs: node.inputs(),
                branches: node.branches(&empty),
                default_retry_policy: node.default_retry_policy(),
                config_schema: node.config_schema(),
            })
            .collect();
        entries.sort_by(|a, b| (a.category, &a.key).cmp(&(b.category, &b.key)));
        entries
    }

    /// Config settings declared by all nodes, without duplicate paths, in key order.
    pub fn collect_config_schemas(&self) -> Vec<ConfigFieldSchema> {
        let mut keys: Vec<_> = self.nodes.keys().collect();
        keys.sort();
        let mut seen = HashSet::new();
        keys.into_iter()
            .flat_map(|k| self.nodes[k].config_schema())
            .filter(|field| seen.insert(field.path.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigFieldType;

    struct Dummy {
        key: &'static str,
        category: NodeCategory,
    }

    #[async_trait]
    impl Node for Dummy {
        fn key(&self) -> &'static str {
            self.key
        }
        fn name(&self) -> &'static str {
            "Dummy"
        }
        fn category(&self) -> NodeCategory {
            self.category
        }
        fn description(&self) -> &'static str {
            "test node"
        }
        fn config_schema(&self) -> Vec<ConfigFieldSchema> {
            vec![ConfigFieldSchema::new(
                "Test",
                "nodes.shared.setting",
                "Shared",
                "Declared by every dummy",
                ConfigFieldType::String,
                "",
            )]
        }
        fn inputs(&self) -> Vec<NodeField> {
            vec![NodeField::required(
                "text",
                NodeFieldType::String,
                "Some text",
            )]
        }
        fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
            vec![NodeBranch::new("ok", "OK", "Done")]
        }
        async fn run(&self, _: &NodeContext, input: RRValue) -> NodeOutcome {
            NodeOutcome::next("ok", input)
        }
    }

    fn dummy(key: &'static str, category: NodeCategory) -> Arc<dyn Node> {
        Arc::new(Dummy { key, category })
    }

    #[test]
    fn registry_rejects_duplicates_and_sorts_catalog() {
        let mut registry = NodeRegistry::new();
        registry
            .register(dummy("zeta", NodeCategory::Flow))
            .unwrap();
        registry
            .register(dummy("alpha", NodeCategory::Finance))
            .unwrap();
        registry
            .register(dummy("beta", NodeCategory::Flow))
            .unwrap();
        assert_eq!(
            registry.register(dummy("beta", NodeCategory::Human)),
            Err(RegistryError::Duplicate("beta".into()))
        );
        assert_eq!(registry.len(), 3);
        assert!(registry.get("alpha").is_some() && registry.get("nope").is_none());

        let keys: Vec<_> = registry.all_metadata().into_iter().map(|e| e.key).collect();
        assert_eq!(keys, ["beta", "zeta", "alpha"]);
        let entry = &registry.all_metadata()[0];
        assert_eq!(entry.branches[0].key, "ok");
        assert_eq!(entry.default_retry_policy, RetryPolicy::none());
        // Shared config paths are listed once.
        assert_eq!(registry.collect_config_schemas().len(), 1);
    }

    #[test]
    fn retry_backoff() {
        let policy = RetryPolicy {
            max_attempts: 5,
            base_delay_secs: 10,
            backoff_multiplier: 3.0,
            max_delay_secs: 200,
        };
        let delays: Vec<u64> = (1..=5)
            .map(|a| policy.delay_for_attempt(a).as_secs())
            .collect();
        assert_eq!(delays, [10, 30, 90, 200, 200]);
        assert_eq!(
            RetryPolicy::default_network().delay_for_attempt(3),
            Duration::from_secs(120)
        );
        assert_eq!(RetryPolicy::none().delay_for_attempt(1), Duration::ZERO);
        // Absurd attempts or multipliers stay bounded.
        assert_eq!(policy.delay_for_attempt(u32::MAX).as_secs(), 200);
        let weird = RetryPolicy {
            backoff_multiplier: f64::NAN,
            ..policy
        };
        assert_eq!(weird.delay_for_attempt(4).as_secs(), 10);
    }

    #[test]
    fn prompt_spec_serializes() {
        let prompt = UserPromptSpec {
            kind: UserPromptKind::Input,
            title: "Confirm amount".into(),
            message: "Check the extracted total".into(),
            links: vec![],
            fields: vec![PromptInputField {
                name: "amount".into(),
                label: "Amount".into(),
                field_type: PromptFieldType::Number,
                required: true,
                options: vec![],
                default: Some(RRValue::Int(1999)),
            }],
            accepted_extensions: vec![],
            allow_multiple_files: false,
            details: None,
        };
        let json = serde_json::to_value(&prompt).unwrap();
        assert_eq!(json["kind"], "input");
        assert_eq!(json["fields"][0]["field_type"], "number");
        let back: UserPromptSpec = serde_json::from_value(json).unwrap();
        assert_eq!(back, prompt);
    }

    #[test]
    fn prompt_field_types_use_snake_case_names() {
        for (field_type, name) in [
            (PromptFieldType::Text, "text"),
            (PromptFieldType::Number, "number"),
            (PromptFieldType::Bool, "bool"),
            (PromptFieldType::Select, "select"),
            (PromptFieldType::Date, "date"),
            (PromptFieldType::Datetime, "datetime"),
        ] {
            let json = serde_json::to_value(field_type).unwrap();
            assert_eq!(json, name);
            let back: PromptFieldType = serde_json::from_value(json).unwrap();
            assert_eq!(back, field_type);
        }
    }
}
