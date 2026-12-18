//! `workflows` table. The graph itself is kept as JSON text and parsed by `caviar-core`.

use caviar_protocol::workflows::{ValidationIssue, WorkflowStatus};
use chrono::{DateTime, Utc};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::time::{fmt_ts, parse_ts, parse_uuid};
use crate::{SqlitePool, StorageError};

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowRow {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub status: WorkflowStatus,
    pub validation_errors: Vec<ValidationIssue>,
    pub cron: Option<String>,
    pub subscribed_events: Vec<String>,
    /// Complex Type of the run input.
    pub input_type_id: Option<Uuid>,
    /// Folder the workflow is shown in (`None` = root).
    pub folder_id: Option<Uuid>,
    /// Serialized `WorkflowDefinition`.
    pub definition_json: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const COLUMNS: &str = "id, name, description, status, validation_errors_json, cron, \
                       subscribed_events_json, input_type_id, folder_id, definition_json, \
                       created_at, updated_at";

fn errors_json(errors: &[ValidationIssue]) -> Result<Option<String>, StorageError> {
    if errors.is_empty() {
        return Ok(None);
    }
    serde_json::to_string(errors)
        .map(Some)
        .map_err(|e| StorageError::corrupt("workflows.validation_errors_json", e))
}

fn from_row(row: &SqliteRow) -> Result<WorkflowRow, StorageError> {
    let status: &str = row.try_get("status")?;
    let errors: Option<String> = row.try_get("validation_errors_json")?;
    let events: String = row.try_get("subscribed_events_json")?;
    let input_type_id: Option<&str> = row.try_get("input_type_id")?;
    let folder_id: Option<&str> = row.try_get("folder_id")?;
    Ok(WorkflowRow {
        id: parse_uuid("workflows.id", row.try_get("id")?)?,
        name: row.try_get("name")?,
        description: row.try_get("description")?,
        status: status
            .parse()
            .map_err(|e| StorageError::corrupt("workflows.status", e))?,
        validation_errors: match errors {
            Some(json) => serde_json::from_str(&json)
                .map_err(|e| StorageError::corrupt("workflows.validation_errors_json", e))?,
            None => Vec::new(),
        },
        cron: row.try_get("cron")?,
        subscribed_events: serde_json::from_str(&events)
            .map_err(|e| StorageError::corrupt("workflows.subscribed_events_json", e))?,
        input_type_id: input_type_id
            .map(|id| parse_uuid("workflows.input_type_id", id))
            .transpose()?,
        folder_id: folder_id
            .map(|id| parse_uuid("workflows.folder_id", id))
            .transpose()?,
        definition_json: row.try_get("definition_json")?,
        created_at: parse_ts("workflows.created_at", row.try_get("created_at")?)?,
        updated_at: parse_ts("workflows.updated_at", row.try_get("updated_at")?)?,
    })
}

/// Active workflows subscribed to `event_name`, usable inside a caller's transaction.
pub async fn list_active_by_event(
    conn: &mut SqliteConnection,
    event_name: &str,
) -> Result<Vec<WorkflowRow>, StorageError> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM workflows
         WHERE status = 'active'
           AND EXISTS (SELECT 1 FROM json_each(workflows.subscribed_events_json) WHERE value = ?)
         ORDER BY id"
    )))
    .bind(event_name)
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(from_row).collect()
}

/// One workflow, usable inside a caller's transaction.
pub async fn get_in(
    conn: &mut SqliteConnection,
    id: Uuid,
) -> Result<Option<WorkflowRow>, StorageError> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM workflows WHERE id = ?"
    )))
    .bind(id.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    row.map(|r| from_row(&r)).transpose()
}

