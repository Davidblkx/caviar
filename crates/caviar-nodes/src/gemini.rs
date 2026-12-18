//! `gemini`: Google Gemini `generateContent` with Structured Output from a Complex Type.

use std::time::Duration;

use async_trait::async_trait;
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T, NodeOutcome,
    RetryPolicy,
};
use rr_value::RRValue;
use serde_json::{Value, json};

use crate::util::{
    extract_json_value, from_json, map, opt, opt_bool, opt_i64, opt_nonempty, opt_uuid, req_str,
    status_outcome, transport_error, truncate_chars, try_node,
};

/// Public Gemini API (AI Studio keys).
pub const GEMINI_API: &str = "https://generativelanguage.googleapis.com/v1beta";
const GEMINI_TIMEOUT: Duration = Duration::from_secs(180);

/// Generation settings taken from the node input.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct GenerationOptions {
    pub temperature: Option<f64>,
    pub max_output_tokens: Option<i64>,
    /// Ask for `application/json` (set whenever a schema is given).
    pub json: bool,
    /// Compiled JSON Schema enforced as `responseJsonSchema`.
    pub schema: Option<Value>,
}

/// The `generateContent` request body.
pub fn build_request_body(
    system_prompt: Option<&str>,
    prompt: &str,
    opts: &GenerationOptions,
) -> Value {
    let mut body = json!({
        "contents": [{ "role": "user", "parts": [{ "text": prompt }] }],
    });
    if let Some(system) = system_prompt.filter(|s| !s.trim().is_empty()) {
        body["systemInstruction"] = json!({ "parts": [{ "text": system }] });
    }
    let mut config = serde_json::Map::new();
    if let Some(t) = opts.temperature {
        config.insert("temperature".into(), json!(t));
    }
    if let Some(n) = opts.max_output_tokens {
        config.insert("maxOutputTokens".into(), json!(n));
    }
    if opts.json || opts.schema.is_some() {
        config.insert("responseMimeType".into(), json!("application/json"));
    }
    if let Some(schema) = &opts.schema {
        config.insert("responseJsonSchema".into(), schema.clone());
    }
    if !config.is_empty() {
        body["generationConfig"] = Value::Object(config);
    }
    body
}

/// Turns a successful (HTTP 2xx) response into the node outcome.
pub fn parse_response(json: &Value, model: &str, expect_json: bool) -> NodeOutcome {
    let candidate = &json["candidates"][0];
    let parts = candidate["content"]["parts"].as_array();
    let text: String = parts
        .into_iter()
        .flatten()
        // Gemini 2.5 thinking models emit `{ "thought": true, "text": "..." }` parts;
        // exclude them so internal reasoning never leaks into `text` or breaks JSON parsing.
        .filter(|p| p["thought"].as_bool() != Some(true))
        .filter_map(|p| p["text"].as_str())
        .collect();
    let model = json["modelVersion"].as_str().unwrap_or(model);
    let mut out = map([
        ("text", RRValue::from(text.as_str())),
        ("model", RRValue::from(model)),
    ]);
    if let Some(usage) = json.get("usageMetadata").filter(|u| u.is_object())
        && let Some(m) = out.as_map_mut()
    {
        m.insert(
            "usage".into(),
            from_json(json!({
                "prompt_tokens": usage["promptTokenCount"],
                "candidates_tokens": usage["candidatesTokenCount"],
                "total_tokens": usage["totalTokenCount"],
            })),
        );
    }

    let finish = candidate["finishReason"].as_str();
    let block = json["promptFeedback"]["blockReason"].as_str();
    let blocked_finish = matches!(
        finish,
        Some(
            "SAFETY"
                | "RECITATION"
                | "BLOCKLIST"
                | "PROHIBITED_CONTENT"
                | "SPII"
                | "LANGUAGE"
                | "OTHER"
        )
    );
    if block.is_some()
        || blocked_finish
        || candidate.is_null()
        || parts.is_none()
        || text.is_empty()
    {
        let reason = match (block, finish) {
            (Some(b), _) => format!("Gemini blocked the prompt ({b})"),
            (None, Some(f)) if blocked_finish => {
                format!("Gemini halted the reply (finish reason {f})")
            }
            (None, Some(f)) if f != "STOP" => {
                format!("Gemini returned no text (finish reason {f})")
            }
            _ => "Gemini returned no text".to_owned(),
        };
        if let Some(m) = out.as_map_mut() {
            if let Some(f) = finish {
                m.insert("finish_reason".into(), RRValue::from(f));
            }
            if let Some(b) = block {
                m.insert("block_reason".into(), RRValue::from(b));
            }
        }
        return NodeOutcome::fail(reason).with_output(out);
    }

    if expect_json {
        match extract_json_value(&text) {
            Ok(parsed) => {
                if let Some(m) = out.as_map_mut() {
                    m.insert("parsed".into(), from_json(parsed));
                }
            }
            // Asking again usually helps; the raw reply stays in the trace.
            Err(e) => {
                return NodeOutcome::retry(format!("the reply is not valid JSON: {e}"))
                    .with_output(out);
            }
        }
    }
    NodeOutcome::next("ok", out)
}

