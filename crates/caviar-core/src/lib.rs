//! Core workflow domain primitives, configuration management, and runtime
//! orchestration for Caviar.

pub mod config;
pub mod engine;
pub mod store;
pub mod workflow;
pub mod workspace;

pub use config::{
    CaviarConfig, ConfigError, ConfigManager, ServerConfig, StorageConfig, WorkerConfig,
};
pub use engine::{EngineError, JobDraft, TriggerContext, TriggerScheduler, WorkflowEngine};
pub use store::{
    JobHistoryEntry, NewQueueJob, QueueJob, StoreError, TriggerStateRecord, WorkflowStore,
};
pub use workflow::{
    Node, NodeContext, NodeOutcome, NodeStep, RegistryError, RetryPolicy, Trigger, TriggerError,
    TriggerKind, TriggerReport, Workflow, WorkflowRegistry,
};
pub use workspace::{WorkspaceDraft, WorkspaceError, WorkspaceHandle, WorkspaceManager};
