//! Core workflow traits and data models (`Trigger`, `Node`, `Workflow`, `WorkflowRegistry`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use caviar_protocol::{JobId, StepRetryPolicy};
use serde_json::Value as JsonValue;
use thiserror::Error;

use crate::engine::TriggerContext;
use crate::workspace::{WorkspaceError, WorkspaceHandle};

/// Retry policy applied to a node step when it returns [`NodeOutcome::Retry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            base_delay: Duration::from_secs(30),
            max_delay: Duration::from_secs(3600),
        }
    }
}

impl RetryPolicy {
    /// Creates a new retry policy with explicit limits.
    #[must_use]
    pub const fn new(max_attempts: u32, base_delay: Duration, max_delay: Duration) -> Self {
        Self {
            max_attempts,
            base_delay,
            max_delay,
        }
    }

    /// Converts an optional DB [`StepRetryPolicy`] into a runtime [`RetryPolicy`].
    #[must_use]
    pub fn from_step_policy(policy: Option<&StepRetryPolicy>) -> Self {
        match policy {
            Some(p) => Self {
                max_attempts: p.max_attempts.max(1),
                base_delay: Duration::from_secs(p.base_delay_secs.max(1)),
                max_delay: Duration::from_secs(p.max_delay_secs.max(p.base_delay_secs.max(1))),
            },
            None => Self::default(),
        }
    }

    /// Computes exponential backoff delay for a 1-based retry attempt number (`1, 2, 3, ...`).
    #[must_use]
    pub fn delay_for_attempt(&self, attempt: u32) -> Duration {
        let exponent = attempt.saturating_sub(1).min(20);
        let factor = 1u32.checked_shl(exponent).unwrap_or(u32::MAX);
        self.base_delay.saturating_mul(factor).min(self.max_delay)
    }
}

/// Execution context supplied to [`Node::execute`].
#[derive(Debug, Clone)]
pub struct NodeContext {
    pub job_id: JobId,
    pub topic: String,
    pub workflow_name: String,
    pub step_index: usize,
    pub attempt: u32,
    pub metadata: JsonValue,
    pub workspace: WorkspaceHandle,
}

impl NodeContext {
    /// Idempotently removes this job's workspace directory (intended for cleanup nodes).
    pub async fn delete_workspace(&self) -> Result<(), WorkspaceError> {
        self.workspace.delete_self().await
    }
}

/// Outcome returned by a node execution.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeOutcome {
    /// Node succeeded without structured JSON output; advance to next step.
    Continue,
    /// Node succeeded and produced structured JSON output (persisted to `steps/<id>.json`).
    ContinueWithOutput { output: JsonValue },
    /// Transient failure; remain on the current step and retry after backoff or `after`.
    Retry {
        reason: String,
        after: Option<Duration>,
    },
    /// Pause the job durably in `waiting_input` until an operator submits the requested input.
    WaitForInput { request: JsonValue },
    /// Non-recoverable failure; transition to `dead_letter` and preserve workspace.
    FailPermanent { reason: String },
    /// Explicitly completes the workflow and records `summary` in `job_history`.
    Complete { summary: JsonValue },
}

/// A single unit of work in a Caviar workflow.
///
/// Nodes must be idempotent on retry because the container or network may fail
/// mid-execution.
#[async_trait]
pub trait Node: Send + Sync {
    /// Stable identifier for this node (logged in `queue_jobs` and `node_trace`).
    fn id(&self) -> &str;

    /// Executes this node against the job's workspace and metadata.
    async fn execute(&self, ctx: &NodeContext) -> NodeOutcome;
}

/// One step in a [`Workflow`], pairing a [`Node`] with its [`RetryPolicy`].
#[derive(Clone)]
pub struct NodeStep {
    pub node: Arc<dyn Node>,
    pub retry_policy: RetryPolicy,
}

impl NodeStep {
    /// Creates a step with the default [`RetryPolicy`].
    #[must_use]
    pub fn new(node: Arc<dyn Node>) -> Self {
        Self {
            node,
            retry_policy: RetryPolicy::default(),
        }
    }

    /// Creates a step with an explicit [`RetryPolicy`].
    #[must_use]
    pub fn with_retry(node: Arc<dyn Node>, retry_policy: RetryPolicy) -> Self {
        Self { node, retry_policy }
    }
}

/// Ordered sequence of nodes bound 1-to-1 to a topic.
#[derive(Clone)]
pub struct Workflow {
    pub name: String,
    pub topic: String,
    pub steps: Vec<NodeStep>,
}

impl Workflow {
    /// Starts building a new workflow bound to `topic`.
    #[must_use]
    pub fn new(name: impl Into<String>, topic: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            topic: topic.into(),
            steps: Vec::new(),
        }
    }

    /// Appends a node with the default [`RetryPolicy`].
    #[must_use]
    pub fn add_step(mut self, node: Arc<dyn Node>) -> Self {
        self.steps.push(NodeStep::new(node));
        self
    }

    /// Appends a node with a custom [`RetryPolicy`].
    #[must_use]
    pub fn add_step_with_retry(mut self, node: Arc<dyn Node>, retry_policy: RetryPolicy) -> Self {
        self.steps.push(NodeStep::with_retry(node, retry_policy));
        self
    }
}

