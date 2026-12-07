# M1.3 — Safe `WorkspaceManager` & Stored Files Service

## Goal
Implement path-traversal-safe per-job workspaces (`CAVIAR_DATA_FOLDER/workspace/<job_id>/`) and persistent file management (`stored_files` table + `CAVIAR_DATA_FOLDER/files/`) with `/api/v1/files` CRUD endpoints.

## Prerequisites
- M1.2

## Files to Create / Modify
- **Modify**: `crates/caviar-protocol/src/lib.rs`, `crates/caviar-storage/src/lib.rs`, `crates/caviar-core/src/lib.rs`, `crates/caviar-server/src/lib.rs`
- **Create**:
  - `crates/caviar-protocol/src/files.rs`
  - `crates/caviar-storage/src/files.rs`
  - `crates/caviar-core/src/workspace.rs`
  - `crates/caviar-core/src/files.rs`
  - `crates/caviar-server/src/files_api.rs`
  - `crates/caviar-server/tests/files_api_test.rs`

## Detailed Specification

1. **`WorkspaceManager` & `WorkspaceHandle` (`crates/caviar-core/src/workspace.rs`)**:
   - Root: `<CAVIAR_DATA_FOLDER>/workspace/`.
   - `WorkspaceManager::open_job(&self, job_id: Uuid) -> Result<WorkspaceHandle, WorkspaceError>` (creates `<root>/<job_id>/` lazily on first write or explicitly).
   - `WorkspaceHandle`:
     - `pub fn resolve_safe(&self, rel_path: &str) -> Result<PathBuf, WorkspaceError>`:
       - Rejects empty paths, leading `/`, Windows drive prefixes, `..` components, null bytes.
       - Verifies canonicalized parent stays strictly inside the job's workspace directory (no symlink escapes).
     - `pub async fn write_bytes(&self, rel_path: &str, data: &[u8]) -> Result<PathBuf, WorkspaceError>`:
       - Atomic write (`<file>.tmp.<uuid>` → `rename`). Creates nested subdirs if needed.
     - `pub async fn write_json<T: Serialize>(&self, rel_path: &str, value: &T) -> Result<PathBuf, WorkspaceError>`
     - `pub async fn read_bytes(&self, rel_path: &str) -> Result<Vec<u8>, WorkspaceError>`
     - `pub async fn read_to_string(&self, rel_path: &str) -> Result<String, WorkspaceError>`
     - `pub async fn list_files(&self) -> Result<Vec<WorkspaceFileMeta>, WorkspaceError>` (`name`, `rel_path`, `size_bytes`, `modified_at`).
     - `pub async fn delete_workspace(&self) -> Result<(), WorkspaceError>` (idempotent `remove_dir_all`).
   - `WorkspaceManager::cleanup_expired(&self, keep_hours: u64, active_job_ids: &HashSet<Uuid>)`: removes workspace dirs older than `keep_hours` that are not in `active_job_ids`.

2. **`StoredFileService` (`crates/caviar-core/src/files.rs` + `crates/caviar-storage/src/files.rs`)**:
   - Stores persistent files under `<CAVIAR_DATA_FOLDER>/files/YYYY/MM/<uuid>_<sanitized_filename>`.
   - Sanitizes filename (keeps alphanumeric, `-`, `_`, `.`; collapses unsafe chars to `_`, truncates to 100 chars).
   - Computes SHA-256 hex digest and `size_bytes`.
   - Methods:
     - `save_bytes(&self, filename: &str, mime_type: &str, bytes: &[u8]) -> Result<StoredFile, FileError>` (atomic write + insert `stored_files` row; removes file on DB error).
     - `copy_from_workspace(&self, workspace: &WorkspaceHandle, rel_path: &str, mime_type: Option<&str>) -> Result<StoredFile, FileError>` (used by the `Backup` node!).
     - `get_meta(&self, id: Uuid) -> Result<Option<StoredFile>, FileError>`
     - `read_bytes(&self, id: Uuid) -> Result<Option<(StoredFile, Vec<u8>)>, FileError>`
     - `delete(&self, id: Uuid) -> Result<bool, FileError>` (deletes DB row + removes file from disk idempotently).

3. **REST Endpoints (`crates/caviar-server/src/files_api.rs`)**:
   - `POST /api/v1/files` (`RequireFull`, multipart upload) → saves file(s) and returns `StoredFileDto` (with `201 Created`).
   - `GET /api/v1/files/{id}` (`RequireRead`) → streams bytes with `Content-Type` and safe `Content-Disposition: inline; filename="..."` (sanitized header value, `X-Content-Type-Options: nosniff`).
   - `DELETE /api/v1/files/{id}` (`RequireFull`) → deletes file (`204 No Content` or `404`).

## Edge Cases & Gotchas
- Set a sensible upload body limit on multipart file upload routes (e.g., 25 MB via `DefaultBodyLimit::max(25 * 1024 * 1024)`).
- Always strip `\r` / `\n` / `"` from `Content-Disposition` filename to prevent header injection.

## Tests Required
- `WorkspaceHandle` unit tests: atomic write/read/list/delete, rejects `../etc/passwd`, `/abs/path`, `a/../../b`.
- `StoredFileService` unit tests: save, SHA-256 verification, `copy_from_workspace`, delete removes disk file.
- `files_api_test.rs`: multipart upload → `GET /api/v1/files/{id}` returns exact bytes & headers → `DELETE` returns `204` → subsequent `GET` returns `404`.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M1.3** in `work/index.md`.
