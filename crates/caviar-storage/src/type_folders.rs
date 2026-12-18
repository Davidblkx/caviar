//! `type_folders` table: nested folders that organize Complex Types. Unlike workflows, types
//! only need a unique name within their folder.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::custom_types;
use crate::time::{fmt_ts, parse_ts, parse_uuid};
use crate::workflow_folders::{FolderWriteError, claim_name as claim_folder_name};
use crate::workflows::name_key;
use crate::{SqlitePool, StorageError};

/// Longest type name (`caviar-core` enforces it on input).
pub const MAX_TYPE_NAME_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeFolderRow {
    pub id: Uuid,
    pub name: String,
    /// `None` = root.
    pub parent_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn from_row(row: &SqliteRow) -> Result<TypeFolderRow, StorageError> {
    let parent_id: Option<&str> = row.try_get("parent_id")?;
    Ok(TypeFolderRow {
        id: parse_uuid("type_folders.id", row.try_get("id")?)?,
        name: row.try_get("name")?,
        parent_id: parent_id
            .map(|id| parse_uuid("type_folders.parent_id", id))
            .transpose()?,
        created_at: parse_ts("type_folders.created_at", row.try_get("created_at")?)?,
        updated_at: parse_ts("type_folders.updated_at", row.try_get("updated_at")?)?,
    })
}

fn opt_str(id: Option<Uuid>) -> Option<String> {
    id.map(|id| id.to_string())
}

/// `name`, or `name_2`, `name_3`… until it is not in `taken` (which then gets it). The name
/// is shortened when the suffix would make it too long.
fn claim_type_name(name: &str, taken: &mut HashSet<String>) -> String {
    let mut candidate = name.to_owned();
    let mut n = 2;
    while !taken.insert(name_key(&candidate)) {
        let suffix = format!("_{n}");
        candidate = name
            .chars()
            .take(MAX_TYPE_NAME_LEN - suffix.len())
            .collect();
        candidate.push_str(&suffix);
        n += 1;
    }
    candidate
}

/// Every folder, by name.
pub async fn list_in(conn: &mut SqliteConnection) -> Result<Vec<TypeFolderRow>, StorageError> {
    let rows = sqlx::query("SELECT * FROM type_folders ORDER BY name COLLATE NOCASE, id")
        .fetch_all(&mut *conn)
        .await?;
    rows.iter().map(from_row).collect()
}

pub async fn get_in(
    conn: &mut SqliteConnection,
    id: Uuid,
) -> Result<Option<TypeFolderRow>, StorageError> {
    let row = sqlx::query("SELECT * FROM type_folders WHERE id = ?")
        .bind(id.to_string())
        .fetch_optional(&mut *conn)
        .await?;
    row.as_ref().map(from_row).transpose()
}

pub async fn exists_in(conn: &mut SqliteConnection, id: Uuid) -> Result<bool, StorageError> {
    Ok(
        sqlx::query_scalar::<_, i64>("SELECT EXISTS(SELECT 1 FROM type_folders WHERE id = ?)")
            .bind(id.to_string())
            .fetch_one(&mut *conn)
            .await?
            != 0,
    )
}

pub async fn create_in(
    conn: &mut SqliteConnection,
    folder: &TypeFolderRow,
) -> Result<(), StorageError> {
    sqlx::query(
        "INSERT INTO type_folders (id, name, parent_id, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(folder.id.to_string())
    .bind(&folder.name)
    .bind(opt_str(folder.parent_id))
    .bind(fmt_ts(folder.created_at))
    .bind(fmt_ts(folder.updated_at))
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn update_in(
    conn: &mut SqliteConnection,
    id: Uuid,
    name: &str,
    parent_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<bool, StorageError> {
    let res =
        sqlx::query("UPDATE type_folders SET name = ?, parent_id = ?, updated_at = ? WHERE id = ?")
            .bind(name)
            .bind(opt_str(parent_id))
            .bind(fmt_ts(now))
            .bind(id.to_string())
            .execute(&mut *conn)
            .await?;
    Ok(res.rows_affected() > 0)
}

/// Folder names from the root down to `id`, joined with `/`. Stops at a missing parent or a
/// cycle.
pub fn folder_path(folders: &[TypeFolderRow], id: Uuid) -> String {
    let by_id: HashMap<Uuid, &TypeFolderRow> = folders.iter().map(|f| (f.id, f)).collect();
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    let mut current = Some(id);
    while let Some(folder) = current.and_then(|id| by_id.get(&id)) {
        if !seen.insert(folder.id) {
            break;
        }
        names.push(folder.name.as_str());
        current = folder.parent_id;
    }
    names.reverse();
    names.join("/")
}

/// Whether another folder in `parent_id` has `name`, ignoring case and surrounding spaces.
pub fn sibling_name_exists_in(
    folders: &[TypeFolderRow],
    parent_id: Option<Uuid>,
    name: &str,
    exclude_id: Option<Uuid>,
) -> bool {
    let wanted = name_key(name);
    folders.iter().any(|f| {
        f.parent_id == parent_id && Some(f.id) != exclude_id && name_key(&f.name) == wanted
    })
}

/// Whether `candidate` is `ancestor` or lies somewhere inside it.
pub fn is_descendant_in(folders: &[TypeFolderRow], ancestor: Uuid, candidate: Uuid) -> bool {
    let parents: HashMap<Uuid, Option<Uuid>> =
        folders.iter().map(|f| (f.id, f.parent_id)).collect();
    let mut seen = HashSet::new();
    let mut current = Some(candidate);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        if !seen.insert(id) {
            break;
        }
        current = parents.get(&id).copied().flatten();
    }
    false
}

#[derive(Debug, Clone)]
pub struct TypeFolderRepo {
    pool: SqlitePool,
}

impl TypeFolderRepo {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// Every folder, by name.
    pub async fn list(&self) -> Result<Vec<TypeFolderRow>, StorageError> {
        list_in(&mut *self.pool.acquire().await?).await
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<TypeFolderRow>, StorageError> {
        get_in(&mut *self.pool.acquire().await?, id).await
    }

    /// Creates a folder after atomically checking its parent and sibling name uniqueness.
    pub async fn create_checked(
        &self,
        name: String,
        parent_id: Option<Uuid>,
        now: DateTime<Utc>,
    ) -> Result<TypeFolderRow, FolderWriteError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        let existing = list_in(&mut tx).await?;
        if let Some(pid) = parent_id
            && !existing.iter().any(|f| f.id == pid)
        {
            return Err(FolderWriteError::UnknownParent(pid));
        }
        if sibling_name_exists_in(&existing, parent_id, &name, None) {
            return Err(FolderWriteError::DuplicateName(name));
        }
        let row = TypeFolderRow {
            id: Uuid::now_v7(),
            name,
            parent_id,
            created_at: now,
            updated_at: now,
        };
        create_in(&mut tx, &row).await?;
        tx.commit().await?;
        Ok(row)
    }

    /// Renames and/or moves a folder atomically, checking existence, parent, cycles and
    /// sibling names.
    pub async fn update_checked(
        &self,
        id: Uuid,
        name: String,
        parent_id: Option<Uuid>,
        now: DateTime<Utc>,
    ) -> Result<TypeFolderRow, FolderWriteError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        let existing = list_in(&mut tx).await?;
        let Some(current) = existing.iter().find(|f| f.id == id) else {
            return Err(FolderWriteError::NotFound);
        };
        if let Some(pid) = parent_id {
            if !existing.iter().any(|f| f.id == pid) {
                return Err(FolderWriteError::UnknownParent(pid));
            }
            if is_descendant_in(&existing, id, pid) {
                return Err(FolderWriteError::Cycle);
            }
        }
        if sibling_name_exists_in(&existing, parent_id, &name, Some(id)) {
            return Err(FolderWriteError::DuplicateName(name));
        }
        update_in(&mut tx, id, &name, parent_id, now).await?;
        tx.commit().await?;
        Ok(TypeFolderRow {
            id,
            name,
            parent_id,
            created_at: current.created_at,
            updated_at: now,
        })
    }

    /// Deletes a folder, moving its types and subfolders up to its parent. Where a name is
    /// taken there, a type gets a `_2` suffix and a subfolder a ` (2)` suffix. Returns
    /// `false` if it does not exist.
    pub async fn delete_and_reparent(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<bool, StorageError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        let folders = list_in(&mut tx).await?;
        let Some(parent_id) = folders.iter().find(|f| f.id == id).map(|f| f.parent_id) else {
            return Ok(false);
        };

        // Whatever can keep its name goes first, so no suffix takes it from them.
        // Workflow-local types have no folder either, but are not in the root.
        let types = custom_types::list_global(&mut tx).await?;
        let mut taken: HashSet<String> = types
            .iter()
            .filter(|t| t.folder_id == parent_id)
            .map(|t| name_key(&t.name))
            .collect();
        let (colliding, free): (Vec<_>, Vec<_>) = types
            .iter()
            .filter(|t| t.folder_id == Some(id))
            .partition(|t| taken.contains(&name_key(&t.name)));
        for ty in free.into_iter().chain(colliding) {
            let name = claim_type_name(&ty.name, &mut taken);
            sqlx::query(
                "UPDATE custom_types SET folder_id = ?, name = ?, updated_at = ? WHERE id = ?",
            )
            .bind(opt_str(parent_id))
            .bind(name)
            .bind(fmt_ts(now))
            .bind(ty.id.to_string())
            .execute(&mut *tx)
            .await?;
        }

        let mut taken: HashSet<String> = folders
            .iter()
            .filter(|f| f.parent_id == parent_id && f.id != id)
            .map(|f| name_key(&f.name))
            .collect();
        let (colliding, free): (Vec<_>, Vec<_>) = folders
            .iter()
            .filter(|f| f.parent_id == Some(id))
            .partition(|f| taken.contains(&name_key(&f.name)));
        for child in free.into_iter().chain(colliding) {
            let name = claim_folder_name(&child.name, &mut taken);
            update_in(&mut tx, child.id, &name, parent_id, now).await?;
        }

        sqlx::query("DELETE FROM type_folders WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use caviar_protocol::types::CustomTypeInput;

    use super::*;
    use crate::custom_types::CustomTypeRepo;
    use crate::{connect_in_memory, time};

    struct Fixture {
        pool: SqlitePool,
        folders: TypeFolderRepo,
        types: CustomTypeRepo,
    }

    impl Fixture {
        async fn new() -> Self {
            let pool = connect_in_memory().await.unwrap();
            Self {
                folders: TypeFolderRepo::new(pool.clone()),
                types: CustomTypeRepo::new(pool.clone()),
                pool,
            }
        }

        async fn folder(&self, name: &str, parent_id: Option<Uuid>) -> Uuid {
            let row = self
                .folders
                .create_checked(name.into(), parent_id, time::now())
                .await
                .unwrap();
            assert_eq!(self.folders.get(row.id).await.unwrap().unwrap(), row);
            row.id
        }

        async fn ty(&self, name: &str, folder_id: Option<Uuid>) -> Uuid {
            let input = CustomTypeInput {
                name: name.into(),
                folder_id,
                ..Default::default()
            };
            let id = Uuid::now_v7();
            self.types.create(id, &input, time::now()).await.unwrap();
            id
        }

        async fn type_at(&self, id: Uuid) -> (String, Option<Uuid>) {
            let ty = self.types.get(id).await.unwrap().unwrap();
            (ty.name, ty.folder_id)
        }

        async fn folder_at(&self, id: Uuid) -> (String, Option<Uuid>) {
            let f = self.folders.get(id).await.unwrap().unwrap();
            (f.name, f.parent_id)
        }

        async fn delete(&self, id: Uuid) -> bool {
            self.folders
                .delete_and_reparent(id, time::now())
                .await
                .unwrap()
        }
    }

    #[tokio::test]
    async fn deleting_moves_contents_up() {
        let f = Fixture::new().await;
        let root = f.folder("Root", None).await;
        let email = f.folder("Email", Some(root)).await;
        let sub = f.folder("Sub", Some(email)).await;
        let ty = f.ty("result", Some(email)).await;
        let deep = f.ty("result", Some(sub)).await;

        assert!(f.delete(email).await);
        assert_eq!(f.type_at(ty).await, ("result".into(), Some(root)));
        assert_eq!(f.folder_at(sub).await, ("Sub".into(), Some(root)));
        assert!(f.delete(root).await);
        assert_eq!(f.type_at(ty).await, ("result".into(), None));
        assert_eq!(f.folder_at(sub).await, ("Sub".into(), None));
        assert_eq!(f.type_at(deep).await, ("result".into(), Some(sub)));
        assert!(!f.delete(root).await);
    }

    #[tokio::test]
    async fn colliding_types_get_a_valid_suffix() {
        let f = Fixture::new().await;
        let long = "x".repeat(MAX_TYPE_NAME_LEN);
        f.ty("Result", None).await;
        f.ty(&long, None).await;
        let email = f.folder("Email", None).await;
        let result = f.ty("result", Some(email)).await;
        let second = f.ty("result_2", Some(email)).await;
        let long_id = f.ty(&long, Some(email)).await;

        assert!(f.delete(email).await);
        assert_eq!(f.type_at(second).await.0, "result_2");
        assert_eq!(f.type_at(result).await.0, "result_3");
        let shortened = f.type_at(long_id).await.0;
        assert_eq!(shortened, format!("{}_2", "x".repeat(62)));
        assert_eq!(shortened.len(), MAX_TYPE_NAME_LEN);
    }

    #[tokio::test]
    async fn workflow_local_types_do_not_collide() {
        let f = Fixture::new().await;
        let workflow = crate::workflows::tests::create_empty(&f.pool, "w").await;
        let local = CustomTypeInput {
            name: "Result".into(),
            workflow_id: Some(workflow),
            ..Default::default()
        };
        let local_id = Uuid::now_v7();
        f.types.create(local_id, &local, time::now()).await.unwrap();
        let email = f.folder("Email", None).await;
        let result = f.ty("Result", Some(email)).await;

        assert!(f.delete(email).await);
        assert_eq!(f.type_at(result).await, ("Result".into(), None));
        assert_eq!(f.type_at(local_id).await, ("Result".into(), None));
    }

    #[tokio::test]
    async fn colliding_subfolders_get_a_suffix() {
        let f = Fixture::new().await;
        f.folder("SUB", None).await;
        let email = f.folder("Email", None).await;
        let sub = f.folder("Sub", Some(email)).await;
        // The deleted folder's own name is free again.
        let same = f.folder("Email", Some(email)).await;
        assert!(f.delete(email).await);
        assert_eq!(f.folder_at(sub).await.0, "Sub (2)");
        assert_eq!(f.folder_at(same).await.0, "Email");
    }

    #[tokio::test]
    async fn writes_check_parents_names_and_cycles() {
        let f = Fixture::new().await;
        let a = f.folder("a", None).await;
        let b = f.folder("b", Some(a)).await;
        let c = f.folder("c", Some(b)).await;
        let all = f.folders.list().await.unwrap();
        for (ancestor, candidate, expected) in [(a, a, true), (a, c, true), (c, a, false)] {
            assert_eq!(is_descendant_in(&all, ancestor, candidate), expected);
        }

        let now = time::now();
        let update = async |id, name: &str, parent| {
            f.folders.update_checked(id, name.into(), parent, now).await
        };
        for parent in [a, c] {
            assert!(matches!(
                update(a, "a", Some(parent)).await,
                Err(FolderWriteError::Cycle)
            ));
        }
        let missing = Uuid::now_v7();
        assert!(matches!(
            update(a, "a", Some(missing)).await,
            Err(FolderWriteError::UnknownParent(id)) if id == missing
        ));
        assert!(matches!(
            update(missing, "x", None).await,
            Err(FolderWriteError::NotFound)
        ));
        assert!(matches!(
            update(b, " A ", None).await,
            Err(FolderWriteError::DuplicateName(_))
        ));
        // Changing only the case of its own name is fine.
        assert_eq!(update(a, "A", None).await.unwrap().name, "A");
    }
}
