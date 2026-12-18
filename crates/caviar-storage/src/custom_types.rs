//! `custom_types` table: Complex Types, global or local to a workflow. Fields and options are kept as JSON text; references
//! between types and cycles are checked by `caviar-core`.

use caviar_protocol::types::{CustomTypeDto, CustomTypeInput};
use chrono::{DateTime, Utc};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::time::{fmt_ts, parse_ts, parse_uuid};
use crate::{SqlitePool, StorageError};

const COLUMNS: &str = "id, name, description, kind, fields_json, enum_values_json, folder_id, \
     workflow_id, created_at, updated_at";

fn from_row(row: &SqliteRow) -> Result<CustomTypeDto, StorageError> {
    let kind: &str = row.try_get("kind")?;
    let fields: &str = row.try_get("fields_json")?;
    let enum_values: &str = row.try_get("enum_values_json")?;
    let folder_id: Option<&str> = row.try_get("folder_id")?;
    let workflow_id: Option<&str> = row.try_get("workflow_id")?;
    Ok(CustomTypeDto {
        id: parse_uuid("custom_types.id", row.try_get("id")?)?,
        name: row.try_get("name")?,
        description: row.try_get("description")?,
        kind: kind
            .parse()
            .map_err(|e| StorageError::corrupt("custom_types.kind", e))?,
        fields: serde_json::from_str(fields)
            .map_err(|e| StorageError::corrupt("custom_types.fields_json", e))?,
        enum_values: serde_json::from_str(enum_values)
            .map_err(|e| StorageError::corrupt("custom_types.enum_values_json", e))?,
        folder_id: folder_id
            .map(|id| parse_uuid("custom_types.folder_id", id))
            .transpose()?,
        workflow_id: workflow_id
            .map(|id| parse_uuid("custom_types.workflow_id", id))
            .transpose()?,
        created_at: parse_ts("custom_types.created_at", row.try_get("created_at")?)?,
        updated_at: parse_ts("custom_types.updated_at", row.try_get("updated_at")?)?,
    })
}

fn fields_json(input: &CustomTypeInput) -> Result<String, StorageError> {
    serde_json::to_string(&input.fields)
        .map_err(|e| StorageError::corrupt("custom_types.fields_json", e))
}

fn enum_values_json(input: &CustomTypeInput) -> Result<String, StorageError> {
    serde_json::to_string(&input.enum_values)
        .map_err(|e| StorageError::corrupt("custom_types.enum_values_json", e))
}

/// Every type (global and local to any workflow), by name.
pub async fn list(conn: &mut SqliteConnection) -> Result<Vec<CustomTypeDto>, StorageError> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM custom_types ORDER BY name COLLATE NOCASE, id"
    )))
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(from_row).collect()
}

/// Global types, by name.
pub async fn list_global(conn: &mut SqliteConnection) -> Result<Vec<CustomTypeDto>, StorageError> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM custom_types WHERE workflow_id IS NULL
         ORDER BY name COLLATE NOCASE, id"
    )))
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(from_row).collect()
}

/// A workflow's local types plus, unless `local_only`, the global ones. By name.
pub async fn list_for_workflow(
    conn: &mut SqliteConnection,
    workflow_id: Uuid,
    local_only: bool,
) -> Result<Vec<CustomTypeDto>, StorageError> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM custom_types
         WHERE workflow_id = ?1 OR (workflow_id IS NULL AND NOT ?2)
         ORDER BY name COLLATE NOCASE, id"
    )))
    .bind(workflow_id.to_string())
    .bind(local_only)
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(from_row).collect()
}

pub async fn get(
    conn: &mut SqliteConnection,
    id: Uuid,
) -> Result<Option<CustomTypeDto>, StorageError> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM custom_types WHERE id = ?"
    )))
    .bind(id.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    row.map(|r| from_row(&r)).transpose()
}

