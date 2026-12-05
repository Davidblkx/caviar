//! SQLite persistence layer for Caviar (`queue_jobs`, `job_history`,
//! `trigger_state`, `processed_events`, and authentication tables).
//!
//! Implemented in Milestone 1.

use caviar_protocol::JobId;
use thiserror::Error;

/// Storage error type expanded in Milestone 1.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("storage backend not yet initialized")]
    Uninitialized,

    #[error("job '{0}' was not found")]
    JobNotFound(JobId),
}
