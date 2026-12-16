//! Issue reports sent to GitHub.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// `GET /api/v1/integrations/github/status`. Never includes the access token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GitHubStatusDto {
    /// A token is set and the repository is valid.
    pub configured: bool,
    /// `owner/repo`, or the configured text if it is not a valid repository.
    pub repo: String,
    pub attachments_branch: String,
    pub default_labels: Vec<String>,
}

/// What a report is about; adds the label of the same name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitHubIssueKind {
    #[default]
    None,
    Bug,
    Enhancement,
}

/// A text or JSON file quoted in the issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GitHubTextAttachment {
    pub filename: String,
    pub content: String,
}

/// A screenshot uploaded to the attachments branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GitHubImageAttachment {
    pub filename: String,
    /// `image/png`, `image/jpeg`, `image/webp` or `image/gif`.
    pub content_type: String,
    /// Standard base64, without a `data:` prefix.
    pub data_base64: String,
}

/// Where the report was written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GitHubReportContext {
    #[serde(default)]
    pub screen: Option<String>,
    #[serde(default)]
    pub viewport: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
}

/// Body of `POST /api/v1/integrations/github/issues`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateGitHubIssueRequest {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub kind: GitHubIssueKind,
    #[serde(default)]
    pub context: GitHubReportContext,
    /// At most 5, of 512 KB each.
    #[serde(default)]
    pub text_attachments: Vec<GitHubTextAttachment>,
    /// At most 5, of 5 MB each.
    #[serde(default)]
    pub image_attachments: Vec<GitHubImageAttachment>,
    /// A live or archived job whose export (without secrets) is attached.
    #[serde(default)]
    pub attach_job_id: Option<Uuid>,
}

/// The created issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateGitHubIssueResponse {
    pub number: u64,
    pub html_url: String,
    pub uploaded_images: usize,
    /// Comments posted for attachments that did not fit in the issue.
    pub overflow_comments: usize,
    /// Set when the issue exists but some of those comments could not be posted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}
