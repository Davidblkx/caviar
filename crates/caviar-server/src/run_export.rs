//! `GET /api/v1/jobs/{id}/export`: one workflow run as a self-contained JSON file for bug
//! reports, with credentials removed.

use std::sync::LazyLock;

use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::jobs::{RunExportDto, RunExportMetaDto};
use caviar_storage::jobs::{HistoryRecord, JobRecord};
use caviar_storage::time;
use regex::{Captures, Regex};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::AppState;
use crate::auth::RequireRead;
use crate::error::{ApiError, parse_id};
use crate::jobs_api::{TAG, child_dto, json_or_null};

const EXPORT_VERSION: u32 = 1;
pub(crate) const REDACTED: &str = "[REDACTED]";

/// Downloads a live, debug or archived run as JSON, without secret-looking values.
#[utoipa::path(get, path = "/jobs/{id}/export", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 200, body = RunExportDto), (status = 404, body = ApiErrorResponse)))]
pub async fn export_run(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let export = build_run_export(&state, parse_id(&id)?).await?;
    let body = serde_json::to_vec_pretty(&export).map_err(ApiError::internal)?;
    let disposition = format!("attachment; filename=\"{}\"", export_filename(&export.job));
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&disposition).map_err(ApiError::internal)?,
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-cache"),
            ),
        ],
        body,
    )
        .into_response())
}

/// `caviar-run-{workflow}-{last 8 characters of the id}.json`.
pub fn export_filename(job: &RunExportMetaDto) -> String {
    let words: Vec<String> = job
        .workflow_name
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let mut slug = words.join("-");
    slug.truncate(32);
    let slug = match slug.trim_end_matches('-') {
        "" => "workflow",
        slug => slug,
    };
    let id = job.id.to_string();
    format!("caviar-run-{slug}-{}.json", &id[id.len() - 8..])
}

/// Collects a run, live or archived, and removes its secrets.
pub async fn build_run_export(state: &AppState, id: Uuid) -> Result<RunExportDto, ApiError> {
    let repo = state.engine.jobs();
    let mut export = match repo.get(id).await? {
        Some(job) => from_live(&job),
        None => match repo.get_history(id).await? {
            Some(record) => from_history(&record),
            None => return Err(ApiError::not_found("Job not found")),
        },
    };
    export.children = repo
        .list_children(id)
        .await?
        .into_iter()
        .map(child_dto)
        .collect();
    redact_export(&mut export);
    Ok(export)
}

fn export_of(job: RunExportMetaDto, input: &str, trace: &str) -> RunExportDto {
    RunExportDto {
        export_version: EXPORT_VERSION,
        exported_at: time::now(),
        caviar_version: crate::CRATE_VERSION.to_owned(),
        redacted_keys_count: 0,
        job,
        workflow_snapshot: Value::Null,
        input: json_or_null(input),
        output: None,
        trace: json_or_null(trace),
        results: Value::Null,
        children: Vec::new(),
    }
}

fn from_live(job: &JobRecord) -> RunExportDto {
    let parent = job.parent.as_ref();
    let meta = RunExportMetaDto {
        id: job.id,
        live: true,
        is_debug: job.is_debug(),
        workflow_id: job.workflow_id,
        workflow_name: job.workflow_name.clone(),
        status: job.status.to_string(),
        trigger_kind: job.trigger_kind,
        trigger_source: job.trigger_source.clone(),
        correlation_id: job.correlation_id,
        current_node_id: Some(job.current_node_id.clone()),
        attempt: Some(job.attempt),
        last_error: job.last_error.clone(),
        parent_job_id: parent.map(|p| p.parent_job_id),
        parent_node_id: parent.map(|p| p.parent_node_id.clone()),
        item_index: parent.map(|p| p.item_index),
        started_at: job.created_at,
        finished_at: None,
        updated_at: job.updated_at,
    };
    RunExportDto {
        workflow_snapshot: json_or_null(&job.workflow_snapshot_json),
        results: json_or_null(&job.results_json),
        ..export_of(meta, &job.input_json, &job.trace_json)
    }
}

