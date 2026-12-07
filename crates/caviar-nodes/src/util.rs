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
