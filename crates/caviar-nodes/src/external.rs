//! External service nodes: `openrouter`, `telegram`, `request`.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T, NodeOutcome,
    RetryPolicy,
};
use reqwest::{Method, StatusCode};
use rr_value::RRValue;

use crate::util::{
    from_json, map, opt, opt_bool, opt_i64, opt_nonempty, req_str, status_outcome, transport_error,
    try_node,
};

fn to_json(value: &RRValue) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or_default()
}

// ======================================================================= openrouter

const OPENROUTER_TIMEOUT: Duration = Duration::from_secs(180);

/// Text inside a Markdown code fence (```json … ```), or the trimmed text.
fn strip_code_fence(text: &str) -> &str {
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

/// Truncates to `max` characters (not bytes).
fn truncate_chars(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((i, _)) => &text[..i],
        None => text,
    }
}

/// Chat completion through OpenRouter (or any OpenAI-compatible endpoint).
pub struct OpenRouter {
    http: reqwest::Client,
}

impl OpenRouter {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }
}

#[async_trait]
impl Node for OpenRouter {
    fn key(&self) -> &'static str {
        "openrouter"
    }
    fn name(&self) -> &'static str {
        "OpenRouter LLM"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Sends a prompt to an LLM via OpenRouter. With `expect_json`, the reply (code fences \
         allowed) is parsed into `parsed`, e.g. to extract invoice fields from PDF text."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("prompt", T::String, "User prompt"),
            NodeField::optional("system_prompt", T::String, "System prompt"),
            NodeField::optional(
                "model",
                T::String,
                "Model (default: nodes.openrouter.default_model)",
            ),
            NodeField::optional("expect_json", T::Bool, "Parse the reply as JSON")
                .with_default(false),
            NodeField::optional("temperature", T::Float, "Sampling temperature"),
            NodeField::optional(
                "max_input_chars",
                T::Int,
                "Truncate the prompt to this many characters",
            ),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Reply", "The model replied").with_output(vec![
                NodeField::required("text", T::String, "Reply text"),
                NodeField::optional("parsed", T::Any, "Parsed JSON (with expect_json)"),
                NodeField::required("model", T::String, "Model that answered"),
                NodeField::optional("usage", T::Map, "Token usage"),
            ]),
        ]
    }
    fn default_retry_policy(&self) -> RetryPolicy {
        RetryPolicy::default_network()
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let api_key = ctx
            .config
            .get_string("nodes.openrouter.api_key")
            .await
            .unwrap_or_default();
        if api_key.trim().is_empty() {
            return NodeOutcome::fail(
                "the OpenRouter API key (nodes.openrouter.api_key) is not configured",
            );
        }
        let base_url = ctx
            .config
            .get_string("nodes.openrouter.base_url")
            .await
            .unwrap_or_default()
            .trim()
            .trim_end_matches('/')
            .to_owned();
        if base_url.is_empty() {
            return NodeOutcome::fail("nodes.openrouter.base_url is not configured");
        }
        let model = match opt_nonempty(&input, "model") {
            Some(m) => m,
            None => ctx
                .config
                .get_string("nodes.openrouter.default_model")
                .await
                .unwrap_or_default(),
        };
        if model.trim().is_empty() {
            return NodeOutcome::fail("no `model` given and no default model configured");
        }
        let mut prompt = try_node!(req_str(&input, "prompt"));
        if let Some(max) = try_node!(opt_i64(&input, "max_input_chars")) {
            let Ok(max) = usize::try_from(max) else {
                return NodeOutcome::fail("`max_input_chars` must not be negative");
            };
            prompt = truncate_chars(prompt, max);
        }
        let expect_json = try_node!(opt_bool(&input, "expect_json", false));

        let mut messages = Vec::new();
        if let Some(system) = opt_nonempty(&input, "system_prompt") {
            messages.push(serde_json::json!({ "role": "system", "content": system }));
        }
        messages.push(serde_json::json!({ "role": "user", "content": prompt }));
        let mut body = serde_json::json!({ "model": model, "messages": messages });
        match opt(&input, "temperature") {
            None => {}
            Some(RRValue::Int(t)) => body["temperature"] = serde_json::json!(*t as f64),
            Some(RRValue::Float(t)) => body["temperature"] = serde_json::json!(*t),
            Some(_) => return NodeOutcome::fail("`temperature` must be a number"),
        }

        let response = match self
            .http
            .post(format!("{base_url}/chat/completions"))
            .bearer_auth(api_key.trim())
            .timeout(OPENROUTER_TIMEOUT)
            .json(&body)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => return NodeOutcome::retry(format!("OpenRouter {}", transport_error(e))),
        };
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        if !status.is_success() {
            let detail = json["error"]["message"].as_str().unwrap_or_default();
            return status_outcome("OpenRouter", status, detail);
        }
        // OpenRouter reports some upstream failures inside a 200 body.
        if let Some(message) = json["error"]["message"].as_str() {
            return NodeOutcome::retry(format!("OpenRouter error: {message}"));
        }
        let Some(reply) = json["choices"][0]["message"]["content"].as_str() else {
            return NodeOutcome::retry("OpenRouter returned no message content");
        };

        let mut out = map([
            ("text", RRValue::from(reply)),
            (
                "model",
                RRValue::from(json["model"].as_str().unwrap_or(&model)),
            ),
        ]);
        if let Some(m) = out.as_map_mut() {
            if json["usage"].is_object() {
                m.insert("usage".into(), from_json(json["usage"].clone()));
            }
            if expect_json {
                match serde_json::from_str::<serde_json::Value>(strip_code_fence(reply)) {
                    Ok(parsed) => {
                        m.insert("parsed".into(), from_json(parsed));
                    }
                    // Models are not deterministic: asking again usually helps.
                    Err(e) => {
                        return NodeOutcome::retry(format!("the reply is not valid JSON: {e}"));
                    }
                }
            }
        }
        NodeOutcome::next("ok", out)
    }
}

