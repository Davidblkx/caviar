//! Job lifecycle enums shared by storage, engine and API.

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! string_enum {
    ($(#[$doc:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$(Self::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($text => Ok(Self::$variant),)+
                    other => Err(format!(concat!("unknown ", stringify!($name), " `{}`"), other)),
                }
            }
        }
    };
}

string_enum!(
    /// State of a job still in the `jobs` table.
    JobStatus {
        Ready => "ready",
        Running => "running",
        WaitingUser => "waiting_user",
        WaitingRetry => "waiting_retry",
        WaitingTime => "waiting_time",
        // A `for_each` step waits for its child jobs.
        WaitingChildren => "waiting_children",
        DebugPaused => "debug_paused",
        Failed => "failed",
    }
);

string_enum!(
    /// Final state of an archived job.
    HistoryStatus {
        Completed => "completed",
        Failed => "failed",
        Cancelled => "cancelled",
    }
);

string_enum!(
    /// What started a job.
    TriggerKind {
        Manual => "manual",
        Cron => "cron",
        Event => "event",
        // A child job spawned by a `for_each` step.
        SubJob => "sub_job",
    }
);

string_enum!(
    /// How to retry a failed job.
    RetryMode {
        // Re-run the failed node with the job's original snapshot.
        Step => "step",
        // Restart from the entry node on the workflow's latest version.
        Latest => "latest",
    }
);

// ----------------------------------------------------------------- DTOs

/// A job still in the queue (`GET /jobs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct JobSummaryDto {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub status: JobStatus,
    pub trigger_kind: TriggerKind,
    pub trigger_source: String,
    pub correlation_id: Uuid,
    pub event_depth: u32,
    pub current_node_id: String,
    pub attempt: u32,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    /// Title of the prompt while `waiting_user`.
    pub waiting_title: Option<String>,
    /// For a `for_each` child job: the parent job, its node and the element index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_job_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_index: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A child job of a `for_each` step (`GET /jobs/{id}/children`), live or archived.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ChildJobDto {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    /// The parent's `for_each` node.
    pub parent_node_id: String,
    /// Position of the element (0-based).
    pub item_index: i64,
    /// One run of the step; a retried step starts a new batch (ids sort by time).
    pub batch_id: Uuid,
    /// A live status (`ready`, `running`, `waiting_*`, `failed`) or an archived one
    /// (`completed`, `failed`, `cancelled`).
    pub status: String,
    /// Still in the queue (`/jobs/{id}`) rather than archived (`/history/{id}`).
    pub live: bool,
    pub last_error: Option<String>,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

/// `GET /jobs` response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct JobListResponse {
    pub jobs: Vec<JobSummaryDto>,
    /// Jobs waiting for a person, whatever the filters.
    pub waiting_user_count: u64,
}

/// `GET /jobs/{id}`: the job with its data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct JobDetailDto {
    pub job: JobSummaryDto,
    pub input: serde_json::Value,
    /// Node id → `{ branch, value }`.
    pub results: serde_json::Value,
    /// Executed steps, oldest first.
    pub trace: serde_json::Value,
    /// The workflow graph this job runs.
    pub workflow_snapshot: serde_json::Value,
    /// Prompt shown while `waiting_user`.
    pub waiting_prompt: Option<serde_json::Value>,
}

#[derive(
    Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema, utoipa::IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct JobListQuery {
    pub status: Option<JobStatus>,
    pub workflow_id: Option<Uuid>,
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: u32,
}

/// Body of `POST /jobs/{id}/retry`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct RetryJobRequest {
    pub mode: RetryMode,
}

/// A file in a job workspace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WorkspaceFileDto {
    pub name: String,
    /// Path relative to the workspace, `/`-separated.
    pub rel_path: String,
    pub size_bytes: u64,
    pub modified_at: DateTime<Utc>,
}

/// A file uploaded with a run or a resume (also the `file_upload` resume payload).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct UploadedFileDto {
    pub filename: String,
    pub rel_path: String,
    pub size_bytes: u64,
}

/// An archived job (`GET /history`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct HistoryEntryDto {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub trigger_kind: TriggerKind,
    pub trigger_source: String,
    pub correlation_id: Uuid,
    pub status: HistoryStatus,
    pub last_error: Option<String>,
    /// For a `for_each` child job: the parent job, its node and the element index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_job_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_index: Option<i64>,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
}

/// `GET /history/{id}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct HistoryDetailDto {
    pub entry: HistoryEntryDto,
    pub input: serde_json::Value,
    pub output: serde_json::Value,
    pub trace: serde_json::Value,
    /// The workflow graph the job ran (`{}` if archived before this was kept).
    pub workflow_snapshot: serde_json::Value,
    /// Node id → last `{ branch, value }`.
    pub results: serde_json::Value,
}

/// The job part of a run export, in one shape for live and archived jobs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct RunExportMetaDto {
    pub id: Uuid,
    /// Still in the queue rather than archived.
    pub live: bool,
    /// A Studio debug session.
    pub is_debug: bool,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    /// A `JobStatus` while live, else a `HistoryStatus`.
    pub status: String,
    pub trigger_kind: TriggerKind,
    pub trigger_source: String,
    pub correlation_id: Uuid,
    pub current_node_id: Option<String>,
    pub attempt: Option<u32>,
    pub last_error: Option<String>,
    pub parent_job_id: Option<Uuid>,
    pub parent_node_id: Option<String>,
    pub item_index: Option<i64>,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

/// `GET /jobs/{id}/export`: a self-contained run without its secrets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct RunExportDto {
    /// Version of this format (currently `1`).
    pub export_version: u32,
    pub exported_at: DateTime<Utc>,
    pub caviar_version: String,
    /// How many secret-looking values were replaced with `[REDACTED]`.
    pub redacted_keys_count: usize,
    pub job: RunExportMetaDto,
    pub workflow_snapshot: serde_json::Value,
    pub input: serde_json::Value,
    /// Only for archived jobs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<serde_json::Value>,
    pub trace: serde_json::Value,
    pub results: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ChildJobDto>,
}

#[derive(
    Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema, utoipa::IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct HistoryQuery {
    pub status: Option<HistoryStatus>,
    pub workflow_id: Option<Uuid>,
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: u32,
}

/// A remembered `deduplicate` key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DedupEntryDto {
    pub scope: String,
    pub key: String,
    pub metadata: Option<serde_json::Value>,
    pub created_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
}

/// The active (non-expired) keys of one deduplication scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DedupScopeSummaryDto {
    pub scope: String,
    pub count: u64,
    pub last_created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DedupScopeClearResponse {
    /// Number of keys forgotten.
    pub deleted: u64,
}

#[derive(
    Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema, utoipa::IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct DedupScopesQuery {
    /// Only scopes starting with this, e.g. `proton_reader:`.
    pub prefix: Option<String>,
}

#[derive(
    Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema, utoipa::IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct DedupQuery {
    pub scope: Option<String>,
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_roundtrip() {
        for s in JobStatus::ALL {
            assert_eq!(s.as_str().parse::<JobStatus>().unwrap(), *s);
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        for s in HistoryStatus::ALL {
            assert_eq!(s.as_str().parse::<HistoryStatus>().unwrap(), *s);
        }
        for s in TriggerKind::ALL {
            assert_eq!(s.as_str().parse::<TriggerKind>().unwrap(), *s);
        }
        assert_eq!("latest".parse::<RetryMode>().unwrap(), RetryMode::Latest);
        assert!("done".parse::<JobStatus>().is_err());
    }
}
