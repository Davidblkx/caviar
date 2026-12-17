//! `workflow_folders` table: nested folders that organize the workflow list.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::time::{fmt_ts, parse_ts, parse_uuid};
use crate::workflows::name_key;
use crate::{SqlitePool, StorageError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowFolderRow {
    pub id: Uuid,
    pub name: String,
    /// `None` = root.
    pub parent_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn from_row(row: &SqliteRow) -> Result<WorkflowFolderRow, StorageError> {
    let parent_id: Option<&str> = row.try_get("parent_id")?;
    Ok(WorkflowFolderRow {
        id: parse_uuid("workflow_folders.id", row.try_get("id")?)?,
        name: row.try_get("name")?,
        parent_id: parent_id
            .map(|id| parse_uuid("workflow_folders.parent_id", id))
            .transpose()?,
        created_at: parse_ts("workflow_folders.created_at", row.try_get("created_at")?)?,
        updated_at: parse_ts("workflow_folders.updated_at", row.try_get("updated_at")?)?,
    })
}

fn opt_str(id: Option<Uuid>) -> Option<String> {
    id.map(|id| id.to_string())
}

/// `name`, or `name (2)`, `name (3)`… until it is not in `taken` (which then gets it).
fn claim_name(name: &str, taken: &mut HashSet<String>) -> String {
    let mut candidate = name.to_owned();
    let mut n = 2;
    while !taken.insert(name_key(&candidate)) {
        candidate = format!("{} ({n})", name.trim());
        n += 1;
    }
    candidate
}

#[derive(Debug, Clone)]
pub struct WorkflowFolderRepo {
    pool: SqlitePool,
}

impl WorkflowFolderRepo {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// Every folder, ordered by name.
    pub async fn list(&self) -> Result<Vec<WorkflowFolderRow>, StorageError> {
        let rows = sqlx::query("SELECT * FROM workflow_folders ORDER BY name COLLATE NOCASE, id")
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(from_row).collect()
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<WorkflowFolderRow>, StorageError> {
        let row = sqlx::query("SELECT * FROM workflow_folders WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(from_row).transpose()
    }

    /// Whether another folder in `parent_id` has this name, ignoring case and spaces.
    pub async fn sibling_name_exists(
        &self,
        parent_id: Option<Uuid>,
        name: &str,
        exclude_id: Option<Uuid>,
    ) -> Result<bool, StorageError> {
        let wanted = name_key(name);
        Ok(self.list().await?.iter().any(|f| {
            f.parent_id == parent_id && Some(f.id) != exclude_id && name_key(&f.name) == wanted
        }))
    }

    /// Whether `candidate` is `ancestor` or lies somewhere inside it.
    pub async fn is_descendant(
        &self,
        ancestor: Uuid,
        candidate: Uuid,
    ) -> Result<bool, StorageError> {
        let parents: HashMap<Uuid, Option<Uuid>> = self
            .list()
            .await?
            .into_iter()
            .map(|f| (f.id, f.parent_id))
            .collect();
        let mut seen = HashSet::new();
        let mut current = Some(candidate);
        while let Some(id) = current {
            if id == ancestor {
                return Ok(true);
            }
            if !seen.insert(id) {
                break;
            }
            current = parents.get(&id).copied().flatten();
        }
        Ok(false)
    }

    pub async fn create(&self, folder: &WorkflowFolderRow) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO workflow_folders (id, name, parent_id, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(folder.id.to_string())
        .bind(&folder.name)
        .bind(opt_str(folder.parent_id))
        .bind(fmt_ts(folder.created_at))
        .bind(fmt_ts(folder.updated_at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Renames and/or moves a folder. Returns `false` if it does not exist.
    pub async fn update(
        &self,
        id: Uuid,
        name: &str,
        parent_id: Option<Uuid>,
        now: DateTime<Utc>,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE workflow_folders SET name = ?, parent_id = ?, updated_at = ? WHERE id = ?",
        )
        .bind(name)
        .bind(opt_str(parent_id))
        .bind(fmt_ts(now))
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Deletes a folder, moving its workflows and subfolders up to its parent. A subfolder
    /// whose name is taken there gets a ` (2)` suffix. Returns `false` if it does not exist.
    pub async fn delete_and_reparent(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<bool, StorageError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        let rows = sqlx::query("SELECT * FROM workflow_folders ORDER BY name COLLATE NOCASE, id")
            .fetch_all(&mut *tx)
            .await?;
        let folders = rows.iter().map(from_row).collect::<Result<Vec<_>, _>>()?;
        let Some(parent_id) = folders.iter().find(|f| f.id == id).map(|f| f.parent_id) else {
            return Ok(false);
        };
        sqlx::query("UPDATE workflows SET folder_id = ?, updated_at = ? WHERE folder_id = ?")
            .bind(opt_str(parent_id))
            .bind(fmt_ts(now))
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;

        let mut taken: HashSet<String> = folders
            .iter()
            .filter(|f| f.parent_id == parent_id && f.id != id)
            .map(|f| name_key(&f.name))
            .collect();
        // Subfolders that can keep their name go first, so no suffix takes it from them.
        let (colliding, free): (Vec<_>, Vec<_>) = folders
            .iter()
            .filter(|f| f.parent_id == Some(id))
            .partition(|f| taken.contains(&name_key(&f.name)));
        for child in free.into_iter().chain(colliding) {
            let name = claim_name(&child.name, &mut taken);
            sqlx::query(
                "UPDATE workflow_folders SET parent_id = ?, name = ?, updated_at = ? WHERE id = ?",
            )
            .bind(opt_str(parent_id))
            .bind(name)
            .bind(fmt_ts(now))
            .bind(child.id.to_string())
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("DELETE FROM workflow_folders WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use caviar_protocol::workflows::WorkflowStatus;

    use super::*;
    use crate::workflows::{WorkflowRepo, WorkflowRow};
    use crate::{connect_in_memory, time};

    async fn folder(repo: &WorkflowFolderRepo, name: &str, parent_id: Option<Uuid>) -> Uuid {
        let now = time::now();
        let row = WorkflowFolderRow {
            id: Uuid::now_v7(),
            name: name.into(),
            parent_id,
            created_at: now,
            updated_at: now,
        };
        repo.create(&row).await.unwrap();
        assert_eq!(repo.get(row.id).await.unwrap().unwrap(), row);
        row.id
    }

    #[tokio::test]
    async fn deleting_moves_contents_up() {
        let pool = connect_in_memory().await.unwrap();
        let (repo, workflows) = (
            WorkflowFolderRepo::new(pool.clone()),
            WorkflowRepo::new(pool),
        );
        let finance = folder(&repo, "Finance", None).await;
        let invoices = folder(&repo, "Invoices", Some(finance)).await;
        let archive = folder(&repo, "Archive", Some(invoices)).await;
        let now = time::now();
        let wf = WorkflowRow {
            id: Uuid::now_v7(),
            name: "W".into(),
            description: String::new(),
            status: WorkflowStatus::Inactive,
            validation_errors: Vec::new(),
            cron: None,
            subscribed_events: Vec::new(),
            input_type_id: None,
            folder_id: Some(invoices),
            definition_json: "{}".into(),
            created_at: now,
            updated_at: now,
        };
        workflows.create(&wf).await.unwrap();
        let place = async || {
            (
                workflows.get(wf.id).await.unwrap().unwrap().folder_id,
                repo.get(archive).await.unwrap().unwrap().parent_id,
            )
        };

        assert!(repo.delete_and_reparent(invoices, now).await.unwrap());
        assert_eq!(place().await, (Some(finance), Some(finance)));
        assert!(repo.delete_and_reparent(finance, now).await.unwrap());
        assert_eq!(place().await, (None, None));
        assert!(!repo.delete_and_reparent(finance, now).await.unwrap());

        assert!(
            workflows
                .set_folder(wf.id, Some(archive), now)
                .await
                .unwrap()
        );
        assert_eq!(place().await.0, Some(archive));
    }

    #[tokio::test]
    async fn colliding_subfolders_get_a_suffix() {
        let repo = WorkflowFolderRepo::new(connect_in_memory().await.unwrap());
        folder(&repo, "SUB", None).await;
        let parent = folder(&repo, "Finance", None).await;
        let sub = folder(&repo, "Sub", Some(parent)).await;
        let second = folder(&repo, "Sub (2)", Some(parent)).await;
        // Its own name frees up, so this one needs no suffix.
        let same = folder(&repo, "Finance", Some(parent)).await;
        assert!(repo.sibling_name_exists(None, " sub ", None).await.unwrap());
        assert!(
            !repo
                .sibling_name_exists(None, "Sub (2)", None)
                .await
                .unwrap()
        );
        assert!(
            !repo
                .sibling_name_exists(Some(parent), "sub", Some(sub))
                .await
                .unwrap()
        );

        assert!(repo.delete_and_reparent(parent, time::now()).await.unwrap());
        let name = async |id| repo.get(id).await.unwrap().unwrap().name;
        assert_eq!(name(second).await, "Sub (2)");
        assert_eq!(name(sub).await, "Sub (3)");
        assert_eq!(name(same).await, "Finance");
    }

    #[tokio::test]
    async fn descendants() {
        let repo = WorkflowFolderRepo::new(connect_in_memory().await.unwrap());
        let a = folder(&repo, "a", None).await;
        let b = folder(&repo, "b", Some(a)).await;
        let c = folder(&repo, "c", Some(b)).await;
        for (ancestor, candidate, expected) in [
            (a, a, true),
            (a, c, true),
            (b, c, true),
            (c, a, false),
            (b, a, false),
        ] {
            assert_eq!(
                repo.is_descendant(ancestor, candidate).await.unwrap(),
                expected
            );
        }
        // Existing cycles (never created by the API) do not hang the walk.
        repo.update(a, "a", Some(c), time::now()).await.unwrap();
        assert!(!repo.is_descendant(Uuid::now_v7(), a).await.unwrap());
    }
}
