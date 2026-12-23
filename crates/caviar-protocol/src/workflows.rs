//! Workflow status, validation diagnostics and node/event catalog DTOs.

use std::fmt;
use std::str::FromStr;

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Only `active` workflows run; drafts may be saved as `inactive` or `invalid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowStatus {
    Active,
    Inactive,
    Invalid,
}

impl WorkflowStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Inactive => "inactive",
            Self::Invalid => "invalid",
        }
    }
}

impl fmt::Display for WorkflowStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WorkflowStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "active" => Ok(Self::Active),
            "inactive" => Ok(Self::Inactive),
            "invalid" => Ok(Self::Invalid),
            other => Err(format!("unknown workflow status `{other}`")),
        }
    }
}

/// One problem found by static workflow validation, anchored to a node and field when
/// possible so the studio can highlight it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ValidationIssue {
    pub node_id: Option<String>,
    pub field: Option<String>,
    pub message: String,
}

impl ValidationIssue {
    pub fn workflow(message: impl Into<String>) -> Self {
        Self {
            node_id: None,
            field: None,
            message: message.into(),
        }
    }

    pub fn node(node_id: &str, field: Option<&str>, message: impl Into<String>) -> Self {
        Self {
            node_id: Some(node_id.to_owned()),
            field: field.map(str::to_owned),
            message: message.into(),
        }
    }

    pub fn field(field: &str, message: impl Into<String>) -> Self {
        Self {
            node_id: None,
            field: Some(field.to_owned()),
            message: message.into(),
        }
    }
}

impl fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.node_id, &self.field) {
            (Some(node), Some(field)) => write!(f, "{node}.{field}: {}", self.message),
            (Some(node), None) => write!(f, "{node}: {}", self.message),
            (None, Some(field)) => write!(f, "{field}: {}", self.message),
            (None, None) => f.write_str(&self.message),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeCategoryDto {
    Flow,
    Human,
    IoExternal,
    Finance,
    Packages,
    Tickets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeFieldTypeDto {
    Int,
    Float,
    String,
    Bool,
    Array,
    Map,
    Any,
}

/// How Studio should display and edit a field's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeFieldUnitDto {
    /// Integer duration in seconds.
    Seconds,
    /// Integer duration in hours.
    Hours,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct NodeFieldDto {
    pub name: String,
    pub value_type: NodeFieldTypeDto,
    pub description: String,
    pub required: bool,
    pub default: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<NodeFieldUnitDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct NodeBranchDto {
    pub key: String,
    pub label: String,
    pub description: String,
    pub output: Vec<NodeFieldDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct RetryPolicyDto {
    pub max_attempts: u32,
    pub base_delay_secs: u64,
    pub backoff_multiplier: f64,
    pub max_delay_secs: u64,
}

/// `GET /api/v1/nodes/catalog` entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct NodeCatalogEntryDto {
    pub key: String,
    pub name: String,
    pub category: NodeCategoryDto,
    pub description: String,
    pub inputs: Vec<NodeFieldDto>,
    /// Branches for an empty configuration (dynamic nodes such as `switch` add more).
    pub branches: Vec<NodeBranchDto>,
    pub default_retry_policy: RetryPolicyDto,
}

/// `GET /api/v1/events/catalog` entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EventCatalogEntryDto {
    pub name: String,
    /// `system`, `finance`, `packages` or `custom`.
    pub category: String,
    pub description: String,
    pub payload_fields: Vec<NodeFieldDto>,
}

// ----------------------------------------------------------------- expressions

/// `GET /api/v1/expressions/functions` entry: a built-in expression function.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ExprFunctionDto {
    pub name: String,
    /// `string`, `collection`, `check` or `number`.
    pub category: String,
    pub signature: String,
    pub description: String,
    pub example: String,
}

/// How `POST /api/v1/expressions/validate` reads its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionModeDto {
    /// Bare expression without `{{ }}`, e.g. `$amount > 100`.
    Expression,
    /// String that may contain `{{ ... }}` placeholders.
    Template,
    /// JSON document whose string values may contain `{{ ... }}` placeholders.
    Json,
}

/// Root shape a JSON source must have.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExpectedJsonKindDto {
    #[default]
    Any,
    Array,
    Map,
}

/// Body of `POST /api/v1/expressions/validate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ValidateExpressionRequest {
    pub source: String,
    pub mode: ExpressionModeDto,
    /// Only used when `mode` is `json`.
    #[serde(default)]
    pub expected_json_kind: Option<ExpectedJsonKindDto>,
}