/// Errors produced when registering workflows.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RegistryError {
    #[error("workflow '{name}' has an empty topic")]
    EmptyTopic { name: String },

    #[error("workflow '{name}' for topic '{topic}' must have at least one step")]
    EmptySteps { name: String, topic: String },

    #[error("topic '{topic}' is already mapped to workflow '{existing}'")]
    DuplicateTopic { topic: String, existing: String },
}

/// Registry enforcing a strict 1-to-1 mapping from `topic` to [`Workflow`].
#[derive(Default, Clone)]
pub struct WorkflowRegistry {
    workflows: HashMap<String, Workflow>,
}

impl WorkflowRegistry {
    /// Creates an empty workflow registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a workflow for its topic. Fails if the topic is empty, has no steps,
    /// or is already registered.
    pub fn register(&mut self, workflow: Workflow) -> Result<(), RegistryError> {
        if workflow.topic.trim().is_empty() {
            return Err(RegistryError::EmptyTopic {
                name: workflow.name,
            });
        }
        if workflow.steps.is_empty() {
            return Err(RegistryError::EmptySteps {
                name: workflow.name,
                topic: workflow.topic,
            });
        }
        if let Some(existing) = self.workflows.get(&workflow.topic) {
            return Err(RegistryError::DuplicateTopic {
                topic: workflow.topic,
                existing: existing.name.clone(),
            });
        }

        self.workflows.insert(workflow.topic.clone(), workflow);
        Ok(())
    }

    /// Looks up the single workflow registered for `topic`, if any.
    #[must_use]
    pub fn get_by_topic(&self, topic: &str) -> Option<&Workflow> {
        self.workflows.get(topic)
    }

    /// Returns all registered topic names.
    #[must_use]
    pub fn topics(&self) -> Vec<&str> {
        let mut topics: Vec<&str> = self.workflows.keys().map(String::as_str).collect();
        topics.sort_unstable();
        topics
    }
}

/// Scheduling mode for a [`Trigger`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerKind {
    /// Trigger is polled periodically on the given interval (and can also run manually).
    Interval(Duration),
    /// Trigger is only activated explicitly (e.g., manual dashboard button or webhook).
    ManualOnly,
}

/// Summary returned after a single trigger activation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TriggerReport {
    pub jobs_enqueued: usize,
    pub events_skipped: usize,
}

/// Errors produced during trigger execution or job emission.
#[derive(Debug, Error)]
pub enum TriggerError {
    #[error("trigger '{0}' is not registered")]
    NotFound(String),

    #[error("storage error: {0}")]
    Store(#[from] crate::store::StoreError),

    #[error("workspace error: {0}")]
    Workspace(#[from] WorkspaceError),

    #[error("trigger execution failed: {0}")]
    Execution(String),
}

/// Event source that inspects an external system and emits `0..N` queue jobs.
#[async_trait]
pub trait Trigger: Send + Sync {
    /// Unique identifier for this trigger (e.g. `protonmail_imap`).
    fn id(&self) -> &str;

    /// Scheduling mode for this trigger.
    fn kind(&self) -> TriggerKind;

    /// Runs one poll/activation of the trigger, emitting zero or more jobs via `ctx`.
    async fn run(&self, ctx: &TriggerContext) -> Result<TriggerReport, TriggerError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyNode(&'static str);

    #[async_trait]
    impl Node for DummyNode {
        fn id(&self) -> &str {
            self.0
        }

        async fn execute(&self, _ctx: &NodeContext) -> NodeOutcome {
            NodeOutcome::Continue
        }
    }

    #[test]
    fn retry_policy_exponential_backoff_caps_at_max() {
        let policy = RetryPolicy::new(5, Duration::from_secs(10), Duration::from_secs(60));
        assert_eq!(policy.delay_for_attempt(1), Duration::from_secs(10));
        assert_eq!(policy.delay_for_attempt(2), Duration::from_secs(20));
        assert_eq!(policy.delay_for_attempt(3), Duration::from_secs(40));
        assert_eq!(policy.delay_for_attempt(4), Duration::from_secs(60));
        assert_eq!(policy.delay_for_attempt(10), Duration::from_secs(60));
    }

    #[test]
    fn registry_enforces_one_to_one_topic_mapping() {
        let mut reg = WorkflowRegistry::new();
        let wf1 = Workflow::new("wf1", "topic_a").add_step(Arc::new(DummyNode("n1")));
        reg.register(wf1).expect("register wf1");

        let dup = Workflow::new("wf2", "topic_a").add_step(Arc::new(DummyNode("n2")));
        assert_eq!(
            reg.register(dup),
            Err(RegistryError::DuplicateTopic {
                topic: "topic_a".to_string(),
                existing: "wf1".to_string(),
            })
        );

        let empty = Workflow::new("empty", "topic_b");
        assert_eq!(
            reg.register(empty),
            Err(RegistryError::EmptySteps {
                name: "empty".to_string(),
                topic: "topic_b".to_string(),
            })
        );

        assert!(reg.get_by_topic("topic_a").is_some());
        assert!(reg.get_by_topic("missing").is_none());
    }
}
