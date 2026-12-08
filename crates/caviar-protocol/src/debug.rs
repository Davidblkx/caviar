//! DTOs for interactive Studio debugging (`POST /workflows/{id}/debug`, `/debug/jobs/{id}/*`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::jobs::{JobStatus, WorkspaceFileDto};
use crate::workflows::WorkflowDefinitionDto;

/// How to advance a paused (or failed) debug job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DebugAdvanceAction {
    /// Run the next single node, then pause again after it.
    Step,
    /// Run until the next breakpoint or end of workflow.
    Continue,
    /// Clear the paused node's result and re-run that same node with the current definition.
    RerunCurrent,
}

/// An event a node would have emitted while `suppress_events` was enabled during debugging.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SuppressedEventDto {
    pub node_id: String,
    pub name: String,
    pub data: serde_json::Value,
}

fn default_true() -> bool {
    true
}

/// Body of `POST /workflows/{id}/debug` (JSON mode, or the `options` JSON field in multipart mode).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct StartDebugRequest {
    /// Initial `$input` payload (default `{}`).
    #[serde(default)]
    #[schema(value_type = Option<std::collections::BTreeMap<String, serde_json::Value>>)]
    pub input: Option<serde_json::Value>,
    /// Optional unsaved workflow graph draft to debug instead of the saved graph.
    #[serde(default)]
    pub definition: Option<WorkflowDefinitionDto>,
    /// Node IDs to pause AFTER they finish executing.
    #[serde(default)]
    pub breakpoints: Vec<String>,
    /// When true, pause after every single node.
    #[serde(default)]
    pub step_mode: bool,
    /// When true, `deduplicate` treats all items as new and does not write to `dedup_keys`.
    #[serde(default = "default_true")]
    pub bypass_dedup: bool,
    /// When true, events are captured in `suppressed_events` instead of starting other workflows.
    #[serde(default = "default_true")]
    pub suppress_events: bool,
}

impl Default for StartDebugRequest {
    fn default() -> Self {
        Self {
            input: None,
            definition: None,
            breakpoints: Vec::new(),
            step_mode: false,
            bypass_dedup: true,
            suppress_events: true,
        }
    }
}

/// Body of `POST /debug/jobs/{id}/advance`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DebugAdvanceRequest {
    pub action: DebugAdvanceAction,
    /// Optional updated canvas draft to hot-swap into the paused job before resuming.
    #[serde(default)]
    pub definition: Option<WorkflowDefinitionDto>,
    /// Optional updated breakpoint set from the Studio.
    #[serde(default)]
    pub breakpoints: Option<Vec<String>>,
    /// Optional toggle update for bypassing deduplicate.
    #[serde(default)]
    pub bypass_dedup: Option<bool>,
    /// Optional toggle update for suppressing events.
    #[serde(default)]
    pub suppress_events: Option<bool>,
}

/// Body of `POST /debug/jobs/{id}/preview`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DebugPreviewRequest {
    /// Optional unsaved canvas draft to preview against.
    #[serde(default)]
    pub definition: Option<WorkflowDefinitionDto>,
    /// Explicit node ID to preview; defaults to the next node wired to the paused node's branch.
    #[serde(default)]
    pub node_id: Option<String>,
}

/// Result of resolving a downstream node's `{{ ... }}` templates against the debug job's live state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DebugPreviewResponse {
    pub node_id: Option<String>,
    pub node_label: Option<String>,
    pub branch: Option<String>,
    pub resolved_input: Option<serde_json::Value>,
    pub error: Option<String>,
}

/// Full state of an active Studio debug job (`GET /debug/jobs/{id}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DebugJobDto {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub status: JobStatus,
    pub current_node_id: String,
    /// Node that just ran when `status == debug_paused` (or the failed node on `failed`).
    pub paused_node_id: Option<String>,
    /// Branch taken by `paused_node_id`, if any.
    pub paused_branch: Option<String>,
    /// Next node wired to `paused_branch` in the current snapshot, if any.
    pub next_node_id: Option<String>,
    /// True when paused at a terminal branch (no next node wired yet).
    pub finished: bool,
    pub breakpoints: Vec<String>,
    pub step_mode: bool,
    pub bypass_dedup: bool,
    pub suppress_events: bool,
    pub input: serde_json::Value,
    /// Node id → `{ branch, value }`.
    pub results: serde_json::Value,
    /// Executed steps, oldest first.
    pub trace: serde_json::Value,
    /// The workflow graph currently attached to this debug job.
    pub workflow_snapshot: serde_json::Value,
    /// Prompt shown when paused on a Human node (`status == waiting_user`).
    pub waiting_prompt: Option<serde_json::Value>,
    /// Events captured while `suppress_events` was active.
    pub suppressed_events: Vec<SuppressedEventDto>,
    /// Current files inside `workspace/<job_id>/`.
    pub workspace_files: Vec<WorkspaceFileDto>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
