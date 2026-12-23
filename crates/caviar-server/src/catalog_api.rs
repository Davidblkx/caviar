//! Catalogs for the Studio (`GET /api/v1/nodes/catalog`, `/events/catalog` and
//! `/expressions/functions`) and `POST /api/v1/expressions/validate`.

use axum::Json;
use axum::extract::State;
use caviar_core::events::EventCatalogEntry;
use caviar_core::expr::{ExprError, Func, parse_expr};
use caviar_core::interpolate::{InterpError, validate_template};
use caviar_core::node::{
    NodeBranch, NodeCatalogEntry, NodeCategory, NodeField, NodeFieldType, NodeFieldUnit,
    RetryPolicy,
};
use caviar_core::workflow::WorkflowRecord;
use caviar_protocol::workflows::{
    EventCatalogEntryDto, ExpectedJsonKindDto, ExprFunctionDto, ExpressionModeDto, NodeBranchDto,
    NodeCatalogEntryDto, NodeCategoryDto, NodeFieldDto, NodeFieldTypeDto, NodeFieldUnitDto,
    RetryPolicyDto, ValidateExpressionRequest, ValidateExpressionResponse,
};
use caviar_storage::workflows::WorkflowRepo;
use rr_value::RRValue;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;
use crate::auth::RequireRead;
use crate::error::{ApiError, ApiJson};

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(nodes_catalog))
        .routes(routes!(events_catalog))
        .routes(routes!(expression_functions))
        .routes(routes!(validate_expression))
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
        unit: field.unit.map(|u| match u {
            NodeFieldUnit::Seconds => NodeFieldUnitDto::Seconds,
            NodeFieldUnit::Hours => NodeFieldUnitDto::Hours,
        }),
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
            NodeCategory::Tickets => NodeCategoryDto::Tickets,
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

#[utoipa::path(get, path = "/expressions/functions", responses((status = 200, body = Vec<ExprFunctionDto>)), tag = "catalog")]
async fn expression_functions(_auth: RequireRead) -> Json<Vec<ExprFunctionDto>> {
    Json(
        Func::catalog()
            .iter()
            .map(|meta| ExprFunctionDto {
                name: meta.name.into(),
                category: meta.category.into(),
                signature: meta.signature.into(),
                description: meta.description.into(),
                example: meta.example.into(),
            })
            .collect(),
    )
}

/// Checks the syntax of an expression, template or JSON field without evaluating it.
#[utoipa::path(post, path = "/expressions/validate", request_body = ValidateExpressionRequest, responses((status = 200, body = ValidateExpressionResponse)), tag = "catalog")]
async fn validate_expression(
    _auth: RequireRead,
    ApiJson(req): ApiJson<ValidateExpressionRequest>,
) -> Json<ValidateExpressionResponse> {
    let kind = req.expected_json_kind.unwrap_or_default();
    Json(match validate_source(&req.source, req.mode, kind) {
        Ok(()) => ValidateExpressionResponse {
            valid: true,
            error: None,
            pos: None,
        },
        Err((error, pos)) => ValidateExpressionResponse {
            valid: false,
            error: Some(error),
            pos,
        },
    })
}

/// An error message and, when known, its character offset in the source.
pub(crate) type SyntaxProblem = (String, Option<usize>);

/// Checks the syntax of a field's text. `expected_json_kind` only matters for JSON.
pub(crate) fn validate_source(
    source: &str,
    mode: ExpressionModeDto,
    expected_json_kind: ExpectedJsonKindDto,
) -> Result<(), SyntaxProblem> {
    match mode {
        ExpressionModeDto::Expression => check_expression(source),
        ExpressionModeDto::Template => check_templates(&RRValue::from(source)),
        ExpressionModeDto::Json => check_json(source, expected_json_kind),
    }
}

fn check_expression(source: &str) -> Result<(), SyntaxProblem> {
    parse_expr(source).map(|_| ()).map_err(|e| match e {
        ExprError::Syntax { pos, message } => (message, Some(pos)),
        other => (other.to_string(), None),
    })
}

fn check_templates(value: &RRValue) -> Result<(), SyntaxProblem> {
    validate_template(value).map_err(|e| match e {
        InterpError::Syntax { message, .. } => (message, None),
        other => (other.to_string(), None),
    })
}

fn check_json(source: &str, expected: ExpectedJsonKindDto) -> Result<(), SyntaxProblem> {
    // An empty field is an unset one.
    if source.trim().is_empty() {
        return Ok(());
    }
    let value: serde_json::Value = serde_json::from_str(source)
        .map_err(|e| (e.to_string(), Some(json_error_pos(source, &e))))?;
    match expected {
        ExpectedJsonKindDto::Array if !value.is_array() => {
            return Err(("Expected a JSON array".into(), Some(0)));
        }
        ExpectedJsonKindDto::Map if !value.is_object() => {
            return Err(("Expected a JSON object".into(), Some(0)));
        }
        _ => {}
    }
    let value: RRValue = serde_json::from_value(value).map_err(|e| (e.to_string(), None))?;
    check_templates(&value)
}

/// Character offset of a `serde_json` error, which reports a 1-based line and byte column.
fn json_error_pos(source: &str, error: &serde_json::Error) -> usize {
    let line_start: usize = source
        .split_inclusive('\n')
        .take(error.line().saturating_sub(1))
        .map(str::len)
        .sum();
    let offset = line_start + error.column().saturating_sub(1);
    source
        .char_indices()
        .take_while(|(i, _)| *i < offset)
        .count()
}
