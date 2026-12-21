//! Proton Mail nodes, talking to the Proton Mail Bridge HTTP sidecar:
//! `proton_mail_reader` and `proton_mail_download`.

use std::collections::HashSet;
use std::time::Duration;

use async_trait::async_trait;
use caviar_core::events::EVENT_PROTON_AUTH_ERROR;
use caviar_core::files::sanitize_filename;
use caviar_core::node::{
    EmittedEvent, Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T,
    NodeFieldUnit, NodeOutcome, RetryPolicy,
};
use caviar_storage::dedup::{DedupRepo, PROTON_READER_DEDUP_PREFIX};
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use reqwest::{Method, StatusCode};
use rr_value::RRValue;
use serde::Deserialize;
use serde_json::Value as Json;

use crate::util::{
    decode, from_json, map, opt, opt_bool, opt_i64, opt_nonempty, status_outcome, transport_error,
    try_node,
};

const SIDECAR_TOKEN_HEADER: &str = "x-sidecar-token";
const SEARCH_TIMEOUT: Duration = Duration::from_secs(120);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);
/// Seen emails are remembered for twice the lookback, and at least this long.
const MIN_SEEN_HOURS: i64 = 30 * 24;

struct Sidecar {
    base_url: String,
    token: String,
}

impl Sidecar {
    /// Reads the live sidecar settings.
    async fn from_config(ctx: &NodeContext) -> Result<Self, String> {
        let base_url = ctx
            .config
            .get_string("nodes.proton.sidecar_url")
            .await
            .unwrap_or_default()
            .trim()
            .trim_end_matches('/')
            .to_owned();
        if base_url.is_empty() {
            return Err(
                "the Proton sidecar URL (nodes.proton.sidecar_url) is not configured".into(),
            );
        }
        let token = ctx
            .config
            .get_string("nodes.proton.sidecar_token")
            .await
            .unwrap_or_default();
        Ok(Self { base_url, token })
    }

    fn request(
        &self,
        http: &reqwest::Client,
        method: Method,
        path: &str,
    ) -> reqwest::RequestBuilder {
        let builder = http.request(method, format!("{}{path}", self.base_url));
        if self.token.is_empty() {
            builder
        } else {
            builder.header(SIDECAR_TOKEN_HEADER, &self.token)
        }
    }
}

#[derive(Deserialize)]
struct SidecarError {
    error: String,
}

/// Turns an unsuccessful sidecar response into an outcome. `401` means the bridge is not
/// signed in: a person has to act, so it is not retried and `system.proton.auth_error` is
/// emitted.
async fn sidecar_failure(ctx: &NodeContext, response: reqwest::Response) -> NodeOutcome {
    let status = response.status();
    let detail = match response.json::<SidecarError>().await {
        Ok(body) => body.error,
        Err(_) => String::new(),
    };
    if status == StatusCode::UNAUTHORIZED {
        let reason = format!(
            "Proton Mail Bridge is not authenticated{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            }
        );
        let event = EmittedEvent::new(
            EVENT_PROTON_AUTH_ERROR,
            map([
                ("error", RRValue::from(reason.as_str())),
                ("job_id", RRValue::from(ctx.job_id.to_string())),
                ("workflow_id", RRValue::from(ctx.workflow_id.to_string())),
                ("node_id", RRValue::from(ctx.node_id.as_str())),
            ]),
        );
        return NodeOutcome::fail_with_events(reason, vec![event]);
    }
    status_outcome("Proton sidecar", status, &detail)
}

// ======================================================================= reader

/// Searches a mailbox folder through the sidecar.
pub struct ProtonMailReader {
    http: reqwest::Client,
}

impl ProtonMailReader {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }
}

/// What identifies a message across runs: its `Message-ID`, or its UID within the folder's
/// current UIDVALIDITY.
fn message_dedup_key(message: &Json, uid_validity: Option<i64>) -> Option<String> {
    let id = message.get("message_id").and_then(Json::as_str);
    if let Some(id) = id.map(str::trim).filter(|id| !id.is_empty()) {
        return Some(id.to_owned());
    }
    let uid = message.get("uid").and_then(Json::as_u64)?;
    Some(format!("{}:{uid}", uid_validity.unwrap_or(0)))
}

/// What the seen-emails cache shows about a message.
fn message_dedup_metadata(message: &Json, folder: &str) -> String {
    let text = |field: &str| {
        let value = message.get(field).and_then(Json::as_str)?;
        Some(value.chars().take(200).collect::<String>())
    };
    serde_json::json!({
        "folder": folder,
        "subject": text("subject"),
        "from": text("from"),
        "date": text("date"),
    })
    .to_string()
}

