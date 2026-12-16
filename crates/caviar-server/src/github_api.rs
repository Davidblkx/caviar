//! Creates GitHub issues from the app. Screenshots are committed to a branch of their own
//! in the target repository; text attachments are quoted in the issue and its comments.

use std::collections::VecDeque;
use std::time::Duration;

use axum::Json;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::github::*;
use caviar_storage::time;
use serde_json::{Value, json};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead};
use crate::error::{ApiError, ApiJson};
use crate::run_export::{build_run_export, export_filename};

pub const DEFAULT_API_BASE: &str = "https://api.github.com";
const TAG: &str = "github";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

const MAX_BODY_BYTES: usize = 20 << 20;
const MAX_TITLE_CHARS: usize = 256;
const MAX_DESCRIPTION_CHARS: usize = 50_000;
const MAX_ATTACHMENTS: usize = 5;
const MAX_TEXT_BYTES: usize = 512 << 10;
const MAX_IMAGE_BYTES: usize = 5 << 20;

/// GitHub accepts 65,536 characters per issue or comment; stay clear of it.
const MAX_COMMENT_CHARS: usize = 60_000;
/// One attachment is cut to this, leaving room for the markup around it.
const MAX_QUOTED_CHARS: usize = 58_000;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(github_status))
        .routes(routes!(create_github_issue))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

// ----------------------------------------------------------------- settings

/// `owner/repo` from a repository URL or the short form.
pub fn parse_github_repo(raw: &str) -> Option<(String, String)> {
    let raw = raw.trim();
    let path = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .map_or(Some(raw), |rest| rest.strip_prefix("github.com/"))?;
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, repo) = path.split_once('/')?;
    let valid = |s: &str| {
        !matches!(s, "" | "." | "..")
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    (valid(owner) && valid(repo)).then(|| (owner.to_owned(), repo.to_owned()))
}

/// Plain branch names only, as the name becomes part of URLs.
fn is_valid_branch(branch: &str) -> bool {
    !branch.is_empty()
        && branch.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with('.')
                && !part.ends_with(".lock")
                && !part.contains("..")
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        })
}

struct Settings {
    token: String,
    repo: String,
    branch: String,
    labels: Vec<String>,
}

async fn settings(state: &AppState) -> Settings {
    let get = async |key: &str| {
        let path = format!("integrations.github.{key}");
        let value = state.config.get_string(&path).await.unwrap_or_default();
        value.trim().to_owned()
    };
    Settings {
        token: get("token").await,
        repo: get("repo").await,
        branch: get("attachments_branch").await,
        labels: get("default_labels")
            .await
            .split(',')
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect(),
    }
}

/// Whether issues can be reported, and where they go.
#[utoipa::path(get, path = "/integrations/github/status", tag = TAG,
    responses((status = 200, body = GitHubStatusDto)))]
async fn github_status(State(state): State<AppState>, _: RequireRead) -> Json<GitHubStatusDto> {
    let settings = settings(&state).await;
    let repo = parse_github_repo(&settings.repo);
    Json(GitHubStatusDto {
        configured: !settings.token.is_empty() && repo.is_some(),
        repo: repo.map_or(settings.repo, |(owner, name)| format!("{owner}/{name}")),
        attachments_branch: settings.branch,
        default_labels: settings.labels,
    })
}

// ----------------------------------------------------------------- GitHub client

struct GitHub<'a> {
    http: &'a reqwest::Client,
    token: &'a str,
    /// `{api}/repos/{owner}/{repo}`.
    repo_url: String,
}

struct Reply {
    status: StatusCode,
    body: Value,
}

/// What a request was for, to explain a refusal.
#[derive(Clone, Copy)]
enum Purpose {
    Upload,
    Issue,
}