/// The configured API key.
pub(crate) async fn api_key(ctx: &NodeContext) -> Result<String, String> {
    let key = ctx.config.get_string("nodes.gemini.api_key").await;
    let key = key.unwrap_or_default().trim().to_owned();
    if key.is_empty() {
        return Err("Gemini API key is not configured (Settings → Gemini)".into());
    }
    Ok(key)
}

/// The node's `model` input, or the model configured at `config_path`.
pub(crate) async fn model_id(
    ctx: &NodeContext,
    input: &RRValue,
    config_path: &str,
) -> Result<String, String> {
    let model = match opt_nonempty(input, "model") {
        Some(m) => m,
        None => ctx.config.get_string(config_path).await.unwrap_or_default(),
    };
    let model = model.trim().trim_start_matches("models/").to_owned();
    if model.is_empty() {
        return Err("no `model` given and no default model configured".into());
    }
    if !model
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
    {
        return Err(format!("invalid Gemini model id `{model}`"));
    }
    Ok(model)
}

/// Posts `body` and returns the JSON reply, or the outcome of a failed request.
pub(crate) async fn post_json(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    timeout: Duration,
    body: &Value,
) -> Result<Value, Box<NodeOutcome>> {
    let transport = |e| Box::new(NodeOutcome::retry(format!("Gemini {}", transport_error(e))));
    // The key goes in a header, never in the URL, so it cannot leak into errors or logs.
    let response = http
        .post(url)
        .header("x-goog-api-key", api_key)
        .timeout(timeout)
        .json(body)
        .send()
        .await
        .map_err(transport)?;
    let status = response.status();
    let text = response.text().await.map_err(transport)?;
    if !status.is_success() {
        let detail = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
            .unwrap_or(text);
        return Err(Box::new(status_outcome("Gemini", status, &detail)));
    }
    serde_json::from_str(&text).map_err(|e| {
        Box::new(
            NodeOutcome::retry(format!("Gemini returned invalid JSON: {e}"))
                .with_output(map([("body", RRValue::from(truncate_chars(&text, 1000)))])),
        )
    })
}

/// Gemini `generateContent` through the public REST API.
pub struct Gemini {
    http: reqwest::Client,
    base_url: String,
}

impl Gemini {
    pub fn new(http: reqwest::Client) -> Self {
        Self::with_base_url(http, GEMINI_API)
    }

    /// For tests against a mock server.
    pub fn with_base_url(http: reqwest::Client, base_url: impl Into<String>) -> Self {
        Self {
            http,
            base_url: base_url.into().trim_end_matches('/').to_owned(),
        }
    }
}

