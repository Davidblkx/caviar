//! Small helpers shared by node implementations.

use caviar_core::events::is_reserved;
use caviar_core::node::{NodeContext, NodeOutcome};
use rr_value::RRValue;
use serde::de::DeserializeOwned;

/// Converts an input value into a typed structure via its JSON form.
pub fn decode<T: DeserializeOwned>(field: &str, value: &RRValue) -> Result<T, String> {
    serde_json::to_value(value)
        .and_then(serde_json::from_value)
        .map_err(|e| format!("`{field}` is malformed: {e}"))
}

/// Optional input: missing and `null` are `None`.
pub fn opt<'a>(input: &'a RRValue, key: &str) -> Option<&'a RRValue> {
    input.get(key).filter(|v| !v.is_none())
}

pub fn opt_str<'a>(input: &'a RRValue, key: &str) -> Option<&'a str> {
    opt(input, key).and_then(RRValue::as_str)
}

/// Required non-empty string input.
pub fn req_str<'a>(input: &'a RRValue, key: &str) -> Result<&'a str, String> {
    opt_str(input, key)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("`{key}` is required and must be a non-empty string"))
}

/// Boolean input accepting `true`/`false` and their string forms.
pub fn opt_bool(input: &RRValue, key: &str, default: bool) -> Result<bool, String> {
    match opt(input, key) {
        None => Ok(default),
        Some(RRValue::Bool(b)) => Ok(*b),
        Some(RRValue::String(s)) if s.as_ref() == "true" => Ok(true),
        Some(RRValue::String(s)) if s.as_ref() == "false" => Ok(false),
        Some(other) => Err(format!(
            "`{key}` must be a boolean, got {}",
            other.type_name()
        )),
    }
}

/// Integer input accepting integers, integral floats and numeric strings.
pub fn opt_i64(input: &RRValue, key: &str) -> Result<Option<i64>, String> {
    match opt(input, key) {
        None => Ok(None),
        Some(RRValue::Int(i)) => Ok(Some(*i)),
        Some(RRValue::Float(f)) if f.fract() == 0.0 => Ok(Some(*f as i64)),
        Some(RRValue::String(s)) => s
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| format!("`{key}` must be an integer, got `{s}`")),
        Some(other) => Err(format!(
            "`{key}` must be an integer, got {}",
            other.type_name()
        )),
    }
}

/// Number between 0 and 1 (numeric strings accepted).
pub fn opt_unit(input: &RRValue, key: &str) -> Result<Option<f64>, String> {
    let number = match opt(input, key) {
        None => return Ok(None),
        Some(RRValue::Int(i)) => Some(*i as f64),
        Some(RRValue::Float(f)) => Some(*f),
        Some(RRValue::String(s)) if s.trim().is_empty() => return Ok(None),
        Some(RRValue::String(s)) => s.trim().parse().ok(),
        Some(_) => None,
    };
    number
        .filter(|n| (0.0..=1.0).contains(n))
        .map(Some)
        .ok_or_else(|| format!("`{key}` must be a number between 0 and 1"))
}

/// The previous node's output, or an empty map.
pub fn prev_or_empty(ctx: &NodeContext) -> RRValue {
    ctx.prev_output.clone().unwrap_or_else(RRValue::empty_map)
}

/// Builds a map from key/value pairs.
pub fn map<const N: usize>(pairs: [(&str, RRValue); N]) -> RRValue {
    let mut out = RRValue::empty_map();
    if let Some(m) = out.as_map_mut() {
        for (k, v) in pairs {
            m.insert(k.to_owned(), v);
        }
    }
    out
}

/// Workflows may only emit custom events: built-in names are owned by Caviar.
pub fn check_custom_event_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("event names must not be empty".into());
    }
    if is_reserved(name) {
        return Err(format!(
            "`{name}` is a reserved event name; workflows may only emit custom events"
        ));
    }
    Ok(())
}

/// Turns a `Result` into a node outcome, failing with its error message.
macro_rules! try_node {
    ($expr:expr) => {
        match $expr {
            Ok(value) => value,
            Err(message) => return caviar_core::node::NodeOutcome::fail(message),
        }
    };
}
pub(crate) use try_node;

/// JSON to `RRValue` (JSON numbers are always finite, so this cannot fail in practice).
pub fn from_json(value: serde_json::Value) -> RRValue {
    serde_json::from_value(value).unwrap_or_default()
}