fn from_history(record: &HistoryRecord) -> RunExportDto {
    let parent = record.parent.as_ref();
    let meta = RunExportMetaDto {
        id: record.id,
        live: false,
        is_debug: false,
        workflow_id: record.workflow_id,
        workflow_name: record.workflow_name.clone(),
        status: record.status.to_string(),
        trigger_kind: record.trigger_kind,
        trigger_source: record.trigger_source.clone(),
        correlation_id: record.correlation_id,
        current_node_id: None,
        attempt: None,
        last_error: record.last_error.clone(),
        parent_job_id: parent.map(|p| p.parent_job_id),
        parent_node_id: parent.map(|p| p.parent_node_id.clone()),
        item_index: parent.map(|p| p.item_index),
        started_at: record.started_at,
        finished_at: Some(record.finished_at),
        updated_at: record.finished_at,
    };
    RunExportDto {
        workflow_snapshot: json_or_null(&record.workflow_snapshot_json),
        output: Some(json_or_null(&record.output_json)),
        results: json_or_null(&record.results_json),
        ..export_of(meta, &record.input_json, &record.trace_json)
    }
}

// ----------------------------------------------------------------- redaction

fn redact_export(export: &mut RunExportDto) {
    let mut count = 0;
    // Node ids are keys here: a node called `get_token` is not a secret, its content may be.
    if let Some(nodes) = export.workflow_snapshot.get_mut("nodes") {
        count += redact_children(nodes);
    }
    count += redact_children(&mut export.results);
    count += redact_secrets(&mut export.input);
    count += redact_secrets(&mut export.trace);
    if let Some(output) = &mut export.output {
        count += redact_secrets(output);
    }
    let errors = export.children.iter_mut().map(|c| &mut c.last_error);
    for error in errors.chain([&mut export.job.last_error]).flatten() {
        count += redact_text(error);
    }
    export.redacted_keys_count = count;
}

fn redact_children(value: &mut Value) -> usize {
    match value {
        Value::Object(map) => map.values_mut().map(redact_secrets).sum(),
        other => redact_secrets(other),
    }
}

/// Whether a key names a credential, however it is spelled (`api_key`, `X-Api-Key`,
/// `apiKey`). Counts such as `max_tokens` are not credentials.
pub(crate) fn is_secret_key(key: &str) -> bool {
    let key: String = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    key.ends_with("token")
        || [
            "authorization",
            "cookie",
            "password",
            "passwd",
            "secret",
            "apikey",
            "accesstoken",
            "refreshtoken",
            "bottoken",
            "bearer",
            "privatekey",
        ]
        .iter()
        .any(|word| key.contains(word))
}

/// Replaces the values of secret-looking keys, and credentials inside any string, with
/// `[REDACTED]`. Returns how many were replaced.
pub fn redact_secrets(value: &mut Value) -> usize {
    match value {
        Value::Object(map) => redact_map(map),
        Value::Array(items) => items.iter_mut().map(redact_secrets).sum(),
        Value::String(text) => redact_text(text),
        _ => 0,
    }
}

fn redact_map(map: &mut Map<String, Value>) -> usize {
    map.iter_mut()
        .map(|(key, value)| {
            if !is_secret_key(key) {
                return redact_secrets(value);
            }
            // A container keeps its shape: `"secrets": { "stripe": "..." }`.
            match value {
                Value::Object(inner) => inner.values_mut().map(redact_leaf).sum(),
                Value::Array(items) => items.iter_mut().map(redact_leaf).sum(),
                leaf => redact_leaf(leaf),
            }
        })
        .sum()
}

/// Redacts a value that a secret-looking key points to.
fn redact_leaf(value: &mut Value) -> usize {
    match value {
        Value::Null | Value::Bool(_) => 0,
        Value::String(s) if s.is_empty() => 0,
        Value::String(_) | Value::Number(_) => {
            *value = Value::from(REDACTED);
            1
        }
        nested => redact_secrets(nested),
    }
}

/// Credentials recognizable inside a longer text; group 1 is kept.
static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        // A whole `Bearer ...` value, or one inside a longer text.
        r"(?i)\A(\s*bearer\s+)\S.*\z",
        r"(?i)\b(bearer\s+)[a-z0-9._~+/=-]{16,}",
        // `https://host/path?api_key=...`
        r#"(?i)([?&][\w.-]*(?:token|api[_-]?key|secret|password|signature)=)[^&#\s"'\[]+"#,
        // `https://user:password@host`
        r"(://)[^/\s:@]+:[^/\s@]+(?:@)",
        // `"api_key": "..."` in JSON that is cut off or part of a longer text (quotes may be
        // escaped).
        r#"(?i)(\\?"[\w.-]*(?:token|api[_-]?key|secret|password|passwd|authorization|cookie|private[_-]?key)\\?"\s*:\s*\\?")[^"\\]+"#,
        // Telegram bot token (its API puts it in the URL path).
        r"()\d{6,}:[A-Za-z0-9_-]{30,}",
    ]
    .iter()
    .map(|p| Regex::new(p).expect("valid pattern"))
    .collect()
});