impl GitHub<'_> {
    async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Reply, ApiError> {
        let unavailable = |e: reqwest::Error| {
            let e = e.without_url();
            tracing::warn!("GitHub request failed: {e}");
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                "github_unavailable",
                format!("Could not reach GitHub: {e}"),
            )
        };
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.repo_url))
            .timeout(REQUEST_TIMEOUT)
            .bearer_auth(self.token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", concat!("caviar/", env!("CARGO_PKG_VERSION")));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(unavailable)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(unavailable)?;
        Ok(Reply {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        })
    }

    async fn post(&self, path: &str, body: Value, purpose: Purpose) -> Result<Value, ApiError> {
        let reply = self.send(reqwest::Method::POST, path, Some(body)).await?;
        self.accept(reply, purpose)
    }

    /// The body of a successful reply, or an error the person can act on. GitHub's `4xx`
    /// become `422`, never `401`, so the UI does not mistake them for an expired session.
    fn accept(&self, reply: Reply, purpose: Purpose) -> Result<Value, ApiError> {
        if reply.status.is_success() {
            return Ok(reply.body);
        }
        let detail: String = reply.body["message"]
            .as_str()
            .unwrap_or("no details")
            .replace(self.token, "[REDACTED]")
            .chars()
            .take(300)
            .collect();
        tracing::warn!(status = %reply.status, %detail, "GitHub refused a request");
        let hint = match (reply.status.as_u16(), purpose) {
            (401, _) => "GitHub rejected the access token. Check it in Settings → GitHub.",
            (403 | 404, Purpose::Upload) => {
                "Uploading screenshots needs a token with access to the repository and the \
                 permissions Contents: Read and write and Issues: Read and write."
            }
            (403 | 404 | 410, Purpose::Issue) => {
                "The token needs access to the repository and the permission Issues: Read and \
                 write, and the repository must have issues enabled."
            }
            (400..=499, _) => "GitHub did not accept the request.",
            _ => {
                return Err(ApiError::new(
                    StatusCode::BAD_GATEWAY,
                    "github_unavailable",
                    format!("GitHub answered with HTTP {}: {detail}", reply.status),
                ));
            }
        };
        Err(ApiError::unprocessable(
            "github_rejected",
            format!("{hint} (HTTP {}: {detail})", reply.status.as_u16()),
        ))
    }

    async fn post_for_sha(&self, path: &str, body: Value) -> Result<String, ApiError> {
        let reply = self.post(path, body, Purpose::Upload).await?;
        reply["sha"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(unexpected_reply)
    }

    /// Creates the attachments branch if needed, with no parent so that it shares no
    /// history with the code.
    async fn ensure_branch(&self, branch: &str) -> Result<(), ApiError> {
        let reply = self
            .send(
                reqwest::Method::GET,
                &format!("/git/ref/heads/{branch}"),
                None,
            )
            .await?;
        if reply.status != StatusCode::NOT_FOUND {
            return self.accept(reply, Purpose::Upload).map(|_| ());
        }
        let readme =
            json!({ "content": "Caviar issue attachments branch.\n", "encoding": "utf-8" });
        let blob = self.post_for_sha("/git/blobs", readme).await?;
        let tree = json!({ "tree": [{ "path": "README.md", "mode": "100644", "type": "blob", "sha": blob }] });
        let tree = self.post_for_sha("/git/trees", tree).await?;
        let commit = json!({
            "message": "Initialize Caviar issue attachments branch", "tree": tree, "parents": [],
        });
        let commit = self.post_for_sha("/git/commits", commit).await?;
        let new_ref = json!({ "ref": format!("refs/heads/{branch}"), "sha": commit });
        let reply = self
            .send(reqwest::Method::POST, "/git/refs", Some(new_ref))
            .await?;
        // Another report may have created it in the meantime.
        let exists = reply.status == StatusCode::UNPROCESSABLE_ENTITY
            && reply.body["message"]
                .as_str()
                .is_some_and(|m| m.contains("already exists"));
        if exists {
            return Ok(());
        }
        self.accept(reply, Purpose::Upload).map(|_| ())
    }

    async fn upload(&self, branch: &str, path: &str, bytes: &[u8]) -> Result<(), ApiError> {
        let body = json!({
            "message": "Attach screenshot for issue report",
            "content": STANDARD.encode(bytes),
            "branch": branch,
        });
        let reply = self
            .send(
                reqwest::Method::PUT,
                &format!("/contents/{path}"),
                Some(body),
            )
            .await?;
        self.accept(reply, Purpose::Upload).map(|_| ())
    }
}

fn unexpected_reply() -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        "github_unavailable",
        "GitHub sent an unexpected reply",
    )
}

// ----------------------------------------------------------------- report

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::unprocessable("invalid_report", message)
}

struct Image {
    filename: String,
    bytes: Vec<u8>,
}