// ======================================================================= telegram

pub const TELEGRAM_API: &str = "https://api.telegram.org";
const TELEGRAM_TIMEOUT: Duration = Duration::from_secs(30);

/// Sends a Telegram message with the configured bot.
pub struct Telegram {
    http: reqwest::Client,
    api_base: String,
}

impl Telegram {
    pub fn new(http: reqwest::Client) -> Self {
        Self::with_api_base(http, TELEGRAM_API)
    }

    /// For tests: a different Bot API base URL.
    pub fn with_api_base(http: reqwest::Client, api_base: &str) -> Self {
        Self {
            http,
            api_base: api_base.trim_end_matches('/').to_owned(),
        }
    }
}

#[async_trait]
impl Node for Telegram {
    fn key(&self) -> &'static str {
        "telegram"
    }
    fn name(&self) -> &'static str {
        "Telegram"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Sends a message with the configured bot to `chat_id` (default: \
         nodes.telegram.default_chat_id). HTML formatting by default."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("text", T::String, "Message text"),
            NodeField::optional("chat_id", T::String, "Chat id (default from settings)"),
            NodeField::optional("parse_mode", T::String, "HTML, MarkdownV2 or none")
                .with_default("HTML"),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Sent", "The message was sent").with_output(vec![
                NodeField::required("message_id", T::Int, "Telegram message id"),
            ]),
        ]
    }
    fn default_retry_policy(&self) -> RetryPolicy {
        RetryPolicy::default_network()
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let token = ctx
            .config
            .get_string("nodes.telegram.bot_token")
            .await
            .unwrap_or_default();
        let token = token.trim();
        if token.is_empty() {
            return NodeOutcome::fail(
                "the Telegram bot token (nodes.telegram.bot_token) is not configured",
            );
        }
        let chat_id = match opt(&input, "chat_id").filter(|v| !v.to_text().trim().is_empty()) {
            Some(id) => id.to_text().trim().to_owned(),
            None => ctx
                .config
                .get_string("nodes.telegram.default_chat_id")
                .await
                .unwrap_or_default()
                .trim()
                .to_owned(),
        };
        if chat_id.is_empty() {
            return NodeOutcome::fail("no `chat_id` given and no default chat configured");
        }
        let text = try_node!(req_str(&input, "text"));
        let mut body = serde_json::json!({ "chat_id": chat_id, "text": text });
        match opt_nonempty(&input, "parse_mode").as_deref() {
            None => body["parse_mode"] = "HTML".into(),
            Some(mode) if mode.eq_ignore_ascii_case("none") => {}
            Some(mode) => body["parse_mode"] = mode.into(),
        }

        // The token is part of the URL: errors are reported without it.
        let response = match self
            .http
            .post(format!("{}/bot{token}/sendMessage", self.api_base))
            .timeout(TELEGRAM_TIMEOUT)
            .json(&body)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => return NodeOutcome::retry(format!("Telegram {}", transport_error(e))),
        };
        let status = response.status();
        let json: serde_json::Value = response.json().await.unwrap_or_default();
        let detail = json["description"].as_str().unwrap_or_default();
        if status == StatusCode::TOO_MANY_REQUESTS {
            let after = json["parameters"]["retry_after"]
                .as_u64()
                .map(Duration::from_secs);
            return NodeOutcome::Retry {
                reason: format!("Telegram rate limit: {detail}"),
                after,
            };
        }
        if !status.is_success() || json["ok"] != true {
            return status_outcome("Telegram", status, detail);
        }
        match json["result"]["message_id"].as_i64() {
            Some(id) => NodeOutcome::next("ok", map([("message_id", RRValue::from(id))])),
            None => NodeOutcome::fail("Telegram response has no message_id"),
        }
    }
}

// ======================================================================= request

/// Generic HTTP request.
pub struct Request {
    http: reqwest::Client,
}

impl Request {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }
}

fn string_pairs(field: &str, value: Option<&RRValue>) -> Result<Vec<(String, String)>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Some(m) = value.as_map() else {
        return Err(format!("`{field}` must be a map"));
    };
    Ok(m.iter()
        .filter(|(_, v)| !v.is_none())
        .map(|(k, v)| (k.clone(), v.to_text().to_string()))
        .collect())
}

