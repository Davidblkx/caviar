//! Per-job scratch directories under `<data>/workspace/<job_id>/`, with every path checked so
//! nodes cannot read or write outside their own job's folder.

use std::collections::HashSet;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Folder name of the workspace root inside `CAVIAR_DATA_FOLDER`.
pub const WORKSPACE_DIR_NAME: &str = "workspace";

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("unsafe workspace path {path:?}: {reason}")]
    UnsafePath { path: String, reason: &'static str },
    #[error("workspace file not found: {0}")]
    NotFound(String),
    #[error("workspace I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("workspace JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

impl WorkspaceError {
    fn unsafe_path(path: &str, reason: &'static str) -> Self {
        Self::UnsafePath {
            path: path.to_owned(),
            reason,
        }
    }
}

/// A file inside a job workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFileMeta {
    /// File name without directories.
    pub name: String,
    /// Path relative to the workspace root, `/`-separated.
    pub rel_path: String,
    pub size_bytes: u64,
    pub modified_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct WorkspaceManager {
    root: PathBuf,
}

impl WorkspaceManager {
    /// Workspaces live in `<data_folder>/workspace/`.
    pub fn new(data_folder: &Path) -> Self {
        Self {
            root: data_folder.join(WORKSPACE_DIR_NAME),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Handle to a job's workspace. The directory is created on first write.
    pub fn open_job(&self, job_id: Uuid) -> WorkspaceHandle {
        WorkspaceHandle {
            job_id,
            dir: self.root.join(job_id.to_string()),
        }
    }

    /// Removes job workspaces not modified for `keep_hours` whose job is not in
    /// `active_job_ids`. Returns how many were removed. Unknown folders are left alone.
    pub async fn cleanup_expired(
        &self,
        keep_hours: u64,
        active_job_ids: &HashSet<Uuid>,
    ) -> Result<usize, WorkspaceError> {
        let root = self.root.clone();
        let active = active_job_ids.clone();
        let max_age = Duration::from_secs(keep_hours.saturating_mul(3600));
        tokio::task::spawn_blocking(move || cleanup_blocking(&root, max_age, &active))
            .await
            .map_err(io::Error::other)?
    }
}

fn cleanup_blocking(
    root: &Path,
    max_age: Duration,
    active: &HashSet<Uuid>,
) -> Result<usize, WorkspaceError> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.into()),
    };
    let now = SystemTime::now();
    let mut removed = 0;
    for entry in entries {
        let entry = entry?;
        let Some(job_id) = entry
            .file_name()
            .to_str()
            .and_then(|n| Uuid::parse_str(n).ok())
        else {
            continue;
        };
        let meta = entry.metadata()?;
        if !meta.is_dir() || active.contains(&job_id) {
            continue;
        }
        let age = now
            .duration_since(meta.modified()?)
            .unwrap_or(Duration::ZERO);
        if age >= max_age {
            std::fs::remove_dir_all(entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Scoped access to one job's workspace directory.
#[derive(Debug, Clone)]
pub struct WorkspaceHandle {
    job_id: Uuid,
    dir: PathBuf,
}

impl WorkspaceHandle {
    pub fn job_id(&self) -> Uuid {
        self.job_id
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Maps a relative path to an absolute path inside this workspace.
    ///
    /// Rejects empty and absolute paths, `..`, backslashes, drive prefixes and NUL bytes, and
    /// any path whose existing part resolves (through symlinks) outside the workspace.
    pub fn resolve_safe(&self, rel_path: &str) -> Result<PathBuf, WorkspaceError> {
        if rel_path.trim().is_empty() {
            return Err(WorkspaceError::unsafe_path(rel_path, "empty path"));
        }
        if rel_path.contains('\0') {
            return Err(WorkspaceError::unsafe_path(rel_path, "NUL byte"));
        }
        if rel_path.contains('\\') {
            return Err(WorkspaceError::unsafe_path(rel_path, "backslash"));
        }
        if rel_path.starts_with('/') {
            return Err(WorkspaceError::unsafe_path(rel_path, "absolute path"));
        }
        let bytes = rel_path.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            return Err(WorkspaceError::unsafe_path(rel_path, "drive prefix"));
        }

        let mut resolved = self.dir.clone();
        let mut depth = 0;
        for component in Path::new(rel_path).components() {
            match component {
                Component::Normal(part) => {
                    resolved.push(part);
                    depth += 1;
                }
                Component::CurDir => {}
                Component::ParentDir => {
                    return Err(WorkspaceError::unsafe_path(rel_path, "`..` component"));
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(WorkspaceError::unsafe_path(rel_path, "absolute path"));
                }
            }
        }
        if depth == 0 {
            return Err(WorkspaceError::unsafe_path(rel_path, "no file name"));
        }

        self.ensure_no_escape(rel_path, &resolved)?;
        Ok(resolved)
    }

    /// Canonicalises the deepest existing ancestor of `path` and checks it is still inside
    /// the workspace, so a symlink planted in the workspace cannot point elsewhere.
    fn ensure_no_escape(&self, rel_path: &str, path: &Path) -> Result<(), WorkspaceError> {
        let root = match self.dir.canonicalize() {
            Ok(root) => root,
            // Nothing exists yet, so nothing can be a symlink.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let mut probe = Some(path);
        while let Some(candidate) = probe {
            match candidate.canonicalize() {
                Ok(real) => {
                    return if real.starts_with(&root) {
                        Ok(())
                    } else {
                        Err(WorkspaceError::unsafe_path(
                            rel_path,
                            "resolves outside the workspace",
                        ))
                    };
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    // A dangling symlink is not followed by canonicalize; refuse it.
                    if candidate.symlink_metadata().is_ok() {
                        return Err(WorkspaceError::unsafe_path(rel_path, "dangling symlink"));
                    }
                    probe = candidate.parent();
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// Writes atomically (temp file + rename), creating parent directories.
    pub async fn write_bytes(
        &self,
        rel_path: &str,
        data: &[u8],
    ) -> Result<PathBuf, WorkspaceError> {
        let path = self.resolve_safe(rel_path)?;
        let parent = path.parent().unwrap_or(&self.dir);
        tokio::fs::create_dir_all(parent).await?;
        // Re-check now that intermediate directories exist.
        self.ensure_no_escape(rel_path, &path)?;

        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tmp = parent.join(format!(".{file_name}.tmp.{}", Uuid::now_v7()));
        if let Err(e) = tokio::fs::write(&tmp, data).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e.into());
        }
        if let Err(e) = tokio::fs::rename(&tmp, &path).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e.into());
        }
        Ok(path)
    }

    pub async fn write_json<T: Serialize + ?Sized>(
        &self,
        rel_path: &str,
        value: &T,
    ) -> Result<PathBuf, WorkspaceError> {
        let bytes = serde_json::to_vec_pretty(value)?;
        self.write_bytes(rel_path, &bytes).await
    }

    pub async fn read_bytes(&self, rel_path: &str) -> Result<Vec<u8>, WorkspaceError> {
        let path = self.resolve_safe(rel_path)?;
        match tokio::fs::read(&path).await {
            Ok(bytes) => Ok(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                Err(WorkspaceError::NotFound(rel_path.to_owned()))
            }
            Err(e) => Err(e.into()),
        }
    }

    pub async fn read_to_string(&self, rel_path: &str) -> Result<String, WorkspaceError> {
        let bytes = self.read_bytes(rel_path).await?;
        String::from_utf8(bytes)
            .map_err(|e| WorkspaceError::Io(io::Error::new(io::ErrorKind::InvalidData, e)))
    }

    /// Every regular file in the workspace (recursively), sorted by path. Symlinks and
    /// in-progress temp files are skipped.
    pub async fn list_files(&self) -> Result<Vec<WorkspaceFileMeta>, WorkspaceError> {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || list_blocking(&dir))
            .await
            .map_err(io::Error::other)?
    }

    /// Removes the whole workspace. Succeeds if it does not exist.
    pub async fn delete_workspace(&self) -> Result<(), WorkspaceError> {
        match tokio::fs::remove_dir_all(&self.dir).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

fn is_temp_file(name: &str) -> bool {
    name.starts_with('.') && name.contains(".tmp.")
}

fn list_blocking(root: &Path) -> Result<Vec<WorkspaceFileMeta>, WorkspaceError> {
    let mut files = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel_dir) = stack.pop() {
        let entries = match std::fs::read_dir(root.join(&rel_dir)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = rel_dir.join(&name);
            if file_type.is_dir() {
                stack.push(rel);
            } else if file_type.is_file() && !is_temp_file(&name) {
                let meta = entry.metadata()?;
                files.push(WorkspaceFileMeta {
                    rel_path: rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/"),
                    name,
                    size_bytes: meta.len(),
                    modified_at: meta.modified().map(DateTime::<Utc>::from)?,
                });
            }
        }
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn handle(dir: &TempDir) -> (WorkspaceManager, WorkspaceHandle) {
        let manager = WorkspaceManager::new(dir.path());
        let handle = manager.open_job(Uuid::now_v7());
        (manager, handle)
    }

    #[tokio::test]
    async fn write_read_list_delete() {
        let dir = TempDir::new().unwrap();
        let (manager, ws) = handle(&dir);
        assert_eq!(ws.dir(), manager.root().join(ws.job_id().to_string()));
        assert!(ws.list_files().await.unwrap().is_empty());

        ws.write_bytes("invoice.pdf", b"%PDF-1.7").await.unwrap();
        ws.write_bytes("./nested/deep/data.txt", b"hello")
            .await
            .unwrap();
        ws.write_json("nested/meta.json", &serde_json::json!({ "a": 1 }))
            .await
            .unwrap();
        // Overwrite is atomic and leaves no temp files.
        ws.write_bytes("invoice.pdf", b"%PDF-2.0").await.unwrap();

        assert_eq!(ws.read_bytes("invoice.pdf").await.unwrap(), b"%PDF-2.0");
        assert_eq!(
            ws.read_to_string("nested/deep/data.txt").await.unwrap(),
            "hello"
        );
        assert!(matches!(
            ws.read_bytes("missing.txt").await,
            Err(WorkspaceError::NotFound(_))
        ));

        let files = ws.list_files().await.unwrap();
        let paths: Vec<_> = files.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(
            paths,
            ["invoice.pdf", "nested/deep/data.txt", "nested/meta.json"]
        );
        assert_eq!(files[0].name, "invoice.pdf");
        assert_eq!(files[0].size_bytes, 8);

        ws.delete_workspace().await.unwrap();
        assert!(!ws.dir().exists());
        ws.delete_workspace().await.unwrap();
    }

    #[test]
    fn rejects_unsafe_paths() {
        let dir = TempDir::new().unwrap();
        let (_, ws) = handle(&dir);
        for bad in [
            "",
            "  ",
            "../etc/passwd",
            "/abs/path",
            "a/../../b",
            "a/..",
            "..",
            ".",
            "C:/windows",
            "c:evil",
            "a\\..\\b",
            "nul\0byte",
        ] {
            assert!(
                matches!(ws.resolve_safe(bad), Err(WorkspaceError::UnsafePath { .. })),
                "{bad:?} should be rejected"
            );
        }
        assert_eq!(
            ws.resolve_safe("a/b.txt").unwrap(),
            ws.dir().join("a/b.txt")
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rejects_symlink_escapes() {
        let dir = TempDir::new().unwrap();
        let outside = TempDir::new().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "top secret").unwrap();
        let (_, ws) = handle(&dir);
        ws.write_bytes("ok.txt", b"ok").await.unwrap();

        std::os::unix::fs::symlink(outside.path(), ws.dir().join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.txt"), ws.dir().join("s.txt"))
            .unwrap();
        std::os::unix::fs::symlink("/nonexistent/target", ws.dir().join("dangling")).unwrap();

        for bad in ["link/secret.txt", "link/new.txt", "s.txt", "dangling"] {
            assert!(
                matches!(ws.resolve_safe(bad), Err(WorkspaceError::UnsafePath { .. })),
                "{bad:?} should be rejected"
            );
        }
        assert!(ws.write_bytes("link/new.txt", b"x").await.is_err());
        assert!(!outside.path().join("new.txt").exists());
        // Symlinks are not listed.
        let names: Vec<_> = ws
            .list_files()
            .await
            .unwrap()
            .into_iter()
            .map(|f| f.name)
            .collect();
        assert_eq!(names, ["ok.txt"]);
    }

    #[tokio::test]
    async fn cleanup_removes_only_inactive_expired_workspaces() {
        let dir = TempDir::new().unwrap();
        let manager = WorkspaceManager::new(dir.path());
        let done = manager.open_job(Uuid::now_v7());
        let active = manager.open_job(Uuid::now_v7());
        done.write_bytes("a.txt", b"1").await.unwrap();
        active.write_bytes("a.txt", b"1").await.unwrap();
        std::fs::create_dir_all(manager.root().join("not-a-job")).unwrap();

        let active_ids = HashSet::from([active.job_id()]);
        // Nothing is older than 1 hour.
        assert_eq!(manager.cleanup_expired(1, &active_ids).await.unwrap(), 0);
        // keep_hours = 0 removes every inactive job workspace.
        assert_eq!(manager.cleanup_expired(0, &active_ids).await.unwrap(), 1);
        assert!(!done.dir().exists());
        assert!(active.dir().exists());
        assert!(manager.root().join("not-a-job").exists());
    }
}