#[async_trait]
impl Node for Gemini {
    fn key(&self) -> &'static str {
        "gemini"
    }
    fn name(&self) -> &'static str {
        "Gemini LLM"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Calls Google Gemini REST API (generateContent). Supports structured JSON output \
         enforced by a Complex Type schema."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("prompt", T::String, "User prompt"),
            NodeField::optional("system_prompt", T::String, "System instructions"),
            NodeField::optional(
                "model",
                T::String,
                "Model (default: nodes.gemini.default_model)",
            ),
            NodeField::optional(
                "output_type_id",
                T::String,
                "Struct type enforced as the JSON reply schema (implies expect_json)",
            ),
            NodeField::optional(
                "expect_json",
                T::Bool,
                "Request JSON and parse it into `parsed`",
            )
            .with_default(false),
            NodeField::optional("temperature", T::Float, "Sampling temperature"),
            NodeField::optional("max_output_tokens", T::Int, "Maximum output tokens"),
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
                NodeField::optional(
                    "parsed",
                    T::Any,
                    "Parsed JSON (with expect_json or output_type_id)",
                ),
                NodeField::required("model", T::String, "Model that answered"),
                NodeField::optional("usage", T::Map, "Token usage"),
            ]),
        ]
    }
    fn default_retry_policy(&self) -> RetryPolicy {
        RetryPolicy::default_network()
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let api_key = try_node!(api_key(ctx).await);
        let model = try_node!(model_id(ctx, &input, "nodes.gemini.default_model").await);

        let mut prompt = try_node!(req_str(&input, "prompt"));
        if let Some(max) = try_node!(opt_i64(&input, "max_input_chars")) {
            let Ok(max) = usize::try_from(max) else {
                return NodeOutcome::fail("`max_input_chars` must not be negative");
            };
            prompt = truncate_chars(prompt, max);
        }
        let mut opts = GenerationOptions {
            json: try_node!(opt_bool(&input, "expect_json", false)),
            max_output_tokens: try_node!(opt_i64(&input, "max_output_tokens")),
            ..GenerationOptions::default()
        };
        opts.temperature = match opt(&input, "temperature") {
            None => None,
            Some(RRValue::Int(t)) => Some(*t as f64),
            Some(RRValue::Float(t)) => Some(*t),
            Some(_) => return NodeOutcome::fail("`temperature` must be a number"),
        };
        let type_id = try_node!(opt_uuid(&input, "output_type_id"));
        if let Some(id) = type_id {
            match ctx
                .domain
                .types
                .compile_struct_schema_for_workflow("`output_type_id`", id, ctx.workflow_id)
                .await
            {
                Ok(schema) => opts.schema = Some(schema),
                Err(caviar_core::domain::DomainError::Invalid(m)) => {
                    return NodeOutcome::fail(m);
                }
                Err(e) => return NodeOutcome::retry(format!("could not load output type: {e}")),
            }
            opts.json = true;
        }
        let body = build_request_body(
            opt_nonempty(&input, "system_prompt").as_deref(),
            prompt,
            &opts,
        );

        let url = format!("{}/models/{model}:generateContent", self.base_url);
        match post_json(&self.http, &url, &api_key, GEMINI_TIMEOUT, &body).await {
            Ok(json) => parse_response(&json, &model, opts.json),
            Err(outcome) => *outcome,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use caviar_core::custom_types::compile_type_to_json_schema;
    use caviar_protocol::types::{CustomTypeDto, CustomTypeKind, TypeFieldKind, TypeFieldSpec};
    use uuid::Uuid;

    use super::*;

    fn invoice_type() -> CustomTypeDto {
        CustomTypeDto {
            id: Uuid::nil(),
            name: "Invoice".into(),
            description: String::new(),
            kind: CustomTypeKind::Struct,
            enum_values: Vec::new(),
            folder_id: None,
            workflow_id: None,
            fields: vec![
                TypeFieldSpec {
                    name: "provider".into(),
                    description: "Who issued it".into(),
                    required: true,
                    field_type: TypeFieldKind::String,
                },
                TypeFieldSpec {
                    name: "total".into(),
                    description: String::new(),
                    required: false,
                    field_type: TypeFieldKind::Number,
                },
            ],
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn request_body_with_schema() {
        let ty = invoice_type();
        let schema = compile_type_to_json_schema(ty.id, &HashMap::from([(ty.id, ty)])).unwrap();
        let opts = GenerationOptions {
            temperature: Some(0.2),
            max_output_tokens: Some(4096),
            json: false,
            schema: Some(schema.clone()),
        };
        let body = build_request_body(Some("Extract"), "Total 12", &opts);
        assert_eq!(
            body["systemInstruction"],
            json!({ "parts": [{ "text": "Extract" }] })
        );
        assert_eq!(
            body["contents"],
            json!([{ "role": "user", "parts": [{ "text": "Total 12" }] }])
        );
        let config = &body["generationConfig"];
        assert_eq!(config["temperature"], 0.2);
        assert_eq!(config["maxOutputTokens"], 4096);
        assert_eq!(config["responseMimeType"], "application/json");
        assert_eq!(config["responseJsonSchema"], schema);
        assert_eq!(schema["properties"]["provider"]["type"], "string");
        assert_eq!(schema["required"], json!(["provider"]));
    }

    #[test]
    fn request_body_minimal() {
        let body = build_request_body(Some("  "), "Hi", &GenerationOptions::default());
        assert!(body.get("systemInstruction").is_none());
        assert!(body.get("generationConfig").is_none());
        let json_only = build_request_body(
            None,
            "Hi",
            &GenerationOptions {
                json: true,
                ..Default::default()
            },
        );
        assert_eq!(
            json_only["generationConfig"],
            json!({ "responseMimeType": "application/json" })
        );
    }

    fn reply(text: &str) -> Value {
        json!({
            "candidates": [{ "content": { "role": "model", "parts": [{ "text": text }] }, "finishReason": "STOP" }],
            "usageMetadata": { "promptTokenCount": 10, "candidatesTokenCount": 5, "totalTokenCount": 15 },
            "modelVersion": "gemini-2.5-flash-001"
        })
    }

    #[test]
    fn parses_text_usage_and_json() {
        let NodeOutcome::Next {
            branch,
            value: output,
            ..
        } = parse_response(&reply("```json\n{\"a\": 1}\n```"), "m", true)
        else {
            panic!("expected next");
        };
        assert_eq!(branch, "ok");
        let out = serde_json::to_value(&output).unwrap();
        assert_eq!(out["parsed"], json!({ "a": 1 }));
        assert_eq!(out["model"], "gemini-2.5-flash-001");
        assert_eq!(
            out["usage"],
            json!({ "prompt_tokens": 10, "candidates_tokens": 5, "total_tokens": 15 })
        );

        // Several parts are concatenated; without expect_json nothing is parsed.
        let mut multi = reply("Hello ");
        multi["candidates"][0]["content"]["parts"] =
            json!([{ "text": "Hello " }, { "text": "world" }]);
        let NodeOutcome::Next { value: output, .. } = parse_response(&multi, "m", false) else {
            panic!("expected next");
        };
        let out = serde_json::to_value(&output).unwrap();
        assert_eq!(out["text"], "Hello world");
        assert!(out.get("parsed").is_none());
    }

    #[test]
    fn malformed_json_is_retried_with_output() {
        match parse_response(&reply("Sorry, no invoice."), "m", true) {
            NodeOutcome::Retry { reason, output, .. } => {
                assert!(reason.contains("not valid JSON"), "{reason}");
                let out = serde_json::to_value(output.unwrap()).unwrap();
                assert_eq!(out["text"], "Sorry, no invoice.");
            }
            other => panic!("expected retry, got {other:?}"),
        }
    }

    #[test]
    fn blocked_reply_fails_with_metadata() {
        let blocked = json!({ "candidates": [{ "finishReason": "SAFETY" }] });
        match parse_response(&blocked, "m", false) {
            NodeOutcome::Fail { reason, output, .. } => {
                assert!(reason.contains("SAFETY"), "{reason}");
                assert_eq!(
                    serde_json::to_value(output.unwrap()).unwrap()["finish_reason"],
                    "SAFETY"
                );
            }
            other => panic!("expected fail, got {other:?}"),
        }
        let prompt_blocked = json!({ "promptFeedback": { "blockReason": "OTHER" } });
        assert!(matches!(
            parse_response(&prompt_blocked, "m", false),
            NodeOutcome::Fail { .. }
        ));
        // Partial text followed by a safety halt must still fail with metadata.
        let partial_safety = json!({
            "candidates": [{
                "content": { "role": "model", "parts": [{ "text": "Partial answer" }] },
                "finishReason": "SAFETY"
            }]
        });
        match parse_response(&partial_safety, "m", false) {
            NodeOutcome::Fail { reason, output, .. } => {
                assert!(reason.contains("SAFETY"), "{reason}");
                let out = serde_json::to_value(output.unwrap()).unwrap();
                assert_eq!(out["text"], "Partial answer");
                assert_eq!(out["finish_reason"], "SAFETY");
            }
            other => panic!("expected fail, got {other:?}"),
        }
    }

    #[test]
    fn skips_thinking_parts() {
        let with_thought = json!({
            "candidates": [{
                "content": {
                    "role": "model",
                    "parts": [
                        { "thought": true, "text": "Let me think: {not json}" },
                        { "text": "{\"total\": 12}" }
                    ]
                },
                "finishReason": "STOP"
            }]
        });
        let NodeOutcome::Next { value: output, .. } = parse_response(&with_thought, "m", true)
        else {
            panic!("expected next");
        };
        let out = serde_json::to_value(&output).unwrap();
        assert_eq!(out["text"], "{\"total\": 12}");
        assert_eq!(out["parsed"], json!({ "total": 12 }));
    }
}