#[async_trait]
impl Node for Request {
    fn key(&self) -> &'static str {
        "request"
    }
    fn name(&self) -> &'static str {
        "HTTP request"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Calls an HTTP endpoint. Maps and arrays are sent as JSON, text as-is. 2xx follows \
         `ok`, other statuses `http_error`; network errors are retried."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional("method", T::String, "HTTP method").with_default("GET"),
            NodeField::required("url", T::String, "URL"),
            NodeField::optional("headers", T::Map, "Request headers"),
            NodeField::optional("query", T::Map, "Query parameters"),
            NodeField::optional("body", T::Any, "Body: JSON for maps/arrays, text otherwise"),
            NodeField::optional("timeout_secs", T::Int, "Timeout").with_default(30),
            NodeField::optional("parse_json", T::Bool, "Parse a JSON response into `body`")
                .with_default(true),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            vec![
                NodeField::required("status", T::Int, "HTTP status"),
                NodeField::required("headers", T::Map, "Response headers (lowercase)"),
                NodeField::required("body", T::Any, "Parsed JSON, or the text"),
                NodeField::required("text", T::String, "Raw response text"),
            ]
        };
        vec![
            NodeBranch::new("ok", "Success", "2xx response").with_output(output()),
            NodeBranch::new("http_error", "HTTP error", "Non-2xx response").with_output(output()),
        ]
    }
    fn default_retry_policy(&self) -> RetryPolicy {
        RetryPolicy::default_network()
    }
    async fn run(&self, _: &NodeContext, input: RRValue) -> NodeOutcome {
        let method = opt_nonempty(&input, "method").unwrap_or_else(|| "GET".into());
        let Ok(method) = Method::from_bytes(method.to_uppercase().as_bytes()) else {
            return NodeOutcome::fail(format!("`{method}` is not an HTTP method"));
        };
        let url = try_node!(req_str(&input, "url")).trim();
        let parsed_url = match reqwest::Url::parse(url) {
            Ok(u) if matches!(u.scheme(), "http" | "https") => u,
            _ => return NodeOutcome::fail(format!("`{url}` is not an http(s) URL")),
        };
        let timeout = try_node!(opt_i64(&input, "timeout_secs")).unwrap_or(30);
        if !(1..=600).contains(&timeout) {
            return NodeOutcome::fail("`timeout_secs` must be between 1 and 600");
        }
        let parse_json = try_node!(opt_bool(&input, "parse_json", true));

        let mut builder = self
            .http
            .request(method, parsed_url)
            .timeout(Duration::from_secs(timeout as u64))
            .query(&try_node!(string_pairs("query", opt(&input, "query"))));
        for (name, value) in try_node!(string_pairs("headers", opt(&input, "headers"))) {
            builder = builder.header(name, value);
        }
        builder = match opt(&input, "body") {
            None => builder,
            Some(body @ (RRValue::Map(_) | RRValue::Array(_))) => builder.json(&to_json(body)),
            Some(body) => builder.body(body.to_text().to_string()),
        };

        let response = match builder.send().await {
            Ok(r) => r,
            Err(e) if e.is_builder() => {
                return NodeOutcome::fail(format!("invalid request: {}", e.without_url()));
            }
            Err(e) => return NodeOutcome::retry(transport_error(e)),
        };
        let status = response.status();
        let mut headers = BTreeMap::new();
        for (name, value) in response.headers() {
            if let Ok(v) = value.to_str() {
                headers
                    .entry(name.as_str().to_owned())
                    .and_modify(|existing: &mut String| {
                        existing.push_str(", ");
                        existing.push_str(v);
                    })
                    .or_insert_with(|| v.to_owned());
            }
        }
        let text = match response.text().await {
            Ok(t) => t,
            Err(e) => return NodeOutcome::retry(transport_error(e)),
        };
        let body = parse_json
            .then(|| serde_json::from_str::<serde_json::Value>(&text).ok())
            .flatten()
            .map(from_json)
            .unwrap_or_else(|| RRValue::from(text.as_str()));
        let mut header_map = RRValue::empty_map();
        if let Some(m) = header_map.as_map_mut() {
            for (k, v) in headers {
                m.insert(k, RRValue::from(v));
            }
        }
        let branch = if status.is_success() {
            "ok"
        } else {
            "http_error"
        };
        NodeOutcome::next(
            branch,
            map([
                ("status", RRValue::from(i64::from(status.as_u16()))),
                ("headers", header_map),
                ("body", body),
                ("text", RRValue::from(text)),
            ]),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fences_and_truncation() {
        assert_eq!(strip_code_fence("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(strip_code_fence("  {\"a\":1} "), "{\"a\":1}");
        assert_eq!(strip_code_fence("```\n[1]\n```\n"), "[1]");
        assert_eq!(truncate_chars("héllo", 2), "hé");
        assert_eq!(truncate_chars("hi", 10), "hi");
    }
}