pub async fn create_in(conn: &mut SqliteConnection, wf: &WorkflowRow) -> Result<(), StorageError> {
    sqlx::query(
        "INSERT INTO workflows (id, name, description, status, validation_errors_json, cron,
                                subscribed_events_json, input_type_id, folder_id,
                                definition_json, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(wf.id.to_string())
    .bind(&wf.name)
    .bind(&wf.description)
    .bind(wf.status.as_str())
    .bind(errors_json(&wf.validation_errors)?)
    .bind(&wf.cron)
    .bind(events_json(&wf.subscribed_events)?)
    .bind(wf.input_type_id.map(|id| id.to_string()))
    .bind(wf.folder_id.map(|id| id.to_string()))
    .bind(&wf.definition_json)
    .bind(fmt_ts(wf.created_at))
    .bind(fmt_ts(wf.updated_at))
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn update_in(
    conn: &mut SqliteConnection,
    wf: &WorkflowRow,
) -> Result<bool, StorageError> {
    let res = sqlx::query(
        "UPDATE workflows SET name = ?, description = ?, status = ?, validation_errors_json = ?,
                cron = ?, subscribed_events_json = ?, input_type_id = ?, folder_id = ?,
                definition_json = ?, updated_at = ?
         WHERE id = ?",
    )
    .bind(&wf.name)
    .bind(&wf.description)
    .bind(wf.status.as_str())
    .bind(errors_json(&wf.validation_errors)?)
    .bind(&wf.cron)
    .bind(events_json(&wf.subscribed_events)?)
    .bind(wf.input_type_id.map(|id| id.to_string()))
    .bind(wf.folder_id.map(|id| id.to_string()))
    .bind(&wf.definition_json)
    .bind(fmt_ts(wf.updated_at))
    .bind(wf.id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn name_exists_in(
    conn: &mut SqliteConnection,
    name: &str,
    exclude_id: Option<Uuid>,
) -> Result<bool, StorageError> {
    let names: Vec<String> =
        sqlx::query_scalar("SELECT name FROM workflows WHERE ?1 IS NULL OR id != ?1")
            .bind(exclude_id.map(|id| id.to_string()))
            .fetch_all(&mut *conn)
            .await?;
    let wanted = name_key(name);
    Ok(names.iter().any(|n| name_key(n) == wanted))
}

pub async fn set_folder_in(
    conn: &mut SqliteConnection,
    id: Uuid,
    folder_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<bool, StorageError> {
    let res = sqlx::query("UPDATE workflows SET folder_id = ?, updated_at = ? WHERE id = ?")
        .bind(folder_id.map(|id| id.to_string()))
        .bind(fmt_ts(now))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() > 0)
}

#[derive(Debug, thiserror::Error)]
pub enum WorkflowWriteError {
    #[error("Workflow not found")]
    NotFound,
    #[error("`input_type_id` refers to unknown type {0}")]
    UnknownInputType(Uuid),
    #[error("`input_type_id` expects a struct type, but `{0}` is an enum")]
    InputTypeNotStruct(String),
    #[error("`input_type_id` refers to type `{0}`, which is local to another workflow")]
    InputTypeWrongWorkflow(String),
    #[error("`folder_id` refers to unknown folder {0}")]
    UnknownFolder(Uuid),
    #[error("A workflow named `{0}` already exists")]
    DuplicateName(String),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

impl From<sqlx::Error> for WorkflowWriteError {
    fn from(e: sqlx::Error) -> Self {
        Self::Storage(e.into())
    }
}

/// The input type must be a struct that is global or local to the workflow itself.
async fn validate_workflow_refs_in(
    tx: &mut SqliteConnection,
    workflow_id: Uuid,
    input_type_id: Option<Uuid>,
    folder_id: Option<Uuid>,
) -> Result<(), WorkflowWriteError> {
    if let Some(id) = input_type_id {
        let Some(ty) = crate::custom_types::get(tx, id).await? else {
            return Err(WorkflowWriteError::UnknownInputType(id));
        };
        if ty.kind != caviar_protocol::types::CustomTypeKind::Struct {
            return Err(WorkflowWriteError::InputTypeNotStruct(ty.name));
        }
        if ty.workflow_id.is_some_and(|owner| owner != workflow_id) {
            return Err(WorkflowWriteError::InputTypeWrongWorkflow(ty.name));
        }
    }
    if let Some(fid) = folder_id
        && !crate::workflow_folders::exists_in(tx, fid).await?
    {
        return Err(WorkflowWriteError::UnknownFolder(fid));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct WorkflowRepo {
    pool: SqlitePool,
}

impl WorkflowRepo {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// Atomically checks `input_type_id`, `folder_id`, and global name uniqueness, then inserts.
    pub async fn create_checked(&self, wf: &WorkflowRow) -> Result<(), WorkflowWriteError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        validate_workflow_refs_in(&mut tx, wf.id, wf.input_type_id, wf.folder_id).await?;
        if name_exists_in(&mut tx, &wf.name, None).await? {
            return Err(WorkflowWriteError::DuplicateName(wf.name.clone()));
        }
        create_in(&mut tx, wf).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Atomically verifies the workflow exists, validates references & unique name, then updates.
    /// Keeps the existing `created_at` timestamp.
    pub async fn update_checked(
        &self,
        wf: &WorkflowRow,
    ) -> Result<WorkflowRow, WorkflowWriteError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        let Some(current) = get_in(&mut tx, wf.id).await? else {
            return Err(WorkflowWriteError::NotFound);
        };
        validate_workflow_refs_in(&mut tx, wf.id, wf.input_type_id, wf.folder_id).await?;
        if name_exists_in(&mut tx, &wf.name, Some(wf.id)).await? {
            return Err(WorkflowWriteError::DuplicateName(wf.name.clone()));
        }
        let mut next = wf.clone();
        next.created_at = current.created_at;
        update_in(&mut tx, &next).await?;
        tx.commit().await?;
        Ok(next)
    }

    /// Atomically checks workflow existence, validates `folder_id`, updates `folder_id`, and
    /// returns the updated row.
    pub async fn move_folder_checked(
        &self,
        id: Uuid,
        folder_id: Option<Uuid>,
        now: DateTime<Utc>,
    ) -> Result<WorkflowRow, WorkflowWriteError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        if get_in(&mut tx, id).await?.is_none() {
            return Err(WorkflowWriteError::NotFound);
        }
        if let Some(fid) = folder_id
            && !crate::workflow_folders::exists_in(&mut tx, fid).await?
        {
            return Err(WorkflowWriteError::UnknownFolder(fid));
        }
        set_folder_in(&mut tx, id, folder_id, now).await?;
        let updated = get_in(&mut tx, id)
            .await?
            .ok_or(WorkflowWriteError::NotFound)?;
        tx.commit().await?;
        Ok(updated)
    }

    pub async fn create(&self, wf: &WorkflowRow) -> Result<(), StorageError> {
        let mut conn = self.pool.acquire().await?;
        create_in(&mut conn, wf).await
    }

    /// Replaces every editable column. Returns `false` if the workflow does not exist.
    pub async fn update(&self, wf: &WorkflowRow) -> Result<bool, StorageError> {
        let mut conn = self.pool.acquire().await?;
        update_in(&mut conn, wf).await
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<WorkflowRow>, StorageError> {
        let mut conn = self.pool.acquire().await?;
        get_in(&mut conn, id).await
    }

    /// All workflows ordered by name.
    pub async fn list(&self) -> Result<Vec<WorkflowRow>, StorageError> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM workflows ORDER BY name COLLATE NOCASE, id"
        )))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(from_row).collect()
    }

    /// Whether another workflow has this name, ignoring case and surrounding spaces.
    pub async fn name_exists(
        &self,
        name: &str,
        exclude_id: Option<Uuid>,
    ) -> Result<bool, StorageError> {
        let mut conn = self.pool.acquire().await?;
        name_exists_in(&mut conn, name, exclude_id).await
    }

    /// Moves a workflow to a folder (`None` = root). Returns `false` if it does not exist.
    pub async fn set_folder(
        &self,
        id: Uuid,
        folder_id: Option<Uuid>,
        now: DateTime<Utc>,
    ) -> Result<bool, StorageError> {
        let mut conn = self.pool.acquire().await?;
        set_folder_in(&mut conn, id, folder_id, now).await
    }

    pub async fn delete(&self, id: Uuid) -> Result<bool, StorageError> {
        let res = sqlx::query("DELETE FROM workflows WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_active_by_event(
        &self,
        event_name: &str,
    ) -> Result<Vec<WorkflowRow>, StorageError> {
        let mut conn = self.pool.acquire().await?;
        list_active_by_event(&mut conn, event_name).await
    }

    pub async fn list_active_with_cron(&self) -> Result<Vec<WorkflowRow>, StorageError> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM workflows
             WHERE status = 'active' AND cron IS NOT NULL AND trim(cron) != ''
             ORDER BY id"
        )))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(from_row).collect()
    }

    pub async fn set_status_and_errors(
        &self,
        id: Uuid,
        status: WorkflowStatus,
        errors: &[ValidationIssue],
        now: DateTime<Utc>,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE workflows SET status = ?, validation_errors_json = ?, updated_at = ? WHERE id = ?",
        )
        .bind(status.as_str())
        .bind(errors_json(errors)?)
        .bind(fmt_ts(now))
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }
}

