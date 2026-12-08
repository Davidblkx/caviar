//! Persistent file DTOs (`/api/v1/files`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Metadata of a persistent file. Download it with `GET /api/v1/files/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct StoredFileDto {
    pub id: Uuid,
    pub original_filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
    /// Lowercase hex SHA-256 of the content.
    pub sha256: String,
    pub created_at: DateTime<Utc>,
}