pub(crate) fn redact_text(text: &mut String) -> usize {
    // A JSON document in a string, e.g. the raw `text` of an HTTP response.
    if text.trim_start().starts_with(['{', '['])
        && let Ok(mut json) = serde_json::from_str::<Value>(text)
    {
        let count = redact_secrets(&mut json);
        if count > 0 {
            *text = json.to_string();
        }
        return count;
    }
    let mut count = 0;
    for pattern in PATTERNS.iter() {
        let replaced = pattern.replace_all(text, |c: &Captures<'_>| {
            count += 1;
            let at = if c[0].ends_with('@') { "@" } else { "" };
            format!("{}{REDACTED}{at}", &c[1])
        });
        if let std::borrow::Cow::Owned(replaced) = replaced {
            *text = replaced;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn secret_keys_are_redacted() {
        let mut value = json!({
            "headers": {
                "Authorization": "Basic abc",
                "X-Api-Key": "k",
                "Set-Cookie": "sid=1",
                "Content-Type": "application/json"
            },
            "password": "hunter2",
            "nested": [{ "bot_token": "t", "apiKey": 42, "client_secret": "s" }],
            "token": "abc",
            "secrets": { "stripe": "sk", "enabled": true, "deep": { "note": "kept" } },
            "api_keys": ["a", "b"],
            "plain": "Bearer xyz",
        });
        assert_eq!(redact_secrets(&mut value), 12);
        assert_eq!(
            value,
            json!({
                "headers": {
                    "Authorization": REDACTED,
                    "X-Api-Key": REDACTED,
                    "Set-Cookie": REDACTED,
                    "Content-Type": "application/json"
                },
                "password": REDACTED,
                "nested": [{ "bot_token": REDACTED, "apiKey": REDACTED, "client_secret": REDACTED }],
                "token": REDACTED,
                "secrets": { "stripe": REDACTED, "enabled": true, "deep": { "note": "kept" } },
                "api_keys": [REDACTED, REDACTED],
                "plain": "Bearer [REDACTED]",
            })
        );
    }

    #[test]
    fn ordinary_values_are_kept() {
        let original = json!({
            "usage": { "prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15, "token_count": 3 },
            "max_tokens": 1000,
            "content-type": "text/plain",
            "password": null,
            "has_secret": true,
            "api_key": "",
            "amount_cents": 1999,
            "text": "The bearer of this letter owes 12:30",
            "url": "https://example.com/a?page=2&sort=token",
            "json": "{\"a\":  1}",
            "time": "2026-01-01T00:00:00Z",
        });
        let mut value = original.clone();
        assert_eq!(redact_secrets(&mut value), 0);
        assert_eq!(value, original);
    }

    #[test]
    fn credentials_inside_text_are_redacted() {
        let telegram = format!("123456789:{}", "A".repeat(35));
        let cases = [
            (
                "got 401 for Bearer abcdefghijklmnop1234 today".to_owned(),
                "got 401 for Bearer [REDACTED] today",
            ),
            (
                "https://x.test/a?page=1&access_token=abc&b=2".to_owned(),
                "https://x.test/a?page=1&access_token=[REDACTED]&b=2",
            ),
            (
                "https://me:pw@x.test/".to_owned(),
                "https://[REDACTED]@x.test/",
            ),
            (
                format!("https://api.telegram.org/bot{telegram}/sendMessage"),
                "https://api.telegram.org/bot[REDACTED]/sendMessage",
            ),
            (
                r#"{"access_token":"abc","n":1}"#.to_owned(),
                r#"{"access_token":"[REDACTED]","n":1}"#,
            ),
            (
                r#"{"n":1,"apiKey": "abc","cut":"of"#.to_owned(),
                r#"{"n":1,"apiKey": "[REDACTED]","cut":"of"#,
            ),
            (
                r#"live: "{\"client_secret\":\"abc\",\"n\"…""#.to_owned(),
                r#"live: "{\"client_secret\":\"[REDACTED]\",\"n\"…""#,
            ),
        ];
        for (mut text, expected) in cases {
            assert_eq!(redact_text(&mut text), 1, "{text}");
            assert_eq!(text, expected);
        }
    }
}
