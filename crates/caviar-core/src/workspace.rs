//! Isolated per-job filesystem workspaces under `<data_dir>/workspace/<job_id>/`
//! with atomic writes (`.tmp` + rename) and draft cleanup on uncommitted drop.

use std::path::{Component, Path, PathBuf};

use caviar_protocol::JobId;
use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

/// Errors returned by workspace operations.
#[derive(Debug, Error)]
pub enum WorkspaceError {
    #[error("invalid workspace relative path '{0}'")]
    InvalidPath(String),

    #[error("workspace I/O error at '{path}': {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("failed to serialize JSON for '{path}': {source}")]
    SerializeJson {
        path: PathBuf,
        source: serde_json::Error,
    },

    #[error("failed to deserialize JSON from '{path}': {source}")]
    DeserializeJson {
        path: PathBuf,
        source: serde_json::Error,
    },
}

/// Manages per-job workspace directories rooted at a configured base directory.
#[derive(Debug, Clone)]
pub struct WorkspaceManager {
    root: PathBuf,
}

impl WorkspaceManager {
    /// Creates a new workspace manager rooted at `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Returns the root directory containing all job workspaces.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Computes the directory path for a specific job ID.
    #[must_use]
    pub fn workspace_dir(&self, job_id: JobId) -> PathBuf {
        self.root.join(job_id.to_string())
    }

    /// Allocates a new workspace directory wrapped in a [`WorkspaceDraft`].
    ///
    /// If the draft is dropped without calling [`WorkspaceDraft::commit`], the
    /// created directory is removed automatically.
    pub async fn create_draft(&self, job_id: JobId) -> Result<WorkspaceDraft, WorkspaceError> {
        let dir = self.workspace_dir(job_id);
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|source| WorkspaceError::Io {
                path: dir.clone(),
                source,
            })?;
        Ok(WorkspaceDraft {
            handle: WorkspaceHandle { job_id, dir },
            committed: false,
        })
    }

    /// Opens a handle for an existing job workspace (creating the directory if needed).
    pub async fn open(&self, job_id: JobId) -> Result<WorkspaceHandle, WorkspaceError> {
        let dir = self.workspace_dir(job_id);
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|source| WorkspaceError::Io {
                path: dir.clone(),
                source,
            })?;
        Ok(WorkspaceHandle { job_id, dir })
    }

    /// Returns a handle without touching the filesystem (useful for inspection/cleanup).
    #[must_use]
    pub fn handle(&self, job_id: JobId) -> WorkspaceHandle {
        WorkspaceHandle {
            job_id,
            dir: self.workspace_dir(job_id),
        }
    }

    /// Idempotently deletes a job's workspace directory.
    pub async fn delete_workspace(&self, job_id: JobId) -> Result<(), WorkspaceError> {
        self.handle(job_id).delete_self().await
    }
}

/// Uncommitted workspace directory created by a trigger before DB persistence.
///
/// Dropping an uncommitted draft deletes the directory so failed or deduplicated
/// trigger runs never leak orphan files.
#[derive(Debug)]
pub struct WorkspaceDraft {
    handle: WorkspaceHandle,
    committed: bool,
}

impl WorkspaceDraft {
    /// Returns the job ID associated with this draft workspace.
    #[must_use]
    pub const fn job_id(&self) -> JobId {
        self.handle.job_id
    }

    /// Borrows the underlying [`WorkspaceHandle`] for atomic file writes.
    #[must_use]
    pub const fn handle(&self) -> &WorkspaceHandle {
        &self.handle
    }

    /// Disarms automatic drop cleanup and yields the committed [`WorkspaceHandle`].
    #[must_use]
    pub fn commit(mut self) -> WorkspaceHandle {
        self.committed = true;
        self.handle.clone()
    }
}

impl Drop for WorkspaceDraft {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_dir_all(&self.handle.dir);
        }
    }
}

/// Safe, atomic file accessor scoped to a single job's workspace directory.
#[derive(Debug, Clone)]
pub struct WorkspaceHandle {
    job_id: JobId,
    dir: PathBuf,
}