/// Checks the request and decodes its images, before anything is sent to GitHub.
fn checked_images(req: &CreateGitHubIssueRequest) -> Result<Vec<Image>, ApiError> {
    let title = req.title.trim();
    if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
        return Err(invalid(format!(
            "The title is required and may have up to {MAX_TITLE_CHARS} characters"
        )));
    }
    if req.description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(invalid(format!(
            "The description may have up to {MAX_DESCRIPTION_CHARS} characters"
        )));
    }
    if req.text_attachments.len() > MAX_ATTACHMENTS || req.image_attachments.len() > MAX_ATTACHMENTS
    {
        return Err(invalid(format!(
            "Attach up to {MAX_ATTACHMENTS} text files and {MAX_ATTACHMENTS} images"
        )));
    }
    if let Some(a) = req
        .text_attachments
        .iter()
        .find(|a| a.content.len() > MAX_TEXT_BYTES)
    {
        return Err(invalid(format!("`{}` is larger than 512 KB", a.filename)));
    }
    req.image_attachments
        .iter()
        .map(|a| {
            let extensions: &[&str] = match a.content_type.as_str() {
                "image/png" => &["png"],
                "image/jpeg" => &["jpg", "jpeg"],
                "image/webp" => &["webp"],
                "image/gif" => &["gif"],
                _ => {
                    return Err(invalid(format!(
                        "`{}` is not a PNG, JPEG, WebP or GIF image",
                        a.filename
                    )));
                }
            };
            let encoded: String = a.data_base64.split_whitespace().collect();
            let bytes = STANDARD
                .decode(encoded)
                .map_err(|_| invalid(format!("`{}` is not valid base64", a.filename)))?;
            if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
                return Err(invalid(format!(
                    "`{}` must be an image of up to 5 MB",
                    a.filename
                )));
            }
            Ok(Image {
                filename: image_filename(&a.filename, extensions),
                bytes,
            })
        })
        .collect()
}

/// A name that is safe in a URL and in Markdown, with one of the type's extensions.
fn image_filename(raw: &str, extensions: &[&str]) -> String {
    let safe: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let safe = safe.trim_matches(['.', '-']);
    let (stem, extension) = match safe.rsplit_once('.') {
        Some((stem, ext)) if extensions.contains(&ext.to_ascii_lowercase().as_str()) => (stem, ext),
        _ => (safe, extensions[0]),
    };
    let stem: String = stem.chars().take(80).collect();
    let stem = if stem.is_empty() { "screenshot" } else { &stem };
    format!("{stem}.{extension}")
}

/// A collapsed code block with the attachment, and whether it was cut because it is too
/// long for one comment.
fn quoted_attachment(attachment: &GitHubTextAttachment) -> (String, bool) {
    let name: String = attachment
        .filename
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect();
    let lang = if name.to_ascii_lowercase().ends_with(".json") {
        "json"
    } else {
        "text"
    };
    let name = name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mut content = attachment.content.trim_end().to_owned();
    let cut = content.char_indices().nth(MAX_QUOTED_CHARS).map(|(i, _)| i);
    if let Some(cut) = cut {
        content.truncate(cut);
        content.push_str("\n... (truncated)");
    }
    // The fence must be longer than any run of backticks inside.
    let longest = content
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest.max(2) + 1);
    let block = format!(
        "<details>\n<summary>{name}</summary>\n\n{fence}{lang}\n{content}\n{fence}\n\n</details>"
    );
    (block, cut.is_some())
}

fn context_section(context: &GitHubReportContext) -> String {
    let mut out = format!(
        "### Context\n\n- **Caviar version**: `{}`",
        crate::CRATE_VERSION
    );
    for (label, value) in [
        ("Screen", &context.screen),
        ("Viewport", &context.viewport),
        ("Browser", &context.user_agent),
    ] {
        // One line of inline code, so that nothing in it is read as Markdown.
        let value: String = value
            .as_deref()
            .unwrap_or_default()
            .replace('`', "'")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(500)
            .collect();
        if !value.is_empty() {
            out.push_str(&format!("\n- **{label}**: `{value}`"));
        }
    }
    out
}

