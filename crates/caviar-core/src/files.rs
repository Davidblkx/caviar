//! Persistent files: bytes under `<data>/files/YYYY/MM/<uuid>_<name>`, metadata in
//! `stored_files`. Files are only ever addressed by id, never by a client-supplied path.

use std::io;
use std::path::{Component, Path, PathBuf};

use caviar_storage::files::{FilesRepo, StoredFile};
use caviar_storage::time;
use caviar_storage::{SqlitePool, StorageError};
use chrono::Datelike;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::workspace::{WorkspaceError, WorkspaceHandle};

/// Folder name of the persistent files root inside `CAVIAR_DATA_FOLDER`.
pub const FILES_DIR_NAME: &str = "files";
const MAX_FILENAME_CHARS: usize = 100;

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("file I/O error: {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Workspace(#[from] WorkspaceError),
    #[error("stored file {0} is missing on disk")]
    MissingOnDisk(Uuid),
}

#[derive(Debug, Clone)]
pub struct StoredFileService {
    root: PathBuf,
    repo: FilesRepo,
}

impl StoredFileService {
    pub fn new(data_folder: &Path, pool: SqlitePool) -> Self {
        Self {
            root: data_folder.join(FILES_DIR_NAME),
            repo: FilesRepo::new(pool),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Writes `bytes` atomically and records them. The file is removed again if the
    /// database insert fails.
    pub async fn save_bytes(
        &self,
        filename: &str,
        mime_type: &str,
        bytes: &[u8],
    ) -> Result<StoredFile, FileError> {
        let now = time::now();
        let id = Uuid::now_v7();
        let original = base_name(filename);
        let rel_path = format!(
            "{:04}/{:02}/{id}_{}",
            now.year(),
            now.month(),
            sanitize_filename(&original)
        );
        let path = self.root.join(&rel_path);
        let dir = path.parent().expect("rel_path has directories");
        tokio::fs::create_dir_all(dir).await?;
        let tmp = dir.join(format!(".{id}.tmp"));
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;

        let file = StoredFile {
            id,
            rel_path,
            original_filename: original,
            mime_type: if mime_type.trim().is_empty() {
                guess_mime(filename).to_owned()
            } else {
                mime_type.trim().to_owned()
            },
            size_bytes: bytes.len() as u64,
            sha256: sha256_hex(bytes),
            created_at: now,
        };
        if let Err(err) = self.repo.insert(&file).await {
            let _ = tokio::fs::remove_file(&path).await;
            return Err(err.into());
        }
        Ok(file)
    }

    /// Persists a file from a job workspace (used by the `backup` node).
    pub async fn copy_from_workspace(
        &self,
        workspace: &WorkspaceHandle,
        rel_path: &str,
        mime_type: Option<&str>,
    ) -> Result<StoredFile, FileError> {
        let bytes = workspace.read_bytes(rel_path).await?;
        let mime = mime_type.unwrap_or_else(|| guess_mime(rel_path));
        self.save_bytes(rel_path, mime, &bytes).await
    }

    pub async fn get_meta(&self, id: Uuid) -> Result<Option<StoredFile>, FileError> {
        Ok(self.repo.get(id).await?)
    }

    pub async fn read_bytes(&self, id: Uuid) -> Result<Option<(StoredFile, Vec<u8>)>, FileError> {
        let Some(meta) = self.repo.get(id).await? else {
            return Ok(None);
        };
        let path = self.disk_path(&meta).ok_or(FileError::MissingOnDisk(id))?;
        match tokio::fs::read(&path).await {
            Ok(bytes) => Ok(Some((meta, bytes))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(FileError::MissingOnDisk(id)),
            Err(e) => Err(e.into()),
        }
    }

    /// Deletes the record and its file. Returns `false` if the id is unknown.
    pub async fn delete(&self, id: Uuid) -> Result<bool, FileError> {
        let Some(meta) = self.repo.delete(id).await? else {
            return Ok(false);
        };
        if let Some(path) = self.disk_path(&meta) {
            match tokio::fs::remove_file(&path).await {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(true)
    }

    /// Absolute path of a stored file; `None` if the stored path is not a plain relative
    /// path (defence in depth against a tampered database).
    fn disk_path(&self, file: &StoredFile) -> Option<PathBuf> {
        let rel = Path::new(&file.rel_path);
        rel.components()
            .all(|c| matches!(c, Component::Normal(_)))
            .then(|| self.root.join(rel))
    }
}

/// Last path segment of a client-supplied name (browsers may send `C:\fakepath\x.pdf`).
fn base_name(filename: &str) -> String {
    let name = filename
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim();
    if name.is_empty() {
        "file".to_owned()
    } else {
        name.to_owned()
    }
}

/// Keeps ASCII letters, digits, `-`, `_` and `.`; every run of other characters becomes a
/// single `_`. Leading dots are dropped and the result is at most 100 characters, keeping
/// the extension when it is short.
pub fn sanitize_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in base_name(name).chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_start_matches('.');
    let out = if out.is_empty() || out.chars().all(|c| c == '_' || c == '.') {
        "file".to_owned()
    } else {
        out.to_owned()
    };
    if out.len() <= MAX_FILENAME_CHARS {
        return out;
    }
    match out.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 10 => {
            let keep = MAX_FILENAME_CHARS - ext.len() - 1;
            format!("{}.{ext}", &stem[..keep.min(stem.len())])
        }
        _ => out[..MAX_FILENAME_CHARS].to_owned(),
    }
}

/// Content type from a file extension, for the common document and image types.
pub fn guess_mime(filename: &str) -> &'static str {
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "csv" => "text/csv",
        "txt" | "log" => "text/plain",
        "json" => "application/json",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        "eml" => "message/rfc822",
        _ => "application/octet-stream",
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::WorkspaceManager;
    use tempfile::TempDir;

    async fn service(dir: &TempDir) -> StoredFileService {
        let pool = caviar_storage::connect_in_memory().await.unwrap();
        StoredFileService::new(dir.path(), pool)
    }

    #[test]
    fn sanitizes_names() {
        assert_eq!(
            sanitize_filename("Fatura Março 2026.pdf"),
            "Fatura_Mar_o_2026.pdf"
        );
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("C:\\fakepath\\bill.pdf"), "bill.pdf");
        assert_eq!(sanitize_filename("..."), "file");
        assert_eq!(sanitize_filename(".hidden"), "hidden");
        assert_eq!(sanitize_filename("a\"b\r\nc"), "a_b_c");
        assert_eq!(sanitize_filename(""), "file");
        let long = format!("{}.pdf", "x".repeat(300));
        let short = sanitize_filename(&long);
        assert_eq!(short.len(), 100);
        assert!(short.ends_with(".pdf"));
    }

    #[tokio::test]
    async fn save_read_delete() {
        let dir = TempDir::new().unwrap();
        let files = service(&dir).await;
        let saved = files
            .save_bytes("Electricity bill.pdf", "", b"%PDF-1.7 synthetic")
            .await
            .unwrap();
        assert_eq!(saved.original_filename, "Electricity bill.pdf");
        assert_eq!(saved.mime_type, "application/pdf");
        assert_eq!(saved.size_bytes, 18);
        assert_eq!(saved.sha256, sha256_hex(b"%PDF-1.7 synthetic"));
        assert!(
            saved
                .rel_path
                .ends_with(&format!("{}_Electricity_bill.pdf", saved.id))
        );
        let on_disk = files.root().join(&saved.rel_path);
        assert_eq!(std::fs::read(&on_disk).unwrap(), b"%PDF-1.7 synthetic");

        let (meta, bytes) = files.read_bytes(saved.id).await.unwrap().unwrap();
        assert_eq!(meta, saved);
        assert_eq!(sha256_hex(&bytes), saved.sha256);
        assert_eq!(files.get_meta(saved.id).await.unwrap(), Some(saved.clone()));

        assert!(files.delete(saved.id).await.unwrap());
        assert!(!on_disk.exists());
        assert!(!files.delete(saved.id).await.unwrap());
        assert!(files.read_bytes(saved.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn copies_from_workspace() {
        let dir = TempDir::new().unwrap();
        let files = service(&dir).await;
        let ws = WorkspaceManager::new(dir.path()).open_job(Uuid::now_v7());
        ws.write_bytes("attachments/receipt.png", b"\x89PNG synthetic")
            .await
            .unwrap();

        let saved = files
            .copy_from_workspace(&ws, "attachments/receipt.png", None)
            .await
            .unwrap();
        assert_eq!(saved.original_filename, "receipt.png");
        assert_eq!(saved.mime_type, "image/png");
        let (_, bytes) = files.read_bytes(saved.id).await.unwrap().unwrap();
        assert_eq!(bytes, b"\x89PNG synthetic");

        assert!(matches!(
            files.copy_from_workspace(&ws, "../escape.png", None).await,
            Err(FileError::Workspace(WorkspaceError::UnsafePath { .. }))
        ));
    }

    #[tokio::test]
    async fn missing_disk_file_is_reported() {
        let dir = TempDir::new().unwrap();
        let files = service(&dir).await;
        let saved = files.save_bytes("a.txt", "text/plain", b"x").await.unwrap();
        std::fs::remove_file(files.root().join(&saved.rel_path)).unwrap();
        assert!(matches!(
            files.read_bytes(saved.id).await,
            Err(FileError::MissingOnDisk(id)) if id == saved.id
        ));
        // Deleting still succeeds.
        assert!(files.delete(saved.id).await.unwrap());
    }
}
