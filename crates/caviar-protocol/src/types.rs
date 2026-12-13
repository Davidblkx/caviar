//! Complex Types ("structs"): named, reusable field lists shared by every workflow.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
    /// Another Complex Type, nested (cycles are rejected).
    Struct {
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
    pub fields: Vec<TypeFieldSpec>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /types` and `PUT /types/{id}` (full replacement).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CustomTypeInput {
    /// Letters, digits, `_` and `-`; at most 64 characters; unique.
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub fields: Vec<TypeFieldSpec>,
}

/// One type inside a batch creation request.
///
/// `client_id` is a placeholder chosen by the caller, unique within the batch. Other items
/// of the same batch may refer to it through `struct` fields; the server allocates a fresh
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