/// Adds the attachments after `body`. Those that do not fit, and any so large that it had
/// to be cut, go into comments.
fn split_attachments(
    mut body: String,
    attachments: &[GitHubTextAttachment],
) -> (String, Vec<String>) {
    let len = |s: &str| s.chars().count();
    let heading = "\n\n### Attachments";
    let mut used = len(&body) + len(heading);
    let mut inline = String::new();
    let mut rest = VecDeque::new();
    for (block, was_cut) in attachments.iter().map(quoted_attachment) {
        if !was_cut && used + len(&block) + 2 <= MAX_COMMENT_CHARS {
            used += len(&block) + 2;
            inline.push_str("\n\n");
            inline.push_str(&block);
        } else {
            rest.push_back(block);
        }
    }
    if !inline.is_empty() {
        body.push_str(heading);
        body.push_str(&inline);
    }
    let mut comments = Vec::new();
    while let Some(mut comment) = rest.pop_front() {
        while let Some(next) =
            rest.pop_front_if(|next| len(&comment) + len(next) + 2 <= MAX_COMMENT_CHARS)
        {
            comment.push_str("\n\n");
            comment.push_str(&next);
        }
        comments.push(comment);
    }
    if !comments.is_empty() {
        body.push_str("\n\n*More attachments in the comments.*");
    }
    (body, comments)
}

/// Creates an issue in the configured repository.
#[utoipa::path(post, path = "/integrations/github/issues", tag = TAG,
    request_body = CreateGitHubIssueRequest,
    responses(
        (status = 201, body = CreateGitHubIssueResponse),
        (status = 404, description = "`attach_job_id` does not exist", body = ApiErrorResponse),
        (status = 422, description = "Invalid report, missing settings, or refused by GitHub", body = ApiErrorResponse),
        (status = 502, description = "GitHub is unavailable", body = ApiErrorResponse),
    ))]
