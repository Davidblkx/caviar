//! `GET /api/v1/nodes/catalog` and `GET /api/v1/events/catalog`.

use axum::Json;
use axum::extract::State;
use caviar_core::events::EventCatalogEntry;
use caviar_core::node::{
    NodeBranch, NodeCatalogEntry, NodeCategory, NodeField, NodeFieldType, RetryPolicy,
};
use caviar_core::workflow::WorkflowRecord;
use caviar_protocol::workflows::{
    EventCatalogEntryDto, NodeBranchDto, NodeCatalogEntryDto, NodeCategoryDto, NodeFieldDto,
    NodeFieldTypeDto, RetryPolicyDto,
};
use caviar_storage::workflows::WorkflowRepo;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;
use crate::auth::RequireRead;
use crate::error::ApiError;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(nodes_catalog))
        .routes(routes!(events_catalog))
}

pub fn field_dto(field: NodeField) -> NodeFieldDto {
    NodeFieldDto {
        name: field.name,
        value_type: match field.value_type {
            NodeFieldType::Int => NodeFieldTypeDto::Int,
            NodeFieldType::Float => NodeFieldTypeDto::Float,
            NodeFieldType::String => NodeFieldTypeDto::String,
            NodeFieldType::Bool => NodeFieldTypeDto::Bool,
            NodeFieldType::Array => NodeFieldTypeDto::Array,
            NodeFieldType::Map => NodeFieldTypeDto::Map,
            NodeFieldType::Any => NodeFieldTypeDto::Any,
        },
        description: field.description,
        required: field.required,
        default: field.default.and_then(|v| serde_json::to_value(v).ok()),
    }
}

pub fn branch_dto(branch: NodeBranch) -> NodeBranchDto {
    NodeBranchDto {
        key: branch.key,
        label: branch.label,
        description: branch.description,
        output: branch.output.into_iter().map(field_dto).collect(),
    }
}

pub fn retry_dto(policy: RetryPolicy) -> RetryPolicyDto {
    RetryPolicyDto {
        max_attempts: policy.max_attempts,
        base_delay_secs: policy.base_delay_secs,
        backoff_multiplier: policy.backoff_multiplier,
        max_delay_secs: policy.max_delay_secs,
    }
}

fn node_dto(entry: NodeCatalogEntry) -> NodeCatalogEntryDto {
    NodeCatalogEntryDto {
        key: entry.key,
        name: entry.name,
        category: match entry.category {
            NodeCategory::Flow => NodeCategoryDto::Flow,
            NodeCategory::Human => NodeCategoryDto::Human,
            NodeCategory::IoExternal => NodeCategoryDto::IoExternal,
            NodeCategory::Finance => NodeCategoryDto::Finance,
            NodeCategory::Packages => NodeCategoryDto::Packages,
        },
        description: entry.description,
        inputs: entry.inputs.into_iter().map(field_dto).collect(),
        branches: entry.branches.into_iter().map(branch_dto).collect(),
        default_retry_policy: retry_dto(entry.default_retry_policy),
    }
}

fn event_dto(entry: EventCatalogEntry) -> EventCatalogEntryDto {
    EventCatalogEntryDto {
        name: entry.name,
        category: entry.category,
        description: entry.description,
        payload_fields: entry.payload_fields.into_iter().map(field_dto).collect(),
    }
}

#[utoipa::path(get, path = "/nodes/catalog", responses((status = 200, body = Vec<NodeCatalogEntryDto>)), tag = "catalog")]
async fn nodes_catalog(
    State(state): State<AppState>,
    _auth: RequireRead,
) -> Json<Vec<NodeCatalogEntryDto>> {
    Json(
        state
            .registry
            .all_metadata()
            .into_iter()
            .map(node_dto)
            .collect(),
    )
}

#[utoipa::path(get, path = "/events/catalog", responses((status = 200, body = Vec<EventCatalogEntryDto>)), tag = "catalog")]
async fn events_catalog(
    State(state): State<AppState>,
    _auth: RequireRead,
) -> Result<Json<Vec<EventCatalogEntryDto>>, ApiError> {
    let rows = WorkflowRepo::new(state.db.clone()).list().await?;
    // Unreadable definitions only lose their custom-event suggestions.
    let records: Vec<WorkflowRecord> = rows
        .into_iter()
        .filter_map(|row| WorkflowRecord::from_row(row).ok())
        .collect();
    let entries = state.events.entries_with_custom(
        records
            .iter()
            .map(|r| (&r.definition, r.subscribed_events.as_slice())),
    );
    Ok(Json(entries.into_iter().map(event_dto).collect()))
}
