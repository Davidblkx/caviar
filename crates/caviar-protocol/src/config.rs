//! Runtime configuration DTOs (`/api/v1/config`).

use serde::{Deserialize, Serialize};

/// Type and constraints of a configuration value, mirroring the core schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(tag = "kind", content = "params", rename_all = "snake_case")]
pub enum ConfigFieldTypeDto {
    String,
    Int { min: Option<i64>, max: Option<i64> },
    Float,
    Bool,
    Enum(Vec<String>),
}

/// One configurable setting, used to render the settings form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ConfigFieldSchemaDto {
    pub section: String,
    pub path: String,
    pub label: String,
    pub description: String,
    pub value_type: ConfigFieldTypeDto,
    pub default: serde_json::Value,
    pub is_secret: bool,
}

/// `GET`/`PUT /api/v1/config` response. Configured secrets read as `"**HIDDEN**"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ConfigResponse {
    pub values: serde_json::Value,
    pub schema: Vec<ConfigFieldSchemaDto>,
}

/// `PUT /api/v1/config` body. Send `"**HIDDEN**"` to keep a secret, `""` to clear it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct UpdateConfigRequest {
    pub values: serde_json::Value,
}