/// Marks `messages` as seen by this workflow and returns those that were not yet, with the
/// number skipped. A message without any identity is always returned.
async fn keep_unseen(
    ctx: &NodeContext,
    messages: Vec<Json>,
    folder: &str,
    uid_validity: Option<i64>,
    lookback_hours: i64,
) -> Result<(Vec<Json>, i64), String> {
    let repo = DedupRepo::new(ctx.services.db.clone());
    let scope = format!("{PROTON_READER_DEDUP_PREFIX}{}", ctx.workflow_id);
    let now = caviar_storage::time::now();
    let expires_at =
        chrono::Duration::try_hours(lookback_hours.saturating_mul(2).max(MIN_SEEN_HOURS))
            .and_then(|ttl| now.checked_add_signed(ttl))
            .ok_or("`lookback_hours` is too large")?;
    let keys: Vec<Option<String>> = messages
        .iter()
        .map(|m| message_dedup_key(m, uid_validity))
        .collect();
    let entries: Vec<(String, String)> = messages
        .iter()
        .zip(&keys)
        .filter_map(|(m, key)| Some((key.clone()?, message_dedup_metadata(m, folder))))
        .collect();

    let storage_error = |e| format!("seen emails cache: {e}");
    repo.prune_expired_in_scope(&scope, now)
        .await
        .map_err(storage_error)?;
    let mut is_new = repo
        .insert_new(&scope, &entries, Some(expires_at), now)
        .await
        .map_err(storage_error)?
        .into_iter();
    let total = messages.len();
    let unseen: Vec<Json> = messages
        .into_iter()
        .zip(keys)
        .filter_map(|(m, key)| (key.is_none() || is_new.next() == Some(true)).then_some(m))
        .collect();
    let skipped = (total - unseen.len()) as i64;
    Ok((unseen, skipped))
}

#[async_trait]
impl Node for ProtonMailReader {
    fn key(&self) -> &'static str {
        "proton_mail_reader"
    }
    fn name(&self) -> &'static str {
        "Proton Mail reader"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Searches recent messages in a Proton Mail folder (via the Bridge sidecar). Each \
         message has uid, message_id, from, subject, date, body_text and attachments. \
         Turn on `skip_seen` to process each email once per workflow."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional("folder", T::String, "Mailbox folder").with_default("INBOX"),
            NodeField::optional("lookback_hours", T::Int, "How far back to search")
                .with_default(24)
                .with_unit(NodeFieldUnit::Hours),
            NodeField::optional("sender_filter", T::String, "Sender contains").with_default(""),
            NodeField::optional("subject_contains", T::String, "Subject contains").with_default(""),
            NodeField::optional(
                "require_pdf",
                T::Bool,
                "Only messages with a PDF attachment",
            )
            .with_default(false),
            NodeField::optional(
                "skip_seen",
                T::Bool,
                "Skip emails already seen by this workflow (remembered for twice the lookback, \
                 at least 30 days)",
            )
            .with_default(false),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            vec![
                NodeField::required("folder", T::String, "Mailbox folder searched"),
                NodeField::optional("uid_validity", T::Int, "IMAP UIDVALIDITY of the folder"),
                NodeField::required("messages", T::Array, "Matching messages"),
                NodeField::required("count", T::Int, "Number of messages"),
                NodeField::required(
                    "skipped_count",
                    T::Int,
                    "Number of already-seen messages skipped",
                ),
            ]
        };
        vec![
            NodeBranch::new("ok", "Found", "At least one message matched").with_output(output()),
            NodeBranch::new(
                "empty",
                "None",
                "No message matched (or all were already seen)",
            )
            .with_output(output()),
        ]
    }
    fn default_retry_policy(&self) -> RetryPolicy {
        RetryPolicy::default_network()
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let sidecar = try_node!(Sidecar::from_config(ctx).await);
        let lookback = try_node!(opt_i64(&input, "lookback_hours")).unwrap_or(24);
        if lookback <= 0 {
            return NodeOutcome::fail("`lookback_hours` must be positive");
        }
        let folder = opt_nonempty(&input, "folder").unwrap_or_else(|| "INBOX".into());
        let skip_seen = try_node!(opt_bool(&input, "skip_seen", false));
        let body = serde_json::json!({
            "folder": folder,
            "lookback_hours": lookback,
            "sender_filter": opt_nonempty(&input, "sender_filter").unwrap_or_default(),
            "subject_contains": opt_nonempty(&input, "subject_contains").unwrap_or_default(),
            "require_pdf": try_node!(opt_bool(&input, "require_pdf", false)),
        });
        let response = match sidecar
            .request(&self.http, Method::POST, "/messages/search")
            .timeout(SEARCH_TIMEOUT)
            .json(&body)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => return NodeOutcome::retry(format!("Proton sidecar {}", transport_error(e))),
        };
        if !response.status().is_success() {
            return sidecar_failure(ctx, response).await;
        }
        let result: serde_json::Value = match response.json().await {
            Ok(v) => v,
            Err(e) => {
                return NodeOutcome::retry(format!(
                    "invalid sidecar response: {}",
                    e.without_url()
                ));
            }
        };
        let messages = match result.get("messages") {
            Some(serde_json::Value::Array(m)) => m.clone(),
            _ => return NodeOutcome::fail("sidecar response has no `messages` array"),
        };
        let (messages, skipped) = if skip_seen && !ctx.bypass_dedup() {
            let uid_validity = result.get("uid_validity").and_then(Json::as_i64);
            try_node!(keep_unseen(ctx, messages, &folder, uid_validity, lookback).await)
        } else {
            (messages, 0)
        };
        let count = messages.len() as i64;
        let branch = if messages.is_empty() { "empty" } else { "ok" };
        NodeOutcome::next(
            branch,
            map([
                ("folder", RRValue::from(folder)),
                (
                    "uid_validity",
                    from_json(result.get("uid_validity").cloned().unwrap_or_default()),
                ),
                ("messages", from_json(serde_json::Value::Array(messages))),
                ("count", RRValue::from(count)),
                ("skipped_count", RRValue::from(skipped)),
            ]),
        )
    }
}

