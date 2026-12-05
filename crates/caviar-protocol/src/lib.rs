//! Shared protocol DTOs, identifiers, and status enums used across
//! the Caviar server, web dashboard, and future mobile clients.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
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
    }
}
