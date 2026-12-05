//! Shared protocol DTOs, identifiers, and status enums used across
//! the Caviar server, web dashboard, and future mobile clients.

use std::fmt;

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

/// Terminal state of a completed or stopped job in `job_history`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryStatus {
    Completed,
    Failed,
    Cancelled,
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
    fn job_id_generates_v7_and_roundtrips_json() {
        let id = JobId::new();
        assert_eq!(id.into_inner().get_version_num(), 7);

        let json = serde_json::to_string(&id).expect("serialize job id");
        let parsed: JobId = serde_json::from_str(&json).expect("deserialize job id");
        assert_eq!(parsed, id);
    }

    #[test]
    fn status_enums_serialize_as_snake_case() {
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
