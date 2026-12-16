# Task 07: GitHub Issue Reporting Backend (Config, Orphan-Branch Screenshots & Issue Creation)

## Dependencies
- Task 06 (`build_run_export` helper in `crates/caviar-server/src/jobs_api.rs` for optional 1-click attaching of a redacted workflow run).

## Goal
Add backend configuration and REST endpoints so Caviar can create GitHub issues directly from the app using a configured Personal Access Token (PAT):
1. New `"GitHub"` section in `ConfigStore` (`integrations.github.token` secret, `integrations.github.repo`, `integrations.github.attachments_branch`, `integrations.github.default_labels`).
2. `GET /api/v1/integrations/github/status` — reports whether GitHub reporting is configured (never exposes the PAT).
3. `POST /api/v1/integrations/github/issues` — creates a GitHub issue with:
   - Auto-formatted environment context (current screen/route, Caviar version, browser/viewport).
   - Optional label from `kind` (`bug` / `enhancement`) merged with configured `default_labels`.
   - Text/JSON attachments (plus optional `attach_job_id` which builds and embeds the redacted `RunExportDto` from Task 06!) formatted as collapsible `<details>` code blocks, automatically spilling over into follow-up issue comments if the body would exceed GitHub's 65,536-char limit.
   - Image/screenshot attachments (`.png`, `.jpg`, `.jpeg`, `.webp`, `.gif`) committed to a dedicated orphan branch (default `caviar-attachments`) in the target repo via the GitHub Contents / Git Data API and embedded in the issue Markdown!

---

## Part 1: Configuration Schema (`crates/caviar-core/src/config.rs`)

Add a `"GitHub"` section to `default_config_schema()` in `crates/caviar-core/src/config.rs`:

1. `integrations.github.token` (secret, `T::String`, default `""`)
   - Label: `"Personal access token"`
   - Description: `"Fine-grained GitHub PAT with Issues (Read & write) permission. Add Contents (Read & write) to upload screenshots."`
2. `integrations.github.repo` (`T::String`, default `"https://github.com/Davidblkx/caviar"`)
   - Label: `"Repository"`
   - Description: `"Target GitHub repository URL or owner/repo (default: https://github.com/Davidblkx/caviar)."`
3. `integrations.github.attachments_branch` (`T::String`, default `"caviar-attachments"`)
   - Label: `"Attachments branch"`
   - Description: `"Dedicated orphan branch where uploaded screenshots are stored (kept separate from main)."`
4. `integrations.github.default_labels` (`T::String`, default `""`)
   - Label: `"Default labels"`
   - Description: `"Optional comma-separated labels applied to every created issue (e.g. triage, from-app)."`

Note: Because `SettingsPage.tsx` groups config fields dynamically by `section`, adding `"GitHub"` here automatically creates the **Settings → GitHub** (`/settings?tab=github`) tab with `**HIDDEN**` secret redaction and hot-reload!

Check if any existing test in `crates/caviar-core/src/config.rs` or `crates/caviar-server/tests/auth_config_proton.rs` asserts exact schema length/sections and update if needed.

---

## Part 2: Protocol DTOs (`crates/caviar-protocol/src/github.rs` + `lib.rs`)

Create `crates/caviar-protocol/src/github.rs` (and export `pub mod github;` from `crates/caviar-protocol/src/lib.rs`):

```rust
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Configuration status of the GitHub issue reporter (`GET /api/v1/integrations/github/status`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GitHubStatusDto {
    pub configured: bool,
    pub repo: String,
    pub attachments_branch: String,
    pub default_labels: Vec<String>,
}

/// Optional issue kind chosen in the Report modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitHubIssueKind {
    None,
    Bug,
    Enhancement,
}

/// A text or JSON attachment sent with the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GitHubTextAttachment {
    pub filename: String,
    pub content: String,
}

/// An image/screenshot attachment sent as raw base64 (without the `data:...;base64,` prefix).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GitHubImageAttachment {
    pub filename: String,
    /// MIME type: `image/png`, `image/jpeg`, `image/webp`, or `image/gif`.
    pub content_type: String,
    /// Standard base64-encoded image bytes.
    pub data_base64: String,
}

/// Client-side environment metadata pre-filled by the Report modal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GitHubReportContext {
    #[serde(default)]
    pub screen: Option<String>,
    #[serde(default)]
    pub viewport: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
}

/// Request body for `POST /api/v1/integrations/github/issues`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateGitHubIssueRequest {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_kind")]
    pub kind: GitHubIssueKind,
    #[serde(default)]
    pub context: GitHubReportContext,
    #[serde(default)]
    pub text_attachments: Vec<GitHubTextAttachment>,
    #[serde(default)]
    pub image_attachments: Vec<GitHubImageAttachment>,
    /// Optional job/history ID whose redacted run JSON should be attached server-side.
    #[serde(default)]
    pub attach_job_id: Option<Uuid>,
}

fn default_kind() -> GitHubIssueKind {
    GitHubIssueKind::None
}

/// Response returned after successfully creating a GitHub issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateGitHubIssueResponse {
    pub number: u64,
    pub html_url: String,
    pub uploaded_images: usize,
    pub overflow_comments: usize,
}
```