/// Optional string input that is trimmed; empty means unset.
pub fn opt_nonempty(input: &RRValue, key: &str) -> Option<String> {
    opt_str(input, key)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Describes a transport error without its URL (which may embed a secret, e.g. a bot
/// token).
pub fn transport_error(error: reqwest::Error) -> String {
    let kind = if error.is_timeout() {
        "timed out"
    } else if error.is_connect() {
        "connection failed"
    } else {
        "request failed"
    };
    format!("{kind}: {}", error.without_url())
}

/// Truncates to `max` characters (not bytes).
pub fn truncate_chars(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((i, _)) => &text[..i],
        None => text,
    }
}

/// The usual outcome for an unsuccessful HTTP status: 408, 429 and 5xx are transient.
pub fn status_outcome(service: &str, status: reqwest::StatusCode, detail: &str) -> NodeOutcome {
    let detail = detail.trim();
    let detail: String = detail.chars().take(300).collect();
    let reason = if detail.is_empty() {
        format!("{service} returned HTTP {status}")
    } else {
        format!("{service} returned HTTP {status}: {detail}")
    };
    if status.is_server_error()
        || status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || status == reqwest::StatusCode::REQUEST_TIMEOUT
    {
        NodeOutcome::retry(reason)
    } else {
        NodeOutcome::fail(reason)
    }
}

/// A DTO as an `RRValue` (via JSON).
pub fn to_rr<T: serde::Serialize>(value: &T) -> RRValue {
    serde_json::to_value(value)
        .map(from_json)
        .unwrap_or_default()
}

/// Optional UUID input; `""` counts as unset.
pub fn opt_uuid(input: &RRValue, key: &str) -> Result<Option<uuid::Uuid>, String> {
    match opt(input, key) {
        None => Ok(None),
        Some(RRValue::String(s)) if s.trim().is_empty() => Ok(None),
        Some(RRValue::String(s)) => s
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| format!("`{key}` must be a UUID, got `{s}`")),
        Some(other) => Err(format!("`{key}` must be a UUID, got {}", other.type_name())),
    }
}

pub fn req_uuid(input: &RRValue, key: &str) -> Result<uuid::Uuid, String> {
    opt_uuid(input, key)?.ok_or_else(|| format!("`{key}` is required"))
}

/// Optional list of UUIDs (a single UUID string is accepted too).
pub fn opt_uuids(input: &RRValue, key: &str) -> Result<Option<Vec<uuid::Uuid>>, String> {
    match opt(input, key) {
        None => Ok(None),
        Some(RRValue::String(_)) => Ok(opt_uuid(input, key)?.map(|id| vec![id])),
        Some(RRValue::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .and_then(|s| s.trim().parse().ok())
                    .ok_or_else(|| format!("`{key}` must contain only UUIDs"))
            })
            .collect::<Result<_, _>>()
            .map(Some),
        Some(other) => Err(format!(
            "`{key}` must be a list of UUIDs, got {}",
            other.type_name()
        )),
    }
}

/// Optional date: `YYYY-MM-DD`, or an RFC 3339 timestamp (its date part).
pub fn opt_date(input: &RRValue, key: &str) -> Result<Option<chrono::NaiveDate>, String> {
    let Some(raw) = opt_nonempty(input, key) else {
        return Ok(None);
    };
    if let Ok(date) = chrono::NaiveDate::parse_from_str(&raw, "%Y-%m-%d") {
        return Ok(Some(date));
    }
    chrono::DateTime::parse_from_rfc3339(&raw)
        .map(|dt| Some(dt.date_naive()))
        .map_err(|_| format!("`{key}` must be a date (YYYY-MM-DD), got `{raw}`"))
}

/// Optional RFC 3339 timestamp (a bare date means midnight UTC).
pub fn opt_datetime(
    input: &RRValue,
    key: &str,
) -> Result<Option<chrono::DateTime<chrono::Utc>>, String> {
    let Some(raw) = opt_nonempty(input, key) else {
        return Ok(None);
    };
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&raw) {
        return Ok(Some(dt.with_timezone(&chrono::Utc)));
    }
    chrono::NaiveDate::parse_from_str(&raw, "%Y-%m-%d")
        .map(|d| Some(d.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc()))
        .map_err(|_| format!("`{key}` must be an RFC 3339 timestamp, got `{raw}`"))
}

/// Parses an enum from its snake_case name.
pub fn opt_enum<T: std::str::FromStr>(input: &RRValue, key: &str) -> Result<Option<T>, String> {
    match opt_nonempty(input, key) {
        None => Ok(None),
        Some(raw) => raw
            .to_lowercase()
            .parse()
            .map(Some)
            .map_err(|_| format!("`{key}` has an unknown value `{raw}`")),
    }
}

