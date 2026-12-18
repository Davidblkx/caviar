//! Complex Types: named, reusable structs (field lists) and enums (option lists), shared by
//! every workflow or local to one.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Whether a Complex Type is a struct (fields) or an enum (options).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CustomTypeKind {
    #[default]
    Struct,
    Enum,
}

impl CustomTypeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Struct => "struct",
            Self::Enum => "enum",
        }
    }
}

impl std::str::FromStr for CustomTypeKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "struct" => Ok(Self::Struct),
            "enum" => Ok(Self::Enum),
            other => Err(format!("unknown type kind `{other}`")),
        }
    }
}

/// One option of an enum type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EnumOptionSpec {
    pub value: String,
    /// When to choose it (guidance for people and for AI classification).
    #[serde(default)]
    pub description: String,
}

/// The type of one field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TypeFieldKind {
    String,
    Integer,
    Number,
    Boolean,
    /// A string restricted to `values`.
    Enum {
        values: Vec<String>,
    },
    /// A list whose elements all have the `items` type.
    Array {
        #[schema(no_recursion)]
        items: Box<TypeFieldKind>,
    },
    /// A struct type, nested (cycles are rejected).
    Struct {
        type_id: Uuid,
    },
    /// One of the options of an enum type.
    EnumRef {
        type_id: Uuid,
    },
}

/// One field of a Complex Type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TypeFieldSpec {
    /// Identifier: `[a-zA-Z_][a-zA-Z0-9_]*`.
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub required: bool,
    pub field_type: TypeFieldKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CustomTypeDto {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub kind: CustomTypeKind,
    /// Empty for enums.
    pub fields: Vec<TypeFieldSpec>,
    /// Empty for structs.
    pub enum_values: Vec<EnumOptionSpec>,
    /// Optional folder (`None` = root).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<Uuid>,
    /// Owning workflow for workflow-local types (`None` = global).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /types` and `PUT /types/{id}` (full replacement; `kind` and `workflow_id`
/// cannot change).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CustomTypeInput {
    /// Letters, digits, `_` and `-`; at most 64 characters; unique within its folder
    /// or workflow (ignoring case).
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub kind: CustomTypeKind,
    /// Structs need at least one field.
    #[serde(default)]
    pub fields: Vec<TypeFieldSpec>,
    /// Enums need at least one option, each with a different `value`.
    #[serde(default)]
    pub enum_values: Vec<EnumOptionSpec>,
    /// Optional folder (`None` = root).
    #[serde(default)]
    pub folder_id: Option<Uuid>,
    /// Owning workflow for workflow-local types (`None` = global). Cannot be combined with
    /// `folder_id`.
    #[serde(default)]
    pub workflow_id: Option<Uuid>,
}

/// Query parameters for `GET /types`.
#[derive(
    Debug,
    Clone,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    utoipa::ToSchema,
    utoipa::IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct TypeListQuery {
    /// Also list this workflow's local types. Without it, only global types are listed.
    pub workflow_id: Option<Uuid>,
    /// With `workflow_id`: leave the global types out.
    #[serde(default)]
    pub local_only: bool,
}

/// Body of `POST /types/{id}/promote`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PromoteTypeRequest {
    /// Target global folder (`None` = root).
    #[serde(default)]
    pub folder_id: Option<Uuid>,
}

/// A folder of Complex Types. Folders only organize the list and scope type names: types are
/// always referenced by id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TypeFolderDto {
    pub id: Uuid,
    pub name: String,
    /// Parent folder (`None` = root).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /type-folders` and `PUT /type-folders/{id}` (full replacement).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TypeFolderInput {
    /// Unique among its siblings (ignoring case).
    pub name: String,
    /// Parent folder (`None` = root).
    #[serde(default)]
    pub parent_id: Option<Uuid>,
}

/// Body of `PATCH /types/{id}/folder`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct MoveTypeFolderRequest {
    /// Target folder, or `null` to move the type to root.
    #[serde(default)]
    pub folder_id: Option<Uuid>,
}

/// One type inside a batch creation request.
///
/// `client_id` is a placeholder chosen by the caller, unique within the batch. Other items
/// of the same batch may refer to it through `struct` or `enum_ref` fields; the server allocates a fresh
/// id for every created type and rewrites those references before persisting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BatchCreateTypeItem {
    pub client_id: Uuid,
    #[serde(flatten)]
    pub input: CustomTypeInput,
}

/// Body of `POST /types/batch`: types created together, atomically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BatchCreateTypesRequest {
    pub items: Vec<BatchCreateTypeItem>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn field_kinds_are_tagged() {
        let id = Uuid::nil();
        let field: TypeFieldSpec = serde_json::from_value(json!({
            "name": "lines",
            "field_type": { "kind": "array", "items": { "kind": "struct", "type_id": id } }
        }))
        .unwrap();
        assert_eq!(
            field,
            TypeFieldSpec {
                name: "lines".into(),
                description: String::new(),
                required: false,
                field_type: TypeFieldKind::Array {
                    items: Box::new(TypeFieldKind::Struct { type_id: id })
                },
            }
        );
        assert_eq!(
            serde_json::to_value(TypeFieldKind::Enum {
                values: vec!["a".into()]
            })
            .unwrap(),
            json!({ "kind": "enum", "values": ["a"] })
        );
        assert_eq!(
            serde_json::to_value(TypeFieldKind::String).unwrap(),
            json!({ "kind": "string" })
        );
    }
}