/// Result of `POST /api/v1/expressions/validate`. Syntax errors are data, not HTTP errors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ValidateExpressionResponse {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Where in `source` the error is, as a 0-based count of Unicode characters, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<usize>,
}

// ----------------------------------------------------------------- expression assistant

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssistProviderDto {
    Gemini,
    Openrouter,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistModelOptionDto {
    /// Provider-prefixed id, e.g. `gemini/gemini-3.5-flash-lite` or
    /// `openrouter/anthropic/claude-sonnet-5-6`.
    pub id: String,
    pub provider: AssistProviderDto,
    /// Model name sent to the provider.
    pub model: String,
}

/// Models `POST /api/v1/expressions/assist` can use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistModelsResponse {
    /// Only models of providers with an API key.
    pub models: Vec<AssistModelOptionDto>,
    /// Used when a request names no model: Gemini's when it is configured, else OpenRouter's.
    pub default_model: Option<String>,
    pub gemini_configured: bool,
    pub openrouter_configured: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssistChatRoleDto {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistChatMessageDto {
    pub role: AssistChatRoleDto,
    pub content: String,
}

/// Something the field can reference, as listed by the Studio variable picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistVariableDto {
    pub expr: String,
    pub value_type: String,
    #[serde(default)]
    pub description: String,
    /// Observed in the current debug session (its description has a preview of the value).
    #[serde(default)]
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistVariableGroupDto {
    pub title: String,
    pub vars: Vec<AssistVariableDto>,
}

/// Body of `POST /api/v1/expressions/assist`. Secrets are removed from everything in it
/// before it is sent to the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistExpressionRequest {
    /// `gemini/<model>` or `openrouter/<model>`. The default model when omitted.
    #[serde(default)]
    pub model: Option<String>,
    pub mode: ExpressionModeDto,
    /// Only used when `mode` is `json`.
    #[serde(default)]
    pub expected_json_kind: ExpectedJsonKindDto,
    pub node_id: String,
    #[serde(default)]
    pub node_key: Option<String>,
    pub field_name: String,
    #[serde(default)]
    pub field_description: Option<String>,
    /// Current text of the editor (may be empty).
    #[serde(default)]
    pub current_value: String,
    /// The conversation, ending with the user's latest instruction.
    pub messages: Vec<AssistChatMessageDto>,
    #[serde(default)]
    pub variables: Vec<AssistVariableGroupDto>,
    /// The workflow graph being edited (`{ nodes, edges }`), saved or not.
    #[serde(default)]
    pub workflow: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssistExpressionResponse {
    pub expression: String,
    pub explanation: String,
    /// Provider-prefixed id of the model that answered.
    pub model: String,
    /// Whether `expression` passes the same check as `POST /api/v1/expressions/validate`.
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation_error: Option<String>,
    /// The first reply had a syntax error, which the model then fixed.
    pub repaired: bool,
}

// ----------------------------------------------------------------- definitions

/// Editor position of a node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct NodeUiPositionDto {
    pub x: f64,
    pub y: f64,
}

/// One node of a workflow graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WorkflowNodeDto {
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// Catalog key, e.g. `switch` or `openrouter`.
    pub node_key: String,
    /// Node configuration; string values may contain `{{ }}` templates.
    #[serde(default = "empty_object")]
    #[schema(value_type = BTreeMap<String, serde_json::Value>)]
    pub input: serde_json::Value,
    /// Branch key → target node id.
    #[serde(default)]
    pub branches: BTreeMap<String, String>,
    #[serde(default)]
    pub retry_override: Option<RetryPolicyDto>,
    #[serde(default)]
    pub ui: NodeUiPositionDto,
    /// Complex Type describing this node's output (a hint for Studio and LLM nodes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_type_id: Option<Uuid>,
}

fn empty_object() -> serde_json::Value {
    serde_json::Value::Object(Default::default())
}