---

## Part 3: Server Endpoints (`crates/caviar-server/src/github_api.rs`)

Create `crates/caviar-server/src/github_api.rs` and wire it in `crates/caviar-server/src/lib.rs` (`pub mod github_api;`) and `crates/caviar-server/src/openapi.rs` (tag `"github"`, `.merge(github_api::routes())`).

### Configurable GitHub API Base URL for Testing
Add an optional `github_api_base: String` field on `AppState` (default `"https://api.github.com"`) or a helper so `wiremock` integration tests can override the GitHub API base URL cleanly without mutating env vars (`unsafe_code = "forbid"`).

### Validation & Limits
- Apply `DefaultBodyLimit::max(20 * 1024 * 1024)` (20 MB) on the GitHub router so multiple base64 screenshots fit comfortably.
- Validate `req.title.trim()` is non-empty (≤ 256 chars), else `422`.
- Validate `integrations.github.token` is non-empty and parse `integrations.github.repo` with a helper `parse_github_repo(raw: &str) -> Option<(String, String)>`:
  - Trim whitespace, strip optional `https://github.com/` or `http://github.com/` prefix, strip trailing `/` and `.git` suffix.
  - Require exactly two non-empty `[A-Za-z0-9._-]+` segments (`owner/repo`).
  - If token is empty or repo cannot be parsed, return `400` / `422` (`github_not_configured`).
  - In `GET /api/v1/integrations/github/status`, return the normalized `"owner/repo"` (or the raw trimmed value if invalid) and `configured: !token.is_empty() && parse_github_repo(&repo).is_some()`.
- Bounds:
  - At most 5 `text_attachments`, each ≤ 512 KB.
  - At most 5 `image_attachments`, each decoded size ≤ 5 MB, allowed `content_type` in `["image/png", "image/jpeg", "image/webp", "image/gif"]`.
  - Validate base64 decoding (use `base64` crate—check if already in workspace dependencies; if not, check `Cargo.toml` / add `base64` only if needed, or inspect existing base64 crates in `Cargo.lock`).

### Common GitHub HTTP Headers
Every request to GitHub API must include:
- `Authorization: Bearer {token}`
- `Accept: application/vnd.github+json`
- `X-GitHub-Api-Version: 2022-11-28`
- `User-Agent: caviar/{CRATE_VERSION}` (GitHub rejects requests without `User-Agent`!)

### Orphan Branch Creation & Image Upload (only when `!req.image_attachments.is_empty()`)
1. Sanitize `branch` name (default `"caviar-attachments"`, trim; reject empty).
2. Ensure `{branch}` exists:
   - `GET {base}/repos/{owner}/{repo}/git/ref/heads/{branch}`
   - If `200 OK`: branch already exists.
   - If `404 Not Found`: create an orphan branch via Git Data API (so `main` history is untouched!):
     1. `POST {base}/repos/{owner}/{repo}/git/blobs` with `{ "content": "Caviar issue attachments branch.\n", "encoding": "utf-8" }` → `blob_sha`.
     2. `POST {base}/repos/{owner}/{repo}/git/trees` with `{ "tree": [{ "path": "README.md", "mode": "100644", "type": "blob", "sha": blob_sha }] }` → `tree_sha`.
     3. `POST {base}/repos/{owner}/{repo}/git/commits` with `{ "message": "Initialize Caviar issue attachments branch", "tree": tree_sha, "parents": [] }` → `commit_sha`.
     4. `POST {base}/repos/{owner}/{repo}/git/refs` with `{ "ref": "refs/heads/{branch}", "sha": commit_sha }`.
   - If `401` / `403`: return clear error explaining that uploading screenshots requires a GitHub PAT with **Contents: Read and write** permission (and **Issues: Read and write**).
3. For each image attachment:
   - Build path: `issues/{YYYY-MM-DD}/{short_uuid}-{sanitized_filename}` (sanitize filename to `[A-Za-z0-9._-]`, ensuring valid extension from `content_type` if missing).
   - `PUT {base}/repos/{owner}/{repo}/contents/{path}` with:
     ```json
     {
       "message": "Attach screenshot for issue report",
       "content": "<base64 without newlines>",
       "branch": "<branch>"
     }
     ```
   - Build Markdown image link:
     `![{filename}](https://github.com/{owner}/{repo}/blob/{branch}/{path}?raw=true)`
     *(Note: `?raw=true` on the `github.com/.../blob/...` URL renders images inside GitHub issues for BOTH public and private repos!)*

### Optional Attached Run JSON (`attach_job_id`)
- If `req.attach_job_id` is `Some(job_id)`:
  - Call `crate::jobs_api::build_run_export(&state, job_id).await?`.
  - Pretty-print JSON (`serde_json::to_string_pretty(&export)`) and append as a `GitHubTextAttachment` named `caviar-run-{slug}-{short_id}.json`.

