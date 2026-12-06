//! Core workflow domain primitives, configuration management, template resolution,
//! handler catalogs, and runtime orchestration for Caviar.

pub mod catalog;
pub mod config;
pub mod engine;
pub mod store;
pub mod template;
pub mod workflow;
pub mod workspace;

pub use catalog::{
    NodeCatalog, NodeHandler, TriggerCatalog, TriggerHandler, WorkflowValidationError,
    build_catalog_response, validate_workflow_definition,
};
pub use config::{
    CaviarConfig, ConfigError, ConfigManager, ServerConfig, StorageConfig, WorkerConfig,
};
pub use engine::{
    EngineError, HumanInputSubmitError, JobDraft, TriggerContext, TriggerScheduler, WorkflowEngine,
    submit_job_human_input,
};
pub use store::{
    JobHistoryEntry, NewQueueJob, QueueJob, StoreError, TriggerStateRecord, WorkflowStore,
};
pub use template::{
    TemplateContext, TemplateError, evaluate_when, resolve_value, validate_and_collect_step_refs,
};
pub use workflow::{
    Node, NodeContext, NodeOutcome, NodeStep, RegistryError, RetryPolicy, Trigger, TriggerError,
    TriggerKind, TriggerReport, Workflow, WorkflowRegistry,
};
pub use workspace::{
    STEPS_DIR, TRIGGER_OUTPUT_FILE, WorkspaceDraft, WorkspaceError, WorkspaceHandle,
    WorkspaceManager,
};
