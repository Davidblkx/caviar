//! Shared protocol DTOs, identifiers, and status enums used across
//! the Caviar server, web dashboard, and future mobile clients.

pub mod finance;

pub use finance::*;

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use uuid::Uuid;

/// Time-ordered unique identifier (UUID v7) for a workflow queue job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JobId(Uuid);

impl JobId {
    /// Generates a new time-ordered UUID v7 job identifier.
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }

    /// Returns the inner [`Uuid`].
    #[must_use]
    pub const fn into_inner(self) -> Uuid {
        self.0
    }

    /// Borrows the inner [`Uuid`].
    #[must_use]
    pub const fn as_uuid(&self) -> &Uuid {
        &self.0
    }
}

impl Default for JobId {
    fn default() -> Self {
        Self::new()
    }
}

impl From<Uuid> for JobId {
    fn from(value: Uuid) -> Self {
        Self(value)
    }
}

impl FromStr for JobId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(Uuid::parse_str(s)?))
    }
}

impl fmt::Display for JobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Lifecycle state of an active job in `queue_jobs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Pending,
    Running,
    WaitingRetry,
    WaitingInput,
    DeadLetter,
}

impl JobStatus {
    /// Returns the canonical snake_case database/API string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::WaitingRetry => "waiting_retry",
            Self::WaitingInput => "waiting_input",
            Self::DeadLetter => "dead_letter",
        }
    }
}

impl fmt::Display for JobStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for JobStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "running" => Ok(Self::Running),
            "waiting_retry" => Ok(Self::WaitingRetry),
            "waiting_input" => Ok(Self::WaitingInput),
            "dead_letter" => Ok(Self::DeadLetter),
            other => Err(format!("unknown job status: '{other}'")),
        }
    }
}

/// Terminal state of a completed or stopped job in `job_history`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryStatus {
    Completed,
    Failed,
    Cancelled,
}

impl HistoryStatus {
    /// Returns the canonical snake_case database/API string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

impl fmt::Display for HistoryStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for HistoryStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(format!("unknown history status: '{other}'")),
        }
    }
}

/// Status of the most recent execution of a trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerRunStatus {
    Idle,
    Ok,
    Error,
}

impl TriggerRunStatus {
    /// Returns the canonical snake_case database/API string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Ok => "ok",
            Self::Error => "error",
        }
    }
}

impl fmt::Display for TriggerRunStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TriggerRunStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "idle" => Ok(Self::Idle),
            "ok" => Ok(Self::Ok),
            "error" => Ok(Self::Error),
            other => Err(format!("unknown trigger status: '{other}'")),
        }
    }
}

/// Execution record for a single node attempt within a job's lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeTraceEntry {
    pub node_id: String,
    pub step_index: usize,
    pub attempt: u32,
    pub outcome: String,
    pub duration_ms: u64,
    pub error: Option<String>,
    pub finished_at_ms: i64,
}

/// Response returned by `GET /api/v1/healthz`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
}

/// Standard JSON error payload returned by `/api/v1/*` endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiErrorResponse {
    pub error: String,
}

/// Authentication mechanism used by an API caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    Session,
    ApiToken,
}

/// Payload for `POST /api/v1/auth/login`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRequest {
    pub password: String,
}

/// Response returned by `GET /api/v1/auth/me` and `POST /api/v1/auth/login`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthMeResponse {
    pub authenticated: bool,
    pub auth_kind: AuthKind,
}

/// Payload for `POST /api/v1/tokens`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateTokenRequest {
    pub name: String,
    #[serde(default)]
    pub expires_in_days: Option<u32>,
}

/// Public metadata for a long-lived Bearer API token (never includes hash or raw secret).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiTokenSummary {
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    pub expires_at_ms: Option<i64>,
    pub revoked_at_ms: Option<i64>,
    pub last_used_at_ms: Option<i64>,
    pub created_at_ms: i64,
}

/// Response returned once by `POST /api/v1/tokens` with the copy-once plaintext token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateTokenResponse {
    pub token: ApiTokenSummary,
    pub plaintext_token: String,
}

/// Trigger summary returned by `GET /api/v1/triggers`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerSummary {
    pub id: String,
    pub schedule: String,
    pub last_run_at_ms: Option<i64>,
    pub last_status: TriggerRunStatus,
    pub last_error: Option<String>,
    pub cursor: JsonValue,
}

/// Response returned by `POST /api/v1/triggers/{id}/run`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerRunResponse {
    pub trigger_id: String,
    pub jobs_enqueued: usize,
    pub events_skipped: usize,
}

/// Clickable external link shown on a human-intervention prompt card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanInputLink {
    pub label: String,
    pub url: String,
}

/// Custom form field requested by a `human_input` workflow step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanInputField {
    pub key: String,
    pub label: String,
    #[serde(default = "default_field_string")]
    pub field_type: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub placeholder: Option<String>,
}

fn default_field_string() -> String {
    "string".to_string()
}

/// Structured prompt persisted on a `waiting_input` queue job for operator action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanInputRequest {
    pub title: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub links: Vec<HumanInputLink>,
    #[serde(default)]
    pub accept_file: bool,
    #[serde(default)]
    pub accepted_extensions: Vec<String>,
    #[serde(default)]
    pub fields: Vec<HumanInputField>,
}

/// Response returned by `POST /api/v1/queue/{id}/submit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanInputSubmitResponse {
    pub job_id: JobId,
    pub completed: bool,
    pub files: Vec<String>,
}

/// Active or dead-letter queue job returned by `GET /api/v1/queue` and `GET /api/v1/queue/{id}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueueJobSummary {
    pub id: JobId,
    pub topic: String,
    pub workflow_name: String,
    pub step_index: usize,
    pub current_node_id: String,
    pub status: JobStatus,
    pub attempt: u32,
    pub max_attempts: u32,
    pub next_run_at_ms: i64,
    pub trigger_source: String,
    pub metadata: JsonValue,
    pub node_trace: Vec<NodeTraceEntry>,
    pub last_error: Option<String>,
    #[serde(default)]
    pub input_request: Option<HumanInputRequest>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Response returned by `GET /api/v1/queue/{id}/files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFilesResponse {
    pub job_id: JobId,
    pub files: Vec<String>,
}

/// Read-only workspace text preview returned by `GET /api/v1/queue/{id}/files/{filename}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFileContentResponse {
    pub job_id: JobId,
    pub filename: String,
    pub content: String,
    pub truncated: bool,
}

/// Terminal job record returned by `GET /api/v1/history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntrySummary {
    pub id: JobId,
    pub topic: String,
    pub workflow_name: String,
    pub status: HistoryStatus,
    pub trigger_source: String,
    pub summary: JsonValue,
    pub node_trace: Vec<NodeTraceEntry>,
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
}

/// Paginated history list returned by `GET /api/v1/history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryListResponse {
    pub items: Vec<HistoryEntrySummary>,
    pub limit: u32,
    pub offset: u32,
}

/// Connection & authentication status for Proton Mail Bridge integration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonBridgeStatus {
    pub configured: bool,
    pub mode: String,
    pub reachable: bool,
    pub authenticated: bool,
    pub account: Option<String>,
    pub imap_ready: bool,
    pub error: Option<String>,
}

/// Ephemeral credentials submitted to authenticate Proton Mail Bridge in memory.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonAuthRequest {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub totp: Option<String>,
    #[serde(default)]
    pub mailbox_password: Option<String>,
}

impl fmt::Debug for ProtonAuthRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProtonAuthRequest")
            .field("email", &self.email)
            .field("password", &"<redacted>")
            .field("totp", &self.totp.as_ref().map(|_| "<redacted>"))
            .field(
                "mailbox_password",
                &self.mailbox_password.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Search parameters sent from Caviar to the Proton Mail Bridge HTTP sidecar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonSearchRequest {
    pub folder: String,
    pub lookback_hours: u64,
    #[serde(default)]
    pub sender_filter: String,
    #[serde(default)]
    pub subject_contains: String,
    #[serde(default)]
    pub require_pdf: bool,
}

/// Lightweight attachment descriptor returned by `POST /messages/search`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonAttachmentMeta {
    pub index: usize,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: usize,
}

/// Parsed email metadata & text body returned by `POST /messages/search` (no binary blobs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonMessageSummary {
    pub uid: u32,
    pub message_id: String,
    pub from: String,
    pub subject: String,
    pub date: Option<String>,
    pub body_text: String,
    pub attachments: Vec<ProtonAttachmentMeta>,
}

/// Response returned by `POST /messages/search` on the Proton Mail Bridge sidecar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonSearchResponse {
    pub uid_validity: Option<u32>,
    pub messages: Vec<ProtonMessageSummary>,
}

/// UI input type hint for a schema-driven node or trigger configuration field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigFieldType {
    String,
    Multiline,
    Integer,
    Boolean,
    Json,
}

/// Schema description for one configurable field on a trigger or node type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigFieldSchema {
    pub key: String,
    pub label: String,
    pub field_type: ConfigFieldType,
    pub required: bool,
    pub supports_templates: bool,
    pub description: String,
    #[serde(default)]
    pub default_value: Option<JsonValue>,
}

/// Documentation of one JSON output field emitted by a trigger or node type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputFieldSchema {
    pub key: String,
    pub description: String,
}

/// Static catalog metadata describing a registered node type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeTypeDescriptor {
    pub type_id: String,
    pub display_name: String,
    pub description: String,
    pub config_schema: Vec<ConfigFieldSchema>,
    pub outputs_schema: Vec<OutputFieldSchema>,
}

/// Static catalog metadata describing a registered trigger type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerTypeDescriptor {
    pub type_id: String,
    pub display_name: String,
    pub description: String,
    pub supports_schedule: bool,
    pub config_schema: Vec<ConfigFieldSchema>,
    pub outputs_schema: Vec<OutputFieldSchema>,
}

/// Response returned by `GET /api/v1/catalog`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogResponse {
    pub trigger_types: Vec<TriggerTypeDescriptor>,
    pub node_types: Vec<NodeTypeDescriptor>,
}

/// Per-step retry policy stored inside a workflow definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepRetryPolicy {
    pub max_attempts: u32,
    pub base_delay_secs: u64,
    pub max_delay_secs: u64,
}

impl Default for StepRetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            base_delay_secs: 30,
            max_delay_secs: 3600,
        }
    }
}

/// Trigger configuration embedded directly in a dynamic workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowTriggerDef {
    pub trigger_type: String,
    #[serde(default)]
    pub schedule_secs: Option<u64>,
    #[serde(default = "default_empty_object")]
    pub config: JsonValue,
}

/// Single ordered processing step inside a dynamic workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowStepDef {
    pub id: String,
    pub node_type: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_empty_object")]
    pub config: JsonValue,
    #[serde(default)]
    pub retry_policy: Option<StepRetryPolicy>,
    #[serde(default)]
    pub when: Option<String>,
}

/// Complete DB-stored workflow definition (owns its trigger + ordered steps).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDefinition {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub version: u32,
    pub trigger: WorkflowTriggerDef,
    pub steps: Vec<WorkflowStepDef>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Workflow summary including latest trigger run status for dashboard listing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowSummary {
    pub workflow: WorkflowDefinition,
    pub last_run_at_ms: Option<i64>,
    pub last_status: TriggerRunStatus,
    pub last_error: Option<String>,
    pub cursor: JsonValue,
}

/// Payload for `POST /api/v1/workflows` and `PUT /api/v1/workflows/{id}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertWorkflowRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub trigger: WorkflowTriggerDef,
    pub steps: Vec<WorkflowStepDef>,
}

/// Response returned by `POST /api/v1/workflows/{id}/run`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRunResponse {
    pub workflow_id: String,
    pub jobs_enqueued: usize,
    pub events_skipped: usize,
}

fn default_empty_object() -> JsonValue {
    JsonValue::Object(serde_json::Map::new())
}

const fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_id_generates_v7_and_roundtrips_json_and_str() {
        let id = JobId::new();
        assert_eq!(id.into_inner().get_version_num(), 7);

        let as_str = id.to_string();
        let from_str = JobId::from_str(&as_str).expect("parse job id");
        assert_eq!(from_str, id);

        let json = serde_json::to_string(&id).expect("serialize job id");
        let parsed: JobId = serde_json::from_str(&json).expect("deserialize job id");
        assert_eq!(parsed, id);
    }

    #[test]
    fn status_enums_roundtrip_snake_case() {
        for status in [
            JobStatus::Pending,
            JobStatus::Running,
            JobStatus::WaitingRetry,
            JobStatus::WaitingInput,
            JobStatus::DeadLetter,
        ] {
            let parsed = JobStatus::from_str(status.as_str()).expect("parse status");
            assert_eq!(parsed, status);
        }

        for status in [
            HistoryStatus::Completed,
            HistoryStatus::Failed,
            HistoryStatus::Cancelled,
        ] {
            let parsed = HistoryStatus::from_str(status.as_str()).expect("parse history status");
            assert_eq!(parsed, status);
        }

        for status in [
            TriggerRunStatus::Idle,
            TriggerRunStatus::Ok,
            TriggerRunStatus::Error,
        ] {
            let parsed = TriggerRunStatus::from_str(status.as_str()).expect("parse trigger status");
            assert_eq!(parsed, status);
        }

        assert_eq!(
            serde_json::to_string(&JobStatus::WaitingRetry).unwrap(),
            "\"waiting_retry\""
        );
        assert_eq!(
            serde_json::to_string(&HistoryStatus::Completed).unwrap(),
            "\"completed\""
        );
        assert_eq!(
            serde_json::to_string(&AuthKind::ApiToken).unwrap(),
            "\"api_token\""
        );
    }
}
