use chrono::{DateTime, Utc};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use uuid::Uuid;

use rr_value::RRValue;

pub enum NodeFieldValueType {
    Int,
    Float,
    String,
    Bool,
    Vec,
    Map,
}

/// Used to show node IO in UI
pub struct NodeField {
    pub name: &'static str,
    pub value_type: NodeFieldValueType,
    pub description: &'static str,
    pub required: bool,
}

/// Used to show in UI what possible branches a node can take
pub struct NodeBranch {
    pub key: &'static str,
    pub description: &'static str,
    pub output: Vec<NodeField>,
}

/// Represents an event to trigger
pub struct Event {
    /// Event name
    pub name: Arc<str>,
    /// Event data
    pub data: RRValue,
}

/// Represents the result of a node run
pub struct NodeRunResult {
    /// Events to trigger
    pub events: Vec<Event>,
    /// Output value
    pub value: RRValue,
    /// Key of the branch that completed
    pub branch: Arc<str>,
    /// Marks if the node run succeeded
    pub success: bool,
}

pub enum JobStatus {
    /// The job is ready to be run
    Ready,
    /// The job is waiting for user input
    WaitingUser,
    /// The job is waiting for a retry
    WaitingRetry,
    /// Waiting for time to continue
    WaitingTime(DateTime<Utc>),
    /// The job has completed successfully
    Completed,
    /// The job has failed
    Failed,
    /// Cancelled by the user
    Cancelled,
    /// Is running
    Running,
}

pub struct JobContext {
    /// The unique id of the job
    pub job_id: Uuid,
    /// Initial input value for the job
    pub input: RRValue,
    /// Results for all nodes that have run
    pub results: HashMap<Arc<str>, NodeRunResult>,
    /// Trigger kind that started the job
    pub trigger: WorkflowTrigger,
    /// Current node being run, when job is completed or failed this is the last node to run
    pub current_node: Arc<str>,
    /// Current status of the job
    pub status: JobStatus,
    /// Workflow that started this job
    pub workflow: Uuid,
}

/// Represents a type of node in our project, this are pure Rust structs, and a workflow controll their runs by a input value
pub trait Node {
    fn key(&self) -> &'static str;

    fn description(&self) -> &'static str;

    fn inputs(&self) -> &[NodeField];

    fn branchs(&self) -> &[NodeBranch];

    fn run(&self, ctx: &JobContext, input: RRValue) -> NodeRunResult;
}

pub enum WorkflowTrigger {
    Time,
    Manual,
    Event,
}

pub struct WorkflowNode {
    /// Internal identifier for the node, used for referencing this nodes data
    pub id: Arc<str>,
    /// Human readable description of the node
    pub description: Arc<str>,
    /// The target id of the [`Node`] to run
    pub source: &'static str,
    /// The input to send to the node
    pub input: RRValue,
    /// The map for each branch
    pub branchs: HashMap<Arc<str>, Arc<str>>,
}

pub enum WorkflowStatus {
    Active,
    Inactive,
    Invalid,
}

pub struct Workflow {
    /// Unique identifier for the workflow
    pub id: Uuid,
    /// Human readable name for the workflow
    pub name: Arc<str>,
    /// Cron expression to trigger
    pub cron: Option<Arc<str>>,
    /// Maps workflow steps to a node id
    pub steps: HashMap<Arc<str>, WorkflowNode>,
    /// Events that trigger the workflow
    pub events: HashSet<Arc<str>>,
    /// Status of the workflow
    pub status: WorkflowStatus,
}