/// Amount in cents: an integer ≥ 0 (numeric strings accepted).
pub fn opt_cents(input: &RRValue, key: &str) -> Result<Option<i64>, String> {
    match opt_i64(input, key)? {
        Some(c) if c < 0 => Err(format!("`{key}` must not be negative")),
        other => Ok(other),
    }
}

/// Domain errors: invalid input and conflicts are permanent, storage errors transient.
pub fn domain_failure(error: caviar_core::domain::DomainError) -> NodeOutcome {
    use caviar_core::domain::DomainError;
    match error {
        DomainError::NotFound(what) => NodeOutcome::fail(format!("{what} not found")),
        DomainError::Invalid(msg) => NodeOutcome::fail(msg),
        DomainError::Conflict(msg) => NodeOutcome::fail(format!("conflict: {msg}")),
        DomainError::Storage(e) => NodeOutcome::retry(format!("storage error: {e}")),
        DomainError::Engine(e) => NodeOutcome::retry(format!("engine error: {e}")),
    }
}

/// Unwraps a domain result, returning the failure outcome on error.
macro_rules! try_domain {
    ($expr:expr) => {
        match $expr {
            Ok(value) => value,
            Err(error) => return $crate::util::domain_failure(error),
        }
    };
}
pub(crate) use try_domain;

/// The `emit_events` input every mutating domain node accepts.
pub fn emit_events_field() -> caviar_core::node::NodeField {
    caviar_core::node::NodeField::optional(
        "emit_events",
        caviar_core::node::NodeFieldType::Bool,
        "Emit domain events for this change",
    )
    .with_default(true)
}

/// Default currency from the live settings.
pub async fn default_currency(ctx: &NodeContext) -> String {
    ctx.config.default_currency().await
}

/// Text inside a Markdown code fence (```json … ```), or the trimmed text.
pub fn strip_code_fence(text: &str) -> &str {
    let trimmed = text.trim();
    let Some(rest) = trimmed.strip_prefix("```") else {
        return trimmed;
    };
    let body = match rest.find('\n') {
        Some(i) => &rest[i + 1..],
        None => rest,
    };
    body.trim_end().strip_suffix("```").unwrap_or(body).trim()
}

/// Parses JSON from an LLM reply. Weaker models wrap it in Markdown fences or prose,
/// so after the fenced/trimmed text this tries the span from the first `{` to the last
/// `}`, then from the first `[` to the last `]`. Returns the error of the first attempt.
pub fn extract_json_value(raw: &str) -> Result<serde_json::Value, serde_json::Error> {
    let first_error = match serde_json::from_str(strip_code_fence(raw)) {
        Ok(value) => return Ok(value),
        Err(e) => e,
    };
    for (open, close) in [('{', '}'), ('[', ']')] {
        if let (Some(start), Some(end)) = (raw.find(open), raw.rfind(close))
            && start < end
            && let Ok(value) = serde_json::from_str(&raw[start..=end])
        {
            return Ok(value);
        }
    }
    Err(first_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn truncation() {
        assert_eq!(truncate_chars("héllo", 2), "hé");
        assert_eq!(truncate_chars("hi", 10), "hi");
    }

    #[test]
    fn code_fences() {
        assert_eq!(strip_code_fence("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(strip_code_fence("  {\"a\":1} "), "{\"a\":1}");
        assert_eq!(strip_code_fence("```\n[1]\n```\n"), "[1]");
    }

    #[test]
    fn json_is_extracted_from_llm_replies() {
        let ok = [
            ("{\"a\": 1}", json!({ "a": 1 })),
            ("```json\n{\"a\": 1}\n```", json!({ "a": 1 })),
            (
                "Here is the result:\n{\"a\": 1}\nHope this helps!",
                json!({ "a": 1 }),
            ),
            (
                "Sure!\n```json\n{\"a\": 1}\n```\nLet me know.",
                json!({ "a": 1 }),
            ),
            ("Items: [1, 2, 3] done.", json!([1, 2, 3])),
            (
                "Nested: {\"a\": {\"b\": [1]}} ok",
                json!({ "a": { "b": [1] } }),
            ),
        ];
        for (raw, expected) in ok {
            assert_eq!(extract_json_value(raw).unwrap(), expected, "{raw:?}");
        }
        for bad in ["Sorry, I cannot help with that.", "} nope {", "{\"a\": 1"] {
            assert!(extract_json_value(bad).is_err(), "{bad:?}");
        }
    }
}