impl WorkspaceHandle {
    /// Returns the job ID owning this workspace.
    #[must_use]
    pub const fn job_id(&self) -> JobId {
        self.job_id
    }

    /// Returns the absolute/root path of this job's workspace directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// Resolves a validated relative path inside this workspace.
    pub fn resolve(&self, relative_path: &str) -> Result<PathBuf, WorkspaceError> {
        let rel = validate_relative_path(relative_path)?;
        Ok(self.dir.join(rel))
    }

    /// Atomically writes `bytes` to `relative_path` via a sibling `.tmp` file + rename.
    pub async fn write_bytes(
        &self,
        relative_path: &str,
        bytes: &[u8],
    ) -> Result<PathBuf, WorkspaceError> {
        let target = self.resolve(relative_path)?;
        let parent = target.parent().unwrap_or(&self.dir);
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|source| WorkspaceError::Io {
                path: parent.to_path_buf(),
                source,
            })?;

        let file_name = target
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| WorkspaceError::InvalidPath(relative_path.to_string()))?;
        let tmp_path = parent.join(format!(".{file_name}.{}.tmp", Uuid::now_v7()));

        let write_result = async {
            let mut file = tokio::fs::File::create(&tmp_path).await?;
            file.write_all(bytes).await?;
            file.flush().await?;
            file.sync_all().await?;
            drop(file);
            tokio::fs::rename(&tmp_path, &target).await
        }
        .await;

        if let Err(source) = write_result {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(WorkspaceError::Io {
                path: target,
                source,
            });
        }

        Ok(target)
    }

    /// Atomically serializes `value` as pretty JSON to `relative_path`.
    pub async fn write_json<T: Serialize>(
        &self,
        relative_path: &str,
        value: &T,
    ) -> Result<PathBuf, WorkspaceError> {
        let target = self.resolve(relative_path)?;
        let bytes =
            serde_json::to_vec_pretty(value).map_err(|source| WorkspaceError::SerializeJson {
                path: target,
                source,
            })?;
        self.write_bytes(relative_path, &bytes).await
    }

    /// Reads raw bytes from `relative_path`.
    pub async fn read_bytes(&self, relative_path: &str) -> Result<Vec<u8>, WorkspaceError> {
        let target = self.resolve(relative_path)?;
        tokio::fs::read(&target)
            .await
            .map_err(|source| WorkspaceError::Io {
                path: target,
                source,
            })
    }

    /// Reads a UTF-8 string from `relative_path`.
    pub async fn read_string(&self, relative_path: &str) -> Result<String, WorkspaceError> {
        let target = self.resolve(relative_path)?;
        tokio::fs::read_to_string(&target)
            .await
            .map_err(|source| WorkspaceError::Io {
                path: target,
                source,
            })
    }

    /// Reads and deserializes a JSON file from `relative_path`.
    pub async fn read_json<T: DeserializeOwned>(
        &self,
        relative_path: &str,
    ) -> Result<T, WorkspaceError> {
        let target = self.resolve(relative_path)?;
        let bytes = tokio::fs::read(&target)
            .await
            .map_err(|source| WorkspaceError::Io {
                path: target.clone(),
                source,
            })?;
        serde_json::from_slice(&bytes).map_err(|source| WorkspaceError::DeserializeJson {
            path: target,
            source,
        })
    }

    /// Returns `true` if `relative_path` exists inside this workspace.
    pub async fn exists(&self, relative_path: &str) -> Result<bool, WorkspaceError> {
        let target = self.resolve(relative_path)?;
        tokio::fs::try_exists(&target)
            .await
            .map_err(|source| WorkspaceError::Io {
                path: target,
                source,
            })
    }

    /// Lists top-level files (excluding hidden `.tmp` files) sorted lexicographically.
    pub async fn list_files(&self) -> Result<Vec<String>, WorkspaceError> {
        let mut files = Vec::new();
        let mut entries = match tokio::fs::read_dir(&self.dir).await {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(files),
            Err(source) => {
                return Err(WorkspaceError::Io {
                    path: self.dir.clone(),
                    source,
                });
            }
        };

        while let Some(entry) = entries
            .next_entry()
            .await
            .map_err(|source| WorkspaceError::Io {
                path: self.dir.clone(),
                source,
            })?
        {
            let file_type = entry
                .file_type()
                .await
                .map_err(|source| WorkspaceError::Io {
                    path: entry.path(),
                    source,
                })?;
            if file_type.is_file()
                && let Some(name) = entry.file_name().to_str()
                && !name.ends_with(".tmp")
            {
                files.push(name.to_string());
            }
        }

        files.sort();
        Ok(files)
    }

    /// Idempotently removes this job's entire workspace directory.
    pub async fn delete_self(&self) -> Result<(), WorkspaceError> {
        match tokio::fs::remove_dir_all(&self.dir).await {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(WorkspaceError::Io {
                path: self.dir.clone(),
                source,
            }),
        }
    }
}

