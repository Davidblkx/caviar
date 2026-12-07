//! Workflow status, validation diagnostics and node/event catalog DTOs.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Only `active` workflows run; drafts may be saved as `inactive` or `invalid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeCategoryDto {
    Flow,
    Human,
    IoExternal,
    Finance,
    Packages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeFieldDto {
    pub name: String,
    pub value_type: NodeFieldTypeDto,
    pub description: String,
    pub required: bool,
    pub default: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeBranchDto {
    pub key: String,
    pub label: String,
    pub description: String,
    pub output: Vec<NodeFieldDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetryPolicyDto {
    pub max_attempts: u32,
    pub base_delay_secs: u64,
    pub backoff_multiplier: f64,
    pub max_delay_secs: u64,
}

/// `GET /api/v1/nodes/catalog` entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventCatalogEntryDto {
    pub name: String,
    /// `system`, `finance`, `packages` or `custom`.
    pub category: String,
    pub description: String,
    pub payload_fields: Vec<NodeFieldDto>,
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