// ======================================================================= download

#[derive(Debug, Deserialize)]
struct AttachmentMeta {
    index: u64,
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    content_type: Option<String>,
}

fn normalized_extensions(input: &RRValue) -> Result<Vec<String>, String> {
    let raw: Vec<String> =
        opt(input, "extensions").map_or(Ok(Vec::new()), |v| decode("extensions", v))?;
    Ok(raw
        .into_iter()
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .map(|e| {
            if e.starts_with('.') {
                e
            } else {
                format!(".{e}")
            }
        })
        .collect())
}

fn extension_allowed(extensions: &[String], filename: &str) -> bool {
    let lower = filename.to_lowercase();
    extensions.is_empty() || extensions.iter().any(|e| lower.ends_with(e))
}

/// `filename` from a `Content-Disposition` header (`filename="a.pdf"` or `filename=a.pdf`).
fn disposition_filename(header: &str) -> Option<String> {
    header.split(';').map(str::trim).find_map(|part| {
        let value = part.strip_prefix("filename=")?;
        let value = value.trim().trim_matches('"').trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

/// `name`, or `name-2.ext`, `name-3.ext`… if already taken in this run.
fn unique_name(taken: &mut HashSet<String>, name: String) -> String {
    if taken.insert(name.to_lowercase()) {
        return name;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_owned(), format!(".{ext}")),
        _ => (name.clone(), String::new()),
    };
    (2..)
        .map(|n| format!("{stem}-{n}{ext}"))
        .find(|candidate| taken.insert(candidate.to_lowercase()))
        .expect("an unused name exists")
}

/// Downloads attachments of one message into the job workspace.
pub struct ProtonMailDownload {
    http: reqwest::Client,
}

impl ProtonMailDownload {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }
}

#[async_trait]
impl Node for ProtonMailDownload {
    fn key(&self) -> &'static str {
        "proton_mail_download"
    }
    fn name(&self) -> &'static str {
        "Proton Mail download"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Saves attachments of a message into the job workspace. Pass `attachments` from a \
         `proton_mail_reader` message to download all of them (optionally filtered by \
         `extensions`), or pick `attachment_indices`."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional("folder", T::String, "Mailbox folder").with_default("INBOX"),
            NodeField::required("uid", T::Int, "Message uid"),
            NodeField::optional(
                "attachment_indices",
                T::Array,
                "Attachment indices to download",
            ),
            NodeField::optional("all", T::Bool, "Download every attachment in `attachments`")
                .with_default(true),
            NodeField::optional(
                "attachments",
                T::Array,
                "Attachment metadata from the reader",
            ),
            NodeField::optional(
                "extensions",
                T::Array,
                "Only these extensions, e.g. [\".pdf\"]",
            ),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Downloaded", "Attachments saved").with_output(vec![
                NodeField::required(
                    "files",
                    T::Array,
                    "[{ filename, rel_path, content_type, size_bytes }]",
                ),
                NodeField::required("count", T::Int, "Number of files saved"),
            ]),
        ]
    }
    fn default_retry_policy(&self) -> RetryPolicy {
        RetryPolicy::default_network()
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let sidecar = try_node!(Sidecar::from_config(ctx).await);
        let folder = opt_nonempty(&input, "folder").unwrap_or_else(|| "INBOX".into());
        let uid = match try_node!(opt_i64(&input, "uid")) {
            Some(uid) if uid >= 0 => uid,
            _ => return NodeOutcome::fail("`uid` is required"),
        };
        let extensions = try_node!(normalized_extensions(&input));
        let all = try_node!(opt_bool(&input, "all", true));
        let metadata: Vec<AttachmentMeta> = try_node!(
            opt(&input, "attachments").map_or(Ok(Vec::new()), |v| decode("attachments", v))
        );

        let wanted: Vec<AttachmentMeta> = match opt(&input, "attachment_indices") {
            Some(indices) => {
                let indices: Vec<u64> = try_node!(decode("attachment_indices", indices));
                indices
                    .into_iter()
                    .map(|index| {
                        metadata
                            .iter()
                            .find(|m| m.index == index)
                            .map(|m| AttachmentMeta {
                                index,
                                filename: m.filename.clone(),
                                content_type: m.content_type.clone(),
                            })
                            .unwrap_or(AttachmentMeta {
                                index,
                                filename: None,
                                content_type: None,
                            })
                    })
                    .collect()
            }
            None if all && opt(&input, "attachments").is_some() => metadata,
            None => {
                return NodeOutcome::fail(
                    "set `attachment_indices`, or pass `attachments` from proton_mail_reader",
                );
            }
        };

        let mut taken = HashSet::new();
        let mut files = Vec::new();
        for meta in wanted {
            if let Some(name) = &meta.filename
                && !extension_allowed(&extensions, name)
            {
                continue;
            }
            let path = format!("/messages/{uid}/attachments/{}", meta.index);
            let response = match sidecar
                .request(&self.http, Method::GET, &path)
                .query(&[("folder", folder.as_str())])
                .timeout(DOWNLOAD_TIMEOUT)
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    return NodeOutcome::retry(format!("Proton sidecar {}", transport_error(e)));
                }
            };
            if !response.status().is_success() {
                return sidecar_failure(ctx, response).await;
            }
            let header = |name| {
                response
                    .headers()
                    .get(name)
                    .and_then(|v: &reqwest::header::HeaderValue| v.to_str().ok())
                    .map(str::to_owned)
            };
            let filename = meta
                .filename
                .clone()
                .or_else(|| {
                    header(CONTENT_DISPOSITION)
                        .as_deref()
                        .and_then(disposition_filename)
                })
                .unwrap_or_else(|| format!("attachment-{}", meta.index));
            if !extension_allowed(&extensions, &filename) {
                continue;
            }
            let content_type = meta
                .content_type
                .clone()
                .or_else(|| header(CONTENT_TYPE))
                .unwrap_or_else(|| "application/octet-stream".into());
            let bytes = match response.bytes().await {
                Ok(b) => b,
                Err(e) => {
                    return NodeOutcome::retry(format!("Proton sidecar {}", transport_error(e)));
                }
            };
            let rel_path = unique_name(&mut taken, sanitize_filename(&filename));
            try_node!(
                ctx.workspace
                    .write_bytes(&rel_path, &bytes)
                    .await
                    .map_err(|e| e.to_string())
            );
            files.push(map([
                ("filename", RRValue::from(filename)),
                ("rel_path", RRValue::from(rel_path)),
                ("content_type", RRValue::from(content_type)),
                ("size_bytes", RRValue::from(bytes.len() as i64)),
            ]));
        }
        let count = files.len() as i64;
        NodeOutcome::next(
            "ok",
            map([
                ("files", RRValue::Array(files)),
                ("count", RRValue::from(count)),
            ]),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_extensions() {
        assert_eq!(
            disposition_filename("attachment; filename=\"bill.pdf\""),
            Some("bill.pdf".into())
        );
        assert_eq!(
            disposition_filename("attachment; filename=a.csv"),
            Some("a.csv".into())
        );
        assert_eq!(disposition_filename("inline"), None);
        let mut taken = HashSet::new();
        assert_eq!(unique_name(&mut taken, "a.pdf".into()), "a.pdf");
        assert_eq!(unique_name(&mut taken, "A.pdf".into()), "A-2.pdf");
        assert_eq!(unique_name(&mut taken, "a.pdf".into()), "a-3.pdf");
        assert_eq!(unique_name(&mut taken, "noext".into()), "noext");
        assert_eq!(unique_name(&mut taken, "noext".into()), "noext-2");
        let exts = vec![".pdf".to_owned()];
        assert!(extension_allowed(&exts, "X.PDF") && !extension_allowed(&exts, "x.png"));
        assert!(extension_allowed(&[], "anything"));
    }
}