### Issue Body Composition & Overflow Comment Splitting
Build the main Markdown sections:
1. User's `description` (trimmed; if empty, `"*(No description provided)*"`).
2. `### Context` bullet list:
   - `Caviar version`: `CRATE_VERSION`
   - `Screen`: `req.context.screen` (if present)
   - `Viewport`: `req.context.viewport` (if present)
   - `Browser`: `req.context.user_agent` (if present)
3. `### Screenshots` (if any images were uploaded): the `![...](...)` links.
4. `### Attachments` (for each text attachment):
   Format each as:
   ````markdown
   <details>
   <summary>{escaped_filename}</summary>

   ```{lang}
   {content}
   ```

   </details>
   ````
   (Use a fence longer than any backtick run inside `content`, e.g., ```` ```` ```` if content contains ```` ``` ````, and pick `lang` = `json` for `.json`, else empty/`text`.)
5. **Size management (GitHub limit = 65,536 chars)**:
   - Keep a safe threshold of `60_000` chars per body/comment.
   - Include as many text attachment blocks in the issue body as fit under `60_000` chars.
   - Any remaining text attachments (or a single huge attachment truncated safely at 58,000 chars with a `... (truncated)` note) are queued for follow-up comments (`POST {base}/repos/{owner}/{repo}/issues/{number}/comments`) right after the issue is created.
6. **Labels**:
   - Combine configured `default_labels` (split on `,`, trimmed, non-empty) + `"bug"` if `kind == Bug` or `"enhancement"` if `kind == Enhancement`, deduplicated.
   - Note: If GitHub rejects labels or permissions, handle cleanly; standard `Issues: Read and write` allows setting labels (creating missing labels if needed on repos you own).
7. **Create Issue**:
   - `POST {base}/repos/{owner}/{repo}/issues` with `{ title, body, labels }`.
   - Map GitHub error responses (`401`, `403`, `404`, `422`) into clear `ApiError` messages (never echoing the PAT!).
   - Post any overflow comments, returning `CreateGitHubIssueResponse { number, html_url, uploaded_images, overflow_comments }`.

### Auth Scope
- `GET /integrations/github/status` → `RequireRead`
- `POST /integrations/github/issues` → `RequireFull`

---

## Part 4: OpenAPI Regen

```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api
```
Export `GitHubStatus`, `GitHubIssueKind`, `CreateGitHubIssueRequest`, `CreateGitHubIssueResponse` aliases in `web/src/api/types.ts`.

---

## Tests to Write

In `crates/caviar-server/tests/github_api_test.rs` using `wiremock::MockServer`:
1. **`GET /api/v1/integrations/github/status` & `parse_github_repo`**: returns `configured: false` before setting `integrations.github.token` (with default repo `https://github.com/Davidblkx/caviar`), `configured: true` with normalized `repo: "Davidblkx/caviar"`, `attachments_branch`, `default_labels` after configuring the token (and never leaks the token). Also unit-test `parse_github_repo` with `"https://github.com/Davidblkx/caviar"`, `"https://github.com/Davidblkx/caviar.git"`, `"https://github.com/Davidblkx/caviar/"`, `"Davidblkx/caviar"`, and invalid inputs.
2. **Create plain issue with text attachment & context**: verifies `POST /repos/owner/repo/issues` receives title, merged labels (`["triage", "bug"]`), context metadata, and `<details>` attachment block, and returns `{ number, html_url }`.
3. **Screenshot upload with orphan branch auto-creation**: mocks `GET /git/ref/heads/caviar-attachments` returning 404, verifies blob → tree → commit (`parents: []`) → ref creation, then `PUT /contents/issues/...`, and verifies the issue body embeds the `?raw=true` image link.
4. **Overflow text attachment**: verifies a >60 KB text attachment is posted as a follow-up comment (`POST /issues/{n}/comments`) and `overflow_comments == 1`.
5. **Attach current job run (`attach_job_id`)**: creates a real job in SQLite, passes its UUID as `attach_job_id`, and verifies the redacted run JSON is embedded in the created issue.
6. **Missing PAT / invalid repo / GitHub 403 error**: returns clean 4xx/502 error messages without leaking the PAT.

---

## Files to Touch
- `crates/caviar-core/src/config.rs`
- `crates/caviar-protocol/src/github.rs` (new)
- `crates/caviar-protocol/src/lib.rs`
- `crates/caviar-server/src/github_api.rs` (new)
- `crates/caviar-server/src/lib.rs`
- `crates/caviar-server/src/openapi.rs`
- `crates/caviar-server/Cargo.toml` (only if `base64` needs to be added)
- `crates/caviar-server/tests/github_api_test.rs` (new)
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)
- `web/src/api/types.ts`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api && npm run typecheck && npm run lint && npm run build
```