/// A workflow graph. Without `entry_node_id`, the single node nothing points to (or
/// `start`) is the entry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WorkflowDefinitionDto {
    #[serde(default)]
    pub entry_node_id: Option<String>,
    #[serde(default)]
    pub nodes: BTreeMap<String, WorkflowNodeDto>,
}

/// `GET /workflows` entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WorkflowSummaryDto {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub status: WorkflowStatus,
    pub validation_errors: Vec<ValidationIssue>,
    pub cron: Option<String>,
    pub subscribed_events: Vec<String>,
    /// Complex Type of the run input (`$input`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_type_id: Option<Uuid>,
    /// Qualified name of `input_type_id` (e.g. `email/result`), if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_type_name: Option<String>,
    /// Folder the workflow is shown in (absent = root).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<Uuid>,
    pub node_count: u32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /workflows/{id}/duplicate`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DuplicateWorkflowRequest {
    /// Name of the copy; by default a free `Copy of <name>`.
    #[serde(default)]
    pub name: Option<String>,
}

/// A workflow with its graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WorkflowDto {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub status: WorkflowStatus,
    pub validation_errors: Vec<ValidationIssue>,
    pub cron: Option<String>,
    pub subscribed_events: Vec<String>,
    /// Complex Type of the run input (`$input`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_type_id: Option<Uuid>,
    /// Folder the workflow is shown in (absent = root).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<Uuid>,
    pub definition: WorkflowDefinitionDto,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /workflows` and `PUT /workflows/{id}`. Only a valid workflow may be
/// `active`; drafts are saved `inactive` (or `invalid`) with their issues.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WorkflowInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "inactive")]
    pub status: WorkflowStatus,
    /// Five-field cron expression in `general.timezone`.
    #[serde(default)]
    pub cron: Option<String>,
    #[serde(default)]
    pub subscribed_events: Vec<String>,
    /// Complex Type of the run input (`$input`); must exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_type_id: Option<Uuid>,
    /// Folder the workflow is shown in (`null` = root); must exist.
    #[serde(default)]
    pub folder_id: Option<Uuid>,
    #[serde(default)]
    pub definition: WorkflowDefinitionDto,
}

fn inactive() -> WorkflowStatus {
    WorkflowStatus::Inactive
}

// ----------------------------------------------------------------- folders

/// A folder of the workflow list. Folders only organize: workflows refer to each other by id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WorkflowFolderDto {
    pub id: Uuid,
    /// Unique among its siblings (ignoring case).
    pub name: String,
    /// Enclosing folder (absent = root).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /workflow-folders` and `PUT /workflow-folders/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WorkflowFolderInput {
    pub name: String,
    /// Enclosing folder (`null` = root); must exist.
    #[serde(default)]
    pub parent_id: Option<Uuid>,
}

/// Body of `PATCH /workflows/{id}/folder`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct MoveWorkflowFolderRequest {
    /// Target folder, or `null` for the root.
    #[serde(default)]
    pub folder_id: Option<Uuid>,
}

/// Result of `POST /workflows/{id}/validate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ValidationResultDto {
    pub valid: bool,
    pub issues: Vec<ValidationIssue>,
}

/// JSON body of `POST /workflows/{id}/run`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct RunWorkflowRequest {
    /// Becomes `$input` (default `{}`).
    #[serde(default)]
    #[schema(value_type = Option<BTreeMap<String, serde_json::Value>>)]
    pub input: Option<serde_json::Value>,
}

/// Body of `POST /events/emit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EmitEventRequest {
    /// A `custom.*` event name.
    pub name: String,
    #[serde(default)]
    pub data: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EmitEventResponse {
    pub spawned_job_ids: Vec<Uuid>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_strings() {
        for status in [
            WorkflowStatus::Active,
            WorkflowStatus::Inactive,
            WorkflowStatus::Invalid,
        ] {
            assert_eq!(status.as_str().parse::<WorkflowStatus>().unwrap(), status);
            assert_eq!(serde_json::to_value(status).unwrap(), status.as_str());
        }
        assert!("paused".parse::<WorkflowStatus>().is_err());
    }

    #[test]
    fn issue_display() {
        assert_eq!(
            ValidationIssue::node("a", Some("input.text"), "required").to_string(),
            "a.input.text: required"
        );
        assert_eq!(
            ValidationIssue::field("cron", "bad").to_string(),
            "cron: bad"
        );
    }
}