pub async fn create(
    conn: &mut SqliteConnection,
    id: Uuid,
    input: &CustomTypeInput,
    now: DateTime<Utc>,
) -> Result<CustomTypeDto, StorageError> {
    sqlx::query(
        "INSERT INTO custom_types (id, name, description, kind, fields_json, enum_values_json,
                                   folder_id, workflow_id, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(&input.name)
    .bind(&input.description)
    .bind(input.kind.as_str())
    .bind(fields_json(input)?)
    .bind(enum_values_json(input)?)
    .bind(input.folder_id.map(|id| id.to_string()))
    .bind(input.workflow_id.map(|id| id.to_string()))
    .bind(fmt_ts(now))
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    Ok(CustomTypeDto {
        id,
        name: input.name.clone(),
        description: input.description.clone(),
        kind: input.kind,
        fields: input.fields.clone(),
        enum_values: input.enum_values.clone(),
        folder_id: input.folder_id,
        workflow_id: input.workflow_id,
        created_at: now,
        updated_at: now,
    })
}

/// Replaces a type's contents, but not its scope (see [`set_scope`]). `None` if it does not
/// exist.
pub async fn update(
    conn: &mut SqliteConnection,
    id: Uuid,
    input: &CustomTypeInput,
    now: DateTime<Utc>,
) -> Result<Option<CustomTypeDto>, StorageError> {
    let res = sqlx::query(
        "UPDATE custom_types SET name = ?, description = ?, kind = ?, fields_json = ?,
                                 enum_values_json = ?, folder_id = ?, updated_at = ?
         WHERE id = ?",
    )
    .bind(&input.name)
    .bind(&input.description)
    .bind(input.kind.as_str())
    .bind(fields_json(input)?)
    .bind(enum_values_json(input)?)
    .bind(input.folder_id.map(|id| id.to_string()))
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() == 0 {
        return Ok(None);
    }
    get(conn, id).await
}

/// Moves a type to a folder (`None` = root). Returns `false` if the type does not exist.
pub async fn set_folder(
    conn: &mut SqliteConnection,
    id: Uuid,
    folder_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<bool, StorageError> {
    let res = sqlx::query("UPDATE custom_types SET folder_id = ?, updated_at = ? WHERE id = ?")
        .bind(folder_id.map(|id| id.to_string()))
        .bind(fmt_ts(now))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Changes who owns a type and its folder. Returns `false` if the type does not exist.
pub async fn set_scope(
    conn: &mut SqliteConnection,
    id: Uuid,
    workflow_id: Option<Uuid>,
    folder_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<bool, StorageError> {
    let res = sqlx::query(
        "UPDATE custom_types SET workflow_id = ?, folder_id = ?, updated_at = ? WHERE id = ?",
    )
    .bind(workflow_id.map(|id| id.to_string()))
    .bind(folder_id.map(|id| id.to_string()))
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

/// Deletes a type; workflows using it as their input type lose it (`ON DELETE SET NULL`).
pub async fn delete(conn: &mut SqliteConnection, id: Uuid) -> Result<bool, StorageError> {
    let res = sqlx::query("DELETE FROM custom_types WHERE id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Pool-backed access to `custom_types`. Use the free functions inside a transaction.
#[derive(Debug, Clone)]
pub struct CustomTypeRepo {
    pool: SqlitePool,
}

impl CustomTypeRepo {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn list(&self) -> Result<Vec<CustomTypeDto>, StorageError> {
        list(&mut *self.pool.acquire().await?).await
    }

    pub async fn list_global(&self) -> Result<Vec<CustomTypeDto>, StorageError> {
        list_global(&mut *self.pool.acquire().await?).await
    }

    pub async fn list_for_workflow(
        &self,
        workflow_id: Uuid,
        local_only: bool,
    ) -> Result<Vec<CustomTypeDto>, StorageError> {
        list_for_workflow(&mut *self.pool.acquire().await?, workflow_id, local_only).await
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<CustomTypeDto>, StorageError> {
        get(&mut *self.pool.acquire().await?, id).await
    }

    pub async fn create(
        &self,
        id: Uuid,
        input: &CustomTypeInput,
        now: DateTime<Utc>,
    ) -> Result<CustomTypeDto, StorageError> {
        create(&mut *self.pool.acquire().await?, id, input, now).await
    }

    pub async fn update(
        &self,
        id: Uuid,
        input: &CustomTypeInput,
        now: DateTime<Utc>,
    ) -> Result<Option<CustomTypeDto>, StorageError> {
        update(&mut *self.pool.acquire().await?, id, input, now).await
    }

    pub async fn delete(&self, id: Uuid) -> Result<bool, StorageError> {
        delete(&mut *self.pool.acquire().await?, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::type_folders::TypeFolderRepo;
    use crate::{connect_in_memory, time};
    use caviar_protocol::types::{CustomTypeKind, EnumOptionSpec, TypeFieldKind, TypeFieldSpec};

    fn input(name: &str, fields: Vec<TypeFieldSpec>) -> CustomTypeInput {
        CustomTypeInput {
            name: name.into(),
            description: format!("{name} type"),
            fields,
            ..Default::default()
        }
    }

    fn field(name: &str, field_type: TypeFieldKind) -> TypeFieldSpec {
        TypeFieldSpec {
            name: name.into(),
            description: String::new(),
            required: true,
            field_type,
        }
    }

    #[tokio::test]
    async fn crud_round_trip_and_workflow_reference() {
        let pool = connect_in_memory().await.unwrap();
        let repo = CustomTypeRepo::new(pool.clone());
        let now = time::now();
        let line = repo
            .create(
                Uuid::now_v7(),
                &input("Line", vec![field("amount", TypeFieldKind::Integer)]),
                now,
            )
            .await
            .unwrap();
        let invoice = repo
            .create(
                Uuid::now_v7(),
                &input(
                    "Invoice",
                    vec![field(
                        "lines",
                        TypeFieldKind::Array {
                            items: Box::new(TypeFieldKind::Struct { type_id: line.id }),
                        },
                    )],
                ),
                now,
            )
            .await
            .unwrap();
        assert_eq!(repo.get(invoice.id).await.unwrap().unwrap(), invoice);
        let names: Vec<_> = repo
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["Invoice", "Line"]);

        // The same name may be used in different folders.
        let folder = TypeFolderRepo::new(pool.clone())
            .create_checked("Email".into(), None, now)
            .await
            .unwrap();
        let filed = CustomTypeInput {
            folder_id: Some(folder.id),
            ..input("Line", vec![])
        };
        let filed = repo.create(Uuid::now_v7(), &filed, now).await.unwrap();
        assert_eq!(filed.folder_id, Some(folder.id));
        assert_eq!(repo.get(filed.id).await.unwrap().unwrap(), filed);
        let mut conn = pool.acquire().await.unwrap();
        assert!(set_folder(&mut conn, filed.id, None, now).await.unwrap());
        assert!(
            !set_folder(&mut conn, Uuid::now_v7(), None, now)
                .await
                .unwrap()
        );
        drop(conn);
        assert_eq!(repo.get(filed.id).await.unwrap().unwrap().folder_id, None);

        let later = time::now();
        let renamed = repo
            .update(
                line.id,
                &input("InvoiceLine", vec![field("cents", TypeFieldKind::Integer)]),
                later,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                renamed.name.as_str(),
                renamed.created_at,
                renamed.fields[0].name.as_str()
            ),
            ("InvoiceLine", line.created_at, "cents")
        );
        assert!(
            repo.update(Uuid::now_v7(), &input("X", vec![]), later)
                .await
                .unwrap()
                .is_none()
        );

        let status = CustomTypeInput {
            kind: CustomTypeKind::Enum,
            enum_values: vec![EnumOptionSpec {
                value: "open".into(),
                description: "Not paid yet".into(),
            }],
            ..input("Status", vec![])
        };
        let status = repo.create(Uuid::now_v7(), &status, now).await.unwrap();
        assert_eq!(status.kind, CustomTypeKind::Enum);
        assert_eq!(repo.get(status.id).await.unwrap().unwrap(), status);

        // A workflow's input type is cleared when the type is deleted.
        sqlx::query(
            "INSERT INTO workflows (id, name, status, definition_json, created_at, updated_at,
                                    input_type_id)
             VALUES ('w1', 'wf', 'inactive', '{}', ?1, ?1, ?2)",
        )
        .bind(fmt_ts(now))
        .bind(invoice.id.to_string())
        .execute(&pool)
        .await
        .unwrap();
        assert!(repo.delete(invoice.id).await.unwrap());
        assert!(!repo.delete(invoice.id).await.unwrap());
        let input_type: Option<String> =
            sqlx::query_scalar("SELECT input_type_id FROM workflows WHERE id = 'w1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(input_type, None);
    }

    #[tokio::test]
    async fn lists_by_scope() {
        let pool = connect_in_memory().await.unwrap();
        let repo = CustomTypeRepo::new(pool.clone());
        let (a, b) = (
            crate::workflows::tests::create_empty(&pool, "a").await,
            crate::workflows::tests::create_empty(&pool, "b").await,
        );
        let now = time::now();
        let mut ids = Vec::new();
        for (name, workflow_id) in [("G", None), ("Result", Some(a)), ("Result", Some(b))] {
            let ty = CustomTypeInput {
                workflow_id,
                ..input(name, vec![])
            };
            let ty = repo.create(Uuid::now_v7(), &ty, now).await.unwrap();
            assert_eq!(repo.get(ty.id).await.unwrap().unwrap(), ty);
            ids.push(ty.id);
        }
        let ids_of = |types: Vec<CustomTypeDto>| types.iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(ids_of(repo.list_global().await.unwrap()), ids[..1]);
        assert_eq!(
            ids_of(repo.list_for_workflow(a, false).await.unwrap()),
            ids[..2]
        );
        assert_eq!(
            ids_of(repo.list_for_workflow(b, true).await.unwrap()),
            ids[2..]
        );
        assert_eq!(repo.list().await.unwrap().len(), 3);

        // Updating keeps the owner; only `set_scope` changes it.
        let updated = repo.update(ids[1], &input("Result", vec![]), now).await;
        assert_eq!(updated.unwrap().unwrap().workflow_id, Some(a));
        let mut conn = pool.acquire().await.unwrap();
        assert!(set_scope(&mut conn, ids[1], None, None, now).await.unwrap());
        drop(conn);
        assert_eq!(ids_of(repo.list_global().await.unwrap()), ids[..2]);
    }
}
