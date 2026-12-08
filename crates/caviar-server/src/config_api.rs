//! `GET`/`PUT /api/v1/config` (browser session only).

use axum::Json;
use axum::extract::State;
use caviar_core::config::{ConfigError, ConfigFieldSchema, ConfigFieldType};
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::config::{
    ConfigFieldSchemaDto, ConfigFieldTypeDto, ConfigResponse, UpdateConfigRequest,
};
use rr_value::RRValue;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;
use crate::auth::RequireSession;
use crate::error::{ApiError, ApiJson};

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(get_config, put_config))
}

fn to_json(value: &RRValue) -> Result<serde_json::Value, ApiError> {
    serde_json::to_value(value).map_err(ApiError::internal)
}

fn schema_dto(field: ConfigFieldSchema) -> Result<ConfigFieldSchemaDto, ApiError> {
    Ok(ConfigFieldSchemaDto {
        default: to_json(&field.default)?,
        section: field.section,
        path: field.path,
        label: field.label,
        description: field.description,
        value_type: match field.value_type {
            ConfigFieldType::String => ConfigFieldTypeDto::String,
            ConfigFieldType::Int { min, max } => ConfigFieldTypeDto::Int { min, max },
            ConfigFieldType::Float => ConfigFieldTypeDto::Float,
            ConfigFieldType::Bool => ConfigFieldTypeDto::Bool,
            ConfigFieldType::Enum(options) => ConfigFieldTypeDto::Enum(options),
        },
        is_secret: field.is_secret,
    })
}

async fn snapshot(state: &AppState) -> Result<ConfigResponse, ApiError> {
    let (values, schema) = state.config.redacted_snapshot().await;
    Ok(ConfigResponse {
        values: to_json(&values)?,
        schema: schema
            .into_iter()
            .map(schema_dto)
            .collect::<Result<_, _>>()?,
    })
}

#[utoipa::path(get, path = "/config", responses((status = 200, body = ConfigResponse)), tag = "config")]
async fn get_config(
    State(state): State<AppState>,
    _session: RequireSession,
) -> Result<Json<ConfigResponse>, ApiError> {
    Ok(Json(snapshot(&state).await?))
}

#[utoipa::path(put, path = "/config", request_body = UpdateConfigRequest, responses((status = 200, body = ConfigResponse), (status = 422, body = ApiErrorResponse)), tag = "config")]
async fn put_config(
    State(state): State<AppState>,
    _session: RequireSession,
    ApiJson(body): ApiJson<UpdateConfigRequest>,
) -> Result<Json<ConfigResponse>, ApiError> {
    let incoming: RRValue = serde_json::from_value(body.values)
        .map_err(|e| ApiError::bad_request(format!("Invalid config values: {e}")))?;
    state
        .config
        .update(incoming)
        .await
        .map_err(|err| match err {
            ConfigError::Validation(errors) => {
                let details = serde_json::to_value(&errors).unwrap_or_default();
                ApiError::unprocessable("invalid_config", "Some settings are invalid")
                    .with_details(details)
            }
            ConfigError::NotAnObject => ApiError::bad_request("`values` must be an object"),
            other => ApiError::internal(other),
        })?;
    tracing::info!("configuration updated");
    Ok(Json(snapshot(&state).await?))
}
