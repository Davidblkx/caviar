//! SQLite CRUD helpers for the `workflows` table.

use caviar_core::StoreError;
use caviar_protocol::{WorkflowDefinition, WorkflowStepDef, WorkflowTriggerDef};
use serde_json::Value as JsonValue;
use sqlx::Row;
use sqlx::sqlite::{SqlitePool, SqliteRow};

use crate::{map_sqlx_err, serialize_json};

pub(crate) async fn list_workflows(
    pool: &SqlitePool,
) -> Result<Vec<WorkflowDefinition>, StoreError> {
    let rows = sqlx::query(
        "SELECT
             id, name, enabled, version, trigger_type, trigger_schedule_secs,
             trigger_config_json, steps_json, created_at, updated_at
         FROM workflows
         ORDER BY id ASC",
    )
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_err)?;

    rows.into_iter().map(parse_workflow_row).collect()
}

pub(crate) async fn get_workflow(
    pool: &SqlitePool,
    workflow_id: &str,
) -> Result<Option<WorkflowDefinition>, StoreError> {
    let row = sqlx::query(
        "SELECT
             id, name, enabled, version, trigger_type, trigger_schedule_secs,
             trigger_config_json, steps_json, created_at, updated_at
         FROM workflows
         WHERE id = ?1",
    )
    .bind(workflow_id)
    .fetch_optional(pool)
    .await
    .map_err(map_sqlx_err)?;

    row.map(parse_workflow_row).transpose()
}

pub(crate) async fn create_workflow(
    pool: &SqlitePool,
    workflow: &WorkflowDefinition,
) -> Result<WorkflowDefinition, StoreError> {
    let trigger_config_json = serialize_json(&workflow.trigger.config)?;
    let steps_json = serialize_json(&workflow.steps)?;
    let schedule_secs = workflow
        .trigger
        .schedule_secs
        .map(i64::try_from)
        .transpose()
        .map_err(|_| StoreError::CorruptData("schedule_secs overflow".to_string()))?;

    let result = sqlx::query(
        "INSERT INTO workflows (
            id, name, enabled, version, trigger_type, trigger_schedule_secs,
            trigger_config_json, steps_json, created_at, updated_at
         ) VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind(&workflow.id)
    .bind(&workflow.name)
    .bind(i64::from(workflow.enabled))
    .bind(&workflow.trigger.trigger_type)
    .bind(schedule_secs)
    .bind(&trigger_config_json)
    .bind(&steps_json)
    .bind(workflow.created_at_ms)
    .bind(workflow.updated_at_ms)
    .execute(pool)
    .await;

    match result {
        Ok(_) => {
            let mut created = workflow.clone();
            created.version = 1;
            Ok(created)
        }
        Err(sqlx::Error::Database(db_err)) if db_err.is_unique_violation() => {
            Err(StoreError::WorkflowAlreadyExists(workflow.id.clone()))
        }
        Err(err) => Err(map_sqlx_err(err)),
    }
}

pub(crate) async fn update_workflow(
    pool: &SqlitePool,
    workflow: &WorkflowDefinition,
) -> Result<WorkflowDefinition, StoreError> {
    let trigger_config_json = serialize_json(&workflow.trigger.config)?;
    let steps_json = serialize_json(&workflow.steps)?;
    let schedule_secs = workflow
        .trigger
        .schedule_secs
        .map(i64::try_from)
        .transpose()
        .map_err(|_| StoreError::CorruptData("schedule_secs overflow".to_string()))?;

    let row = sqlx::query(
        "UPDATE workflows
         SET name = ?1,
             enabled = ?2,
             version = version + 1,
             trigger_type = ?3,
             trigger_schedule_secs = ?4,
             trigger_config_json = ?5,
             steps_json = ?6,
             updated_at = ?7
         WHERE id = ?8
         RETURNING
             id, name, enabled, version, trigger_type, trigger_schedule_secs,
             trigger_config_json, steps_json, created_at, updated_at",
    )
    .bind(&workflow.name)
    .bind(i64::from(workflow.enabled))
    .bind(&workflow.trigger.trigger_type)
    .bind(schedule_secs)
    .bind(&trigger_config_json)
    .bind(&steps_json)
    .bind(workflow.updated_at_ms)
    .bind(&workflow.id)
    .fetch_optional(pool)
    .await
    .map_err(map_sqlx_err)?;

    match row {
        Some(row) => parse_workflow_row(row),
        None => Err(StoreError::WorkflowNotFound(workflow.id.clone())),
    }
}

pub(crate) async fn delete_workflow(
    pool: &SqlitePool,
    workflow_id: &str,
) -> Result<bool, StoreError> {
    let result = sqlx::query("DELETE FROM workflows WHERE id = ?1")
        .bind(workflow_id)
        .execute(pool)
        .await
        .map_err(map_sqlx_err)?;

    Ok(result.rows_affected() > 0)
}

fn parse_workflow_row(row: SqliteRow) -> Result<WorkflowDefinition, StoreError> {
    let enabled_raw: i64 = row.try_get("enabled").map_err(map_sqlx_err)?;
    let version_raw: i64 = row.try_get("version").map_err(map_sqlx_err)?;
    let version = u32::try_from(version_raw)
        .map_err(|_| StoreError::CorruptData(format!("invalid workflow version {version_raw}")))?;

    let schedule_raw: Option<i64> = row.try_get("trigger_schedule_secs").map_err(map_sqlx_err)?;
    let schedule_secs = schedule_raw
        .map(u64::try_from)
        .transpose()
        .map_err(|_| StoreError::CorruptData("negative trigger_schedule_secs".to_string()))?;

    let trigger_config_str: String = row.try_get("trigger_config_json").map_err(map_sqlx_err)?;
    let trigger_config: JsonValue = serde_json::from_str(&trigger_config_str)
        .map_err(|err| StoreError::CorruptData(format!("invalid trigger_config_json: {err}")))?;

    let steps_str: String = row.try_get("steps_json").map_err(map_sqlx_err)?;
    let steps: Vec<WorkflowStepDef> = serde_json::from_str(&steps_str)
        .map_err(|err| StoreError::CorruptData(format!("invalid steps_json: {err}")))?;

    Ok(WorkflowDefinition {
        id: row.try_get("id").map_err(map_sqlx_err)?,
        name: row.try_get("name").map_err(map_sqlx_err)?,
        enabled: enabled_raw != 0,
        version,
        trigger: WorkflowTriggerDef {
            trigger_type: row.try_get("trigger_type").map_err(map_sqlx_err)?,
            schedule_secs,
            config: trigger_config,
        },
        steps,
        created_at_ms: row.try_get("created_at").map_err(map_sqlx_err)?,
        updated_at_ms: row.try_get("updated_at").map_err(map_sqlx_err)?,
    })
}
