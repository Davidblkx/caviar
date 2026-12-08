//! Live updates pushed on `GET /api/v1/stream`. Each event's SSE `event:` name is its
//! `type` (e.g. `job.updated`); the `data:` line is this JSON.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::jobs::{HistoryStatus, JobStatus};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(tag = "type")]
pub enum SseEvent {
    /// A job was created or changed state.
    #[serde(rename = "job.updated")]
    JobUpdated {
        job_id: Uuid,
        workflow_id: Uuid,
        status: JobStatus,
        #[serde(default)]
        is_debug: bool,
    },
    /// A node finished one execution.
    #[serde(rename = "job.step")]
    JobStep {
        job_id: Uuid,
        workflow_id: Uuid,
        node_id: String,
        /// Outcome kind: `next`, `complete`, `wait_user`, `wait_until`, `retry` or `fail`.
        outcome: String,
        branch: Option<String>,
        #[serde(default)]
        is_debug: bool,
    },
    /// A job paused for a person.
    #[serde(rename = "job.waiting_user")]
    JobWaitingUser {
        job_id: Uuid,
        workflow_id: Uuid,
        node_id: String,
        title: String,
    },
    /// A job finished and moved to history.
    #[serde(rename = "job.archived")]
    JobArchived {
        job_id: Uuid,
        workflow_id: Uuid,
        status: HistoryStatus,
    },
    /// Finance or package data changed; refetch that domain.
    #[serde(rename = "domain.changed")]
    DomainChanged { domain: String },
}

impl SseEvent {
    /// The SSE `event:` name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::JobUpdated { .. } => "job.updated",
            Self::JobStep { .. } => "job.step",
            Self::JobWaitingUser { .. } => "job.waiting_user",
            Self::JobArchived { .. } => "job.archived",
            Self::DomainChanged { .. } => "domain.changed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tagged_json() {
        let event = SseEvent::DomainChanged {
            domain: "finance".into(),
        };
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            serde_json::json!({ "type": "domain.changed", "domain": "finance" })
        );
        assert_eq!(event.name(), "domain.changed");
        let job = SseEvent::JobUpdated {
            job_id: Uuid::nil(),
            workflow_id: Uuid::nil(),
            status: JobStatus::WaitingUser,
            is_debug: false,
        };
        let json = serde_json::to_value(&job).unwrap();
        assert_eq!(json["type"], job.name());
        assert_eq!(json["status"], "waiting_user");
    }
}