/// How names are compared. Not done in SQL: SQLite's `lower` only folds ASCII.
pub(crate) fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

fn events_json(events: &[String]) -> Result<String, StorageError> {
    serde_json::to_string(events)
        .map_err(|e| StorageError::corrupt("workflows.subscribed_events_json", e))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{connect_in_memory, time};

    fn row(name: &str, status: WorkflowStatus, events: &[&str], cron: Option<&str>) -> WorkflowRow {
        let now = time::now();
        WorkflowRow {
            id: Uuid::now_v7(),
            name: name.into(),
            description: String::new(),
            status,
            validation_errors: Vec::new(),
            cron: cron.map(str::to_owned),
            subscribed_events: events.iter().map(|e| e.to_string()).collect(),
            input_type_id: None,
            folder_id: None,
            definition_json: r#"{"nodes":{}}"#.into(),
            created_at: now,
            updated_at: now,
        }
    }

    /// Stores an empty workflow and returns its id.
    pub(crate) async fn create_empty(pool: &SqlitePool, name: &str) -> Uuid {
        let wf = row(name, WorkflowStatus::Inactive, &[], None);
        WorkflowRepo::new(pool.clone()).create(&wf).await.unwrap();
        wf.id
    }

    #[tokio::test]
    async fn input_types_must_be_global_or_own() {
        use caviar_protocol::types::CustomTypeInput;
        let pool = connect_in_memory().await.unwrap();
        let repo = WorkflowRepo::new(pool.clone());
        let types = crate::custom_types::CustomTypeRepo::new(pool.clone());
        let mut a = row("a", WorkflowStatus::Inactive, &[], None);
        repo.create_checked(&a).await.unwrap();
        let local = CustomTypeInput {
            name: "Local".into(),
            workflow_id: Some(a.id),
            ..Default::default()
        };
        let local = types.create(Uuid::now_v7(), &local, a.created_at).await;
        a.input_type_id = Some(local.unwrap().id);
        repo.update_checked(&a).await.unwrap();

        let mut b = row("b", WorkflowStatus::Inactive, &[], None);
        repo.create_checked(&b).await.unwrap();
        b.input_type_id = a.input_type_id;
        assert!(matches!(
            repo.update_checked(&b).await,
            Err(WorkflowWriteError::InputTypeWrongWorkflow(name)) if name == "Local"
        ));
        let mut c = row("c", WorkflowStatus::Inactive, &[], None);
        c.input_type_id = a.input_type_id;
        assert!(matches!(
            repo.create_checked(&c).await,
            Err(WorkflowWriteError::InputTypeWrongWorkflow(_))
        ));
    }

    #[tokio::test]
    async fn crud_and_queries() {
        let repo = WorkflowRepo::new(connect_in_memory().await.unwrap());
        let a = row(
            "Invoices",
            WorkflowStatus::Active,
            &["custom.email", "finance.invoice.paid"],
            None,
        );
        let b = row(
            "budget alerts",
            WorkflowStatus::Active,
            &["custom.email"],
            Some("0 9 * * *"),
        );
        let c = row(
            "Draft",
            WorkflowStatus::Inactive,
            &["custom.email"],
            Some("* * * * *"),
        );
        for wf in [&a, &b, &c] {
            repo.create(wf).await.unwrap();
        }

        assert_eq!(repo.get(a.id).await.unwrap().unwrap(), a);
        let names: Vec<_> = repo
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|w| w.name)
            .collect();
        assert_eq!(names, ["budget alerts", "Draft", "Invoices"]);

        let subscribed: Vec<_> = repo
            .list_active_by_event("custom.email")
            .await
            .unwrap()
            .into_iter()
            .map(|w| w.id)
            .collect();
        let mut expected = vec![a.id, b.id];
        expected.sort();
        assert_eq!(subscribed, expected);
        assert_eq!(
            repo.list_active_by_event("finance.invoice.paid")
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(
            repo.list_active_by_event("custom")
                .await
                .unwrap()
                .is_empty()
        );

        let cron: Vec<_> = repo
            .list_active_with_cron()
            .await
            .unwrap()
            .into_iter()
            .map(|w| w.id)
            .collect();
        assert_eq!(cron, [b.id]);

        let issues = vec![ValidationIssue::node("n1", Some("input.text"), "required")];
        assert!(
            repo.set_status_and_errors(a.id, WorkflowStatus::Invalid, &issues, time::now())
                .await
                .unwrap()
        );
        let updated = repo.get(a.id).await.unwrap().unwrap();
        assert_eq!(updated.status, WorkflowStatus::Invalid);
        assert_eq!(updated.validation_errors, issues);

        let mut renamed = updated.clone();
        renamed.name = "Renamed".into();
        renamed.validation_errors.clear();
        assert!(repo.update(&renamed).await.unwrap());
        assert_eq!(repo.get(a.id).await.unwrap().unwrap().name, "Renamed");
        assert!(
            repo.get(a.id)
                .await
                .unwrap()
                .unwrap()
                .validation_errors
                .is_empty()
        );

        assert!(repo.name_exists(" RENAMED ", None).await.unwrap());
        assert!(!repo.name_exists("renamed", Some(a.id)).await.unwrap());
        assert!(!repo.name_exists("Invoices", None).await.unwrap());

        assert!(repo.delete(a.id).await.unwrap());
        assert!(!repo.delete(a.id).await.unwrap());
        assert!(repo.get(a.id).await.unwrap().is_none());
    }
}