fn validate_relative_path(relative_path: &str) -> Result<PathBuf, WorkspaceError> {
    if relative_path.trim().is_empty() {
        return Err(WorkspaceError::InvalidPath(relative_path.to_string()));
    }

    let path = Path::new(relative_path);
    let mut normalized = PathBuf::new();

    for component in path.components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(WorkspaceError::InvalidPath(relative_path.to_string()));
            }
        }
    }

    if normalized.as_os_str().is_empty() {
        return Err(WorkspaceError::InvalidPath(relative_path.to_string()));
    }

    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use tempfile::TempDir;

    #[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
    struct SamplePayload {
        amount: String,
        currency: String,
    }

    #[tokio::test]
    async fn atomic_write_read_and_list_files() {
        let temp = TempDir::new().expect("temp dir");
        let manager = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();

        let draft = manager.create_draft(job_id).await.expect("create draft");
        draft
            .handle()
            .write_bytes("invoice.pdf", b"%PDF-1.4 sample")
            .await
            .expect("write pdf");
        draft
            .handle()
            .write_json(
                "message.json",
                &SamplePayload {
                    amount: "12.45".to_string(),
                    currency: "EUR".to_string(),
                },
            )
            .await
            .expect("write json");

        let handle = draft.commit();
        assert!(handle.exists("invoice.pdf").await.expect("exists"));
        assert_eq!(
            handle.list_files().await.expect("list files"),
            vec!["invoice.pdf", "message.json"]
        );

        let payload: SamplePayload = handle.read_json("message.json").await.expect("read json");
        assert_eq!(payload.amount, "12.45");

        // Idempotent delete
        handle.delete_self().await.expect("first delete");
        handle.delete_self().await.expect("second delete");
        assert!(!handle.path().exists());
    }

    #[tokio::test]
    async fn uncommitted_draft_cleans_up_on_drop() {
        let temp = TempDir::new().expect("temp dir");
        let manager = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let expected_dir = manager.workspace_dir(job_id);

        {
            let draft = manager.create_draft(job_id).await.expect("create draft");
            draft
                .handle()
                .write_bytes("temp.txt", b"discard me")
                .await
                .expect("write");
            assert!(expected_dir.exists());
        }

        assert!(
            !expected_dir.exists(),
            "uncommitted draft should be deleted"
        );
    }

    #[tokio::test]
    async fn rejects_path_traversal_and_absolute_paths() {
        let temp = TempDir::new().expect("temp dir");
        let manager = WorkspaceManager::new(temp.path().join("workspace"));
        let handle = manager.open(JobId::new()).await.expect("open workspace");

        for bad in ["../escape.txt", "/etc/passwd", "", "sub/../../out.txt"] {
            let err = handle
                .write_bytes(bad, b"nope")
                .await
                .expect_err("path should be rejected");
            assert!(matches!(err, WorkspaceError::InvalidPath(_)));
        }
    }
}