async fn create_github_issue(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(mut req): ApiJson<CreateGitHubIssueRequest>,
) -> Result<(StatusCode, Json<CreateGitHubIssueResponse>), ApiError> {
    let images = checked_images(&req)?;
    let settings = settings(&state).await;
    let (owner, repo) = match parse_github_repo(&settings.repo) {
        Some(repo) if !settings.token.is_empty() => repo,
        _ => {
            return Err(ApiError::unprocessable(
                "github_not_configured",
                "Set an access token and a valid repository in Settings → GitHub first",
            ));
        }
    };
    if !images.is_empty() && !is_valid_branch(&settings.branch) {
        return Err(ApiError::unprocessable(
            "github_not_configured",
            "The attachments branch in Settings → GitHub is not a valid branch name",
        ));
    }
    if let Some(id) = req.attach_job_id {
        let export = build_run_export(&state, id).await?;
        req.text_attachments.push(GitHubTextAttachment {
            filename: export_filename(&export.job),
            content: serde_json::to_string_pretty(&export).map_err(ApiError::internal)?,
        });
    }

    let github = GitHub {
        http: &state.http,
        token: &settings.token,
        repo_url: format!("{}/repos/{owner}/{repo}", state.github_api_base),
    };

    let mut screenshots = String::new();
    if !images.is_empty() {
        let branch = &settings.branch;
        github.ensure_branch(branch).await?;
        let day = time::now().format("%Y-%m-%d");
        for image in &images {
            // The start of a v7 id is the time: its end is what tells images apart.
            let id = Uuid::now_v7().simple().to_string();
            let path = format!("issues/{day}/{}-{}", &id[id.len() - 8..], image.filename);
            github.upload(branch, &path, &image.bytes).await?;
            // `?raw=true` on the normal page URL also works in private repositories.
            screenshots.push_str(&format!(
                "\n\n![{}](https://github.com/{owner}/{repo}/blob/{branch}/{path}?raw=true)",
                image.filename
            ));
        }
    }

    let description = match req.description.trim() {
        "" => "*(No description provided)*",
        text => text,
    };
    let mut body = format!("{description}\n\n{}", context_section(&req.context));
    if !screenshots.is_empty() {
        body.push_str("\n\n### Screenshots");
        body.push_str(&screenshots);
    }
    let (body, comments) = split_attachments(body, &req.text_attachments);

    let mut labels = settings.labels;
    match req.kind {
        GitHubIssueKind::None => {}
        GitHubIssueKind::Bug => labels.push("bug".into()),
        GitHubIssueKind::Enhancement => labels.push("enhancement".into()),
    }
    let mut unique: Vec<String> = Vec::new();
    for label in labels {
        if !unique.iter().any(|l| l.eq_ignore_ascii_case(&label)) {
            unique.push(label);
        }
    }

    let issue = json!({ "title": req.title.trim(), "body": body, "labels": unique });
    let issue = github.post("/issues", issue, Purpose::Issue).await?;
    let (Some(number), Some(html_url)) = (issue["number"].as_u64(), issue["html_url"].as_str())
    else {
        return Err(unexpected_reply());
    };
    tracing::info!(number, "GitHub issue created");

    // The issue exists now: failing here would invite a retry and a duplicate.
    let mut posted = 0;
    let mut warning = None;
    for comment in &comments {
        let path = format!("/issues/{number}/comments");
        match github
            .post(&path, json!({ "body": comment }), Purpose::Issue)
            .await
        {
            Ok(_) => posted += 1,
            Err(e) => {
                warning = Some(format!(
                    "The issue was created, but {} of its {} attachment comments could not be posted. {}",
                    comments.len() - posted,
                    comments.len(),
                    e.message
                ));
                break;
            }
        }
    }
    Ok((
        StatusCode::CREATED,
        Json(CreateGitHubIssueResponse {
            number,
            html_url: html_url.to_owned(),
            uploaded_images: images.len(),
            overflow_comments: posted,
            warning,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repositories_are_parsed() {
        for ok in [
            "https://github.com/Davidblkx/caviar",
            "http://github.com/Davidblkx/caviar",
            "https://github.com/Davidblkx/caviar.git",
            " https://github.com/Davidblkx/caviar/ ",
            "Davidblkx/caviar",
        ] {
            assert_eq!(
                parse_github_repo(ok),
                Some(("Davidblkx".into(), "caviar".into())),
                "{ok}"
            );
        }
        for bad in [
            "",
            "caviar",
            "a/b/c",
            "a/",
            "/b",
            "../b",
            "a/..",
            "a b/c",
            "https://gitlab.com/a/b",
            "https://github.com/a",
            "https://github.com/a/b/issues",
        ] {
            assert_eq!(parse_github_repo(bad), None, "{bad}");
        }
    }

    #[test]
    fn branches_are_checked() {
        assert!(is_valid_branch("caviar-attachments"));
        assert!(is_valid_branch("bot/files_1.0"));
        for bad in [
            "", "/a", "a/", "a//b", "../a", "a..b", "a b", "a?b", "a.lock",
        ] {
            assert!(!is_valid_branch(bad), "{bad}");
        }
    }

    #[test]
    fn image_names_are_safe() {
        let png: &[&str] = &["png"];
        assert_eq!(image_filename("Shot 1 (é).PNG", png), "Shot-1----.PNG");
        assert_eq!(image_filename("../../x", png), "x.png");
        assert_eq!(image_filename("page.html", png), "page.html.png");
        assert_eq!(image_filename("", png), "screenshot.png");
        assert_eq!(image_filename("a.jpeg", &["jpg", "jpeg"]), "a.jpeg");
    }

    fn text(filename: &str, content: impl Into<String>) -> GitHubTextAttachment {
        GitHubTextAttachment {
            filename: filename.into(),
            content: content.into(),
        }
    }

    #[test]
    fn attachments_are_quoted() {
        let (block, was_cut) = quoted_attachment(&text("<a>.JSON", "x ```` y"));
        assert_eq!(
            block,
            "<details>\n<summary>&lt;a&gt;.JSON</summary>\n\n`````json\nx ```` y\n`````\n\n</details>"
        );
        assert!(!was_cut);
        let (long, was_cut) = quoted_attachment(&text("log.txt", "é".repeat(100_000)));
        assert!(was_cut && long.contains("\n... (truncated)\n```\n"));
        assert!(long.chars().count() < MAX_COMMENT_CHARS);
    }

    #[test]
    fn large_attachments_move_to_comments() {
        let files = [
            text("a.txt", "a".repeat(30_000)),
            text("b.txt", "b".repeat(40_000)),
            text("c.txt", "c".repeat(10_000)),
            text("d.txt", "d".repeat(15_000)),
            text("e.txt", "e".repeat(50_000)),
        ];
        let (body, comments) = split_attachments("intro".into(), &files);
        // a, c and d fit in the issue; b and e need a comment each.
        assert!(body.contains("a.txt") && body.contains("c.txt") && body.contains("d.txt"));
        assert_eq!(comments.len(), 2);
        assert!(comments[0].contains("b.txt") && comments[1].contains("e.txt"));
        for part in comments.iter().chain([&body]) {
            assert!(part.chars().count() <= MAX_COMMENT_CHARS + 100);
        }
        let (body, comments) = split_attachments("intro".into(), &[]);
        assert_eq!((body.as_str(), comments.len()), ("intro", 0));
    }
}
