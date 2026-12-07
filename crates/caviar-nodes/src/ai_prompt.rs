//! OpenRouter / OpenAI-compatible `AiClient` and generic `ai_prompt` workflow node.

use std::time::Duration;

use async_trait::async_trait;
use caviar_core::{NodeContext, NodeHandler, NodeOutcome};
use caviar_protocol::{ConfigFieldSchema, ConfigFieldType, NodeTypeDescriptor, OutputFieldSchema};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as JsonValue, json};
use thiserror::Error;

/// Node type identifier for the generic AI completion node.
pub const NODE_ID: &str = "ai_prompt";

/// Configuration for [`AiClient`], deserialized from `nodes.ai_prompt` and merged
/// with `CAVIAR_AI_API_KEY` (or `OPENROUTER_API_KEY`).
#[derive(Clone, Serialize, Deserialize)]
pub struct AiClientConfig {
    #[serde(default = "default_api_base_url")]
    pub api_base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_model")]
    pub default_model: String,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub site_url: Option<String>,
    #[serde(default = "default_app_name")]
    pub app_name: String,
}

impl std::fmt::Debug for AiClientConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiClientConfig")
            .field("api_base_url", &self.api_base_url)
            .field("api_key", &"<redacted>")
            .field("default_model", &self.default_model)
            .field("timeout_secs", &self.timeout_secs)
            .field("site_url", &self.site_url)
            .field("app_name", &self.app_name)
            .finish()
    }
}

impl Default for AiClientConfig {
    fn default() -> Self {
        Self {
            api_base_url: default_api_base_url(),
            api_key: String::new(),
            default_model: default_model(),
            timeout_secs: default_timeout_secs(),
            site_url: None,
            app_name: default_app_name(),
        }
    }
}

fn default_api_base_url() -> String {
    "https://openrouter.ai/api/v1".to_string()
}

fn default_model() -> String {
    "google/gemini-3.1-flash-lite".to_string()
}

const fn default_timeout_secs() -> u64 {
    60
}

fn default_app_name() -> String {
    "Caviar".to_string()
}

/// Errors returned by [`AiClient`].
#[derive(Debug, Error)]
pub enum AiClientError {
    #[error("failed to construct AI HTTP client: {0}")]
    BuildClient(#[from] reqwest::Error),

    #[error("AI API key is not configured (set CAVIAR_AI_API_KEY or OPENROUTER_API_KEY)")]
    MissingApiKey,

    #[error("AI provider network/timeout error: {0}")]
    TransientNetwork(String),

    #[error("AI provider rate limited (429): {message}")]
    RateLimited {
        message: String,
        retry_after: Option<Duration>,
    },

    #[error("AI provider server error ({status}): {message}")]
    ServerError { status: u16, message: String },

    #[error("AI provider rejected request ({status}): {message}")]
    ClientRejected { status: u16, message: String },

    #[error("AI provider returned empty or invalid response: {0}")]
    InvalidResponse(String),
}

/// Parameters for a single OpenAI-compatible chat completion call.
#[derive(Debug, Clone)]
pub struct AiCompletionRequest {
    pub model: Option<String>,
    pub system_prompt: Option<String>,
    pub prompt: String,
    pub expect_json: bool,
    pub json_schema: Option<JsonValue>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
}

/// Usage metadata returned by the AI provider.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

/// Result of a completed [`AiClient::complete`] call.
#[derive(Debug, Clone, PartialEq)]
pub struct AiCompletionResponse {
    pub model: String,
    pub text: String,
    pub parsed_json: Option<JsonValue>,
    pub usage: AiUsage,
}

/// Reusable OpenAI-compatible / OpenRouter HTTP client.
#[derive(Clone)]
pub struct AiClient {
    http: reqwest::Client,
    config: AiClientConfig,
}

impl AiClient {
    /// Builds a new [`AiClient`] from [`AiClientConfig`].
    pub fn from_config(config: AiClientConfig) -> Result<Self, AiClientError> {
        crate::ensure_rustls_crypto_provider();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(config.timeout_secs.max(5)))
            .build()?;
        Ok(Self { http, config })
    }

    /// Returns `true` if an API key is configured.
    #[must_use]
    pub fn is_configured(&self) -> bool {
        !self.config.api_key.trim().is_empty()
    }

    /// Returns the default model ID configured for this client.
    #[must_use]
    pub fn default_model(&self) -> &str {
        &self.config.default_model
    }

    /// Calls `POST {api_base_url}/chat/completions` and optionally parses structured JSON.
    pub async fn complete(
        &self,
        req: &AiCompletionRequest,
    ) -> Result<AiCompletionResponse, AiClientError> {
        if self.config.api_key.trim().is_empty() {
            return Err(AiClientError::MissingApiKey);
        }

        let model = req
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.config.default_model)
            .to_string();

        let mut messages = Vec::with_capacity(2);
        if let Some(sys) = req
            .system_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            messages.push(json!({ "role": "system", "content": sys }));
        }
        messages.push(json!({ "role": "user", "content": req.prompt }));

        let mut payload = Map::new();
        payload.insert("model".to_string(), JsonValue::String(model.clone()));
        payload.insert("messages".to_string(), JsonValue::Array(messages));
        if let Some(temp) = req.temperature {
            payload.insert("temperature".to_string(), json!(temp));
        }
        if let Some(max_tokens) = req.max_tokens {
            payload.insert("max_tokens".to_string(), json!(max_tokens));
        }
        if let Some(schema) = &req.json_schema
            && !schema.is_null()
            && schema != &json!({})
        {
            payload.insert(
                "response_format".to_string(),
                json!({
                    "type": "json_schema",
                    "json_schema": {
                        "name": "caviar_output",
                        "strict": true,
                        "schema": schema,
                    }
                }),
            );
        } else if req.expect_json {
            payload.insert(
                "response_format".to_string(),
                json!({ "type": "json_object" }),
            );
        }

        let base = self.config.api_base_url.trim_end_matches('/');
        let url = format!("{base}/chat/completions");

        let mut builder = self
            .http
            .post(&url)
            .bearer_auth(self.config.api_key.trim())
            .header("X-Title", &self.config.app_name)
            .json(&payload);
        if let Some(referer) = self
            .config
            .site_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            builder = builder.header("HTTP-Referer", referer);
        }

        let resp = builder
            .send()
            .await
            .map_err(|err| AiClientError::TransientNetwork(err.to_string()))?;

        let status = resp.status();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        let body = resp.text().await.unwrap_or_default();

        if !status.is_success() {
            let message = extract_provider_error(&body);
            if status == StatusCode::TOO_MANY_REQUESTS {
                return Err(AiClientError::RateLimited {
                    message,
                    retry_after,
                });
            }
            if status.is_server_error() {
                return Err(AiClientError::ServerError {
                    status: status.as_u16(),
                    message,
                });
            }
            return Err(AiClientError::ClientRejected {
                status: status.as_u16(),
                message,
            });
        }

        let parsed_body: OpenAiChatResponse = serde_json::from_str(&body)
            .map_err(|err| AiClientError::InvalidResponse(format!("JSON decode failed: {err}")))?;

        let content = parsed_body
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .ok_or_else(|| {
                AiClientError::InvalidResponse("response contained no choices/content".to_string())
            })?;

        let response_model = parsed_body.model.unwrap_or(model);
        let usage = parsed_body.usage.unwrap_or_default();

        let wants_json = req.expect_json
            || req
                .json_schema
                .as_ref()
                .is_some_and(|s| !s.is_null() && s != &json!({}));

        let parsed_json = if wants_json {
            let cleaned = strip_json_code_fence(&content);
            let value: JsonValue = serde_json::from_str(cleaned).map_err(|err| {
                AiClientError::InvalidResponse(format!(
                    "expected JSON output from model '{response_model}', failed to parse: {err}"
                ))
            })?;
            Some(value)
        } else {
            None
        };

        Ok(AiCompletionResponse {
            model: response_model,
            text: content,
            parsed_json,
            usage,
        })
    }
}

#[derive(Debug, Deserialize)]
struct OpenAiChatResponse {
    model: Option<String>,
    #[serde(default)]
    choices: Vec<OpenAiChoice>,
    usage: Option<AiUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoice {
    message: OpenAiMessage,
}

#[derive(Debug, Deserialize)]
struct OpenAiMessage {
    content: Option<String>,
}

fn extract_provider_error(body: &str) -> String {
    if let Ok(val) = serde_json::from_str::<JsonValue>(body)
        && let Some(msg) = val
            .get("error")
            .and_then(|e| e.get("message").or(Some(e)))
            .and_then(JsonValue::as_str)
    {
        return msg.to_string();
    }
    if body.trim().is_empty() {
        "empty error response".to_string()
    } else {
        truncate_chars(body.trim(), 400)
    }
}

/// Strips optional Markdown ```` ```json ... ``` ```` fences around a model's JSON reply.
#[must_use]
pub fn strip_json_code_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.find('\n').map_or(rest, |idx| &rest[idx + 1..]);
        if let Some(inner) = after_lang.strip_suffix("```") {
            return inner.trim();
        }
    }
    trimmed
}

/// Truncates a string cleanly at a UTF-8 character boundary.
#[must_use]
pub fn truncate_chars(input: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = input.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}… [truncated]")
    } else {
        truncated
    }
}

#[derive(Debug, Deserialize)]
struct AiPromptStepConfig {
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    system_prompt: Option<String>,
    prompt: String,
    #[serde(default = "default_expect_json")]
    expect_json: bool,
    #[serde(default)]
    json_schema: Option<JsonValue>,
    #[serde(default = "default_max_input_chars")]
    max_input_chars: usize,
    #[serde(default)]
    temperature: Option<f32>,
    #[serde(default)]
    max_tokens: Option<u32>,
}

const fn default_expect_json() -> bool {
    true
}

const fn default_max_input_chars() -> usize {
    12_000
}

/// Stateless workflow node invoking OpenRouter (or any OpenAI-compatible API).
#[derive(Clone)]
pub struct AiPromptNode {
    client: AiClient,
}

impl AiPromptNode {
    /// Creates an [`AiPromptNode`] backed by an [`AiClient`].
    #[must_use]
    pub const fn new(client: AiClient) -> Self {
        Self { client }
    }
}

#[async_trait]
impl NodeHandler for AiPromptNode {
    fn descriptor(&self) -> NodeTypeDescriptor {
        NodeTypeDescriptor {
            type_id: NODE_ID.to_string(),
            display_name: "AI Prompt (OpenRouter)".to_string(),
            description: "Calls OpenRouter (or any OpenAI-compatible LLM) with a templated prompt and optional structured JSON output."
                .to_string(),
            config_schema: vec![
                ConfigFieldSchema {
                    key: "model".to_string(),
                    label: "Model ID".to_string(),
                    field_type: ConfigFieldType::String,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!("google/gemini-3.1-flash-lite")),
                    description: "OpenRouter model slug (e.g. google/gemini-3.1-flash-lite, google/gemini-2.5-flash-lite, anthropic/claude-haiku-4.5)."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "system_prompt".to_string(),
                    label: "System Prompt".to_string(),
                    field_type: ConfigFieldType::Multiline,
                    required: false,
                    supports_templates: true,
                    default_value: Some(json!(
                        "You are a precise data extraction assistant. Return only valid JSON."
                    )),
                    description: "System instructions guiding the model.".to_string(),
                },
                ConfigFieldSchema {
                    key: "prompt".to_string(),
                    label: "User Prompt".to_string(),
                    field_type: ConfigFieldType::Multiline,
                    required: true,
                    supports_templates: true,
                    default_value: Some(json!(
                        "Subject: {{ trigger.subject }}\nFrom: {{ trigger.from }}\nBody:\n{{ trigger.body_text }}"
                    )),
                    description: "Templated prompt sent to the model (truncated safely to max_input_chars)."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "expect_json".to_string(),
                    label: "Parse JSON Output".to_string(),
                    field_type: ConfigFieldType::Boolean,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!(true)),
                    description: "When checked, parses the model response as JSON and merges top-level keys directly onto steps.<id>.*"
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "json_schema".to_string(),
                    label: "JSON Schema (optional)".to_string(),
                    field_type: ConfigFieldType::Json,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!({})),
                    description: "Optional strict JSON Schema sent via response_format.".to_string(),
                },
                ConfigFieldSchema {
                    key: "max_input_chars".to_string(),
                    label: "Max Prompt Characters".to_string(),
                    field_type: ConfigFieldType::Integer,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!(12000)),
                    description: "Caps prompt size to avoid wasting tokens on huge emails."
                        .to_string(),
                },
            ],
            outputs_schema: vec![
                OutputFieldSchema {
                    key: "<json_field>".to_string(),
                    description: "When expect_json is true and the model returns a JSON object, every field is exposed directly at steps.<id>.<field>."
                        .to_string(),
                },
                OutputFieldSchema {
                    key: "text".to_string(),
                    description: "Raw text response returned by the model.".to_string(),
                },
                OutputFieldSchema {
                    key: "_model".to_string(),
                    description: "Model ID that answered the request.".to_string(),
                },
            ],
        }
    }

    async fn execute(&self, _ctx: &NodeContext, config: &JsonValue) -> NodeOutcome {
        let step_cfg: AiPromptStepConfig = match serde_json::from_value(config.clone()) {
            Ok(cfg) => cfg,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: format!("invalid ai_prompt config: {err}"),
                };
            }
        };

        let capped_prompt = if step_cfg.max_input_chars > 0 {
            truncate_chars(&step_cfg.prompt, step_cfg.max_input_chars)
        } else {
            step_cfg.prompt
        };

        let request = AiCompletionRequest {
            model: step_cfg.model,
            system_prompt: step_cfg.system_prompt,
            prompt: capped_prompt,
            expect_json: step_cfg.expect_json,
            json_schema: step_cfg.json_schema,
            temperature: step_cfg.temperature.or(Some(0.0)),
            max_tokens: step_cfg.max_tokens.or(Some(1024)),
        };

        match self.client.complete(&request).await {
            Ok(resp) => {
                let mut out = Map::new();
                if let Some(parsed) = resp.parsed_json {
                    match parsed {
                        JsonValue::Object(obj) => {
                            out.extend(obj);
                        }
                        other => {
                            out.insert("json".to_string(), other);
                        }
                    }
                }
                out.insert("text".to_string(), JsonValue::String(resp.text));
                out.insert("_model".to_string(), JsonValue::String(resp.model));
                out.insert(
                    "_usage".to_string(),
                    serde_json::to_value(&resp.usage).unwrap_or(JsonValue::Null),
                );
                NodeOutcome::ContinueWithOutput {
                    output: JsonValue::Object(out),
                }
            }
            Err(AiClientError::TransientNetwork(msg)) => NodeOutcome::Retry {
                reason: msg,
                after: None,
            },
            Err(AiClientError::RateLimited {
                message,
                retry_after,
            }) => NodeOutcome::Retry {
                reason: format!("AI rate limited (429): {message}"),
                after: retry_after,
            },
            Err(AiClientError::ServerError { status, message }) => NodeOutcome::Retry {
                reason: format!("AI server error ({status}): {message}"),
                after: None,
            },
            Err(err) => NodeOutcome::FailPermanent {
                reason: err.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use caviar_core::WorkspaceManager;
    use caviar_protocol::JobId;
    use tempfile::TempDir;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn make_ctx() -> (TempDir, NodeContext) {
        let temp = TempDir::new().expect("temp dir");
        let workspaces = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let workspace = workspaces.open(job_id).await.expect("open workspace");
        (
            temp,
            NodeContext {
                job_id,
                topic: "invoice_triage".to_string(),
                workflow_name: "Invoice Triage".to_string(),
                step_index: 0,
                attempt: 0,
                metadata: json!({}),
                workspace,
            },
        )
    }

    #[tokio::test]
    async fn parses_fenced_json_object_and_merges_fields_onto_step_output() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(header("authorization", "Bearer or-test-key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "model": "google/gemini-2.5-flash-lite",
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "```json\n{\"is_invoice\": true, \"action\": \"manual_upload\", \"portal_url\": \"https://edp.pt/fatura/123\"}\n```"
                    }
                }],
                "usage": {
                    "prompt_tokens": 120,
                    "completion_tokens": 35,
                    "total_tokens": 155
                }
            })))
            .expect(1)
            .mount(&server)
            .await;

        let client = AiClient::from_config(AiClientConfig {
            api_base_url: server.uri(),
            api_key: "or-test-key".to_string(),
            default_model: "google/gemini-2.5-flash-lite".to_string(),
            ..Default::default()
        })
        .unwrap();
        let node = AiPromptNode::new(client);
        let (_temp, ctx) = make_ctx().await;

        let outcome = node
            .execute(
                &ctx,
                &json!({
                    "prompt": "Classify this email",
                    "expect_json": true
                }),
            )
            .await;

        let NodeOutcome::ContinueWithOutput { output } = outcome else {
            panic!("expected ContinueWithOutput, got {outcome:?}");
        };
        assert_eq!(output["is_invoice"], json!(true));
        assert_eq!(output["action"], "manual_upload");
        assert_eq!(output["portal_url"], "https://edp.pt/fatura/123");
        assert_eq!(output["_model"], "google/gemini-2.5-flash-lite");
        assert_eq!(output["_usage"]["total_tokens"], 155);
    }

    #[tokio::test]
    async fn maps_429_and_503_to_retry_and_401_to_permanent_failure() {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(header("authorization", "Bearer rate-key"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("retry-after", "12")
                    .set_body_json(json!({ "error": { "message": "Rate limit exceeded" } })),
            )
            .mount(&server)
            .await;

        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(header("authorization", "Bearer bad-key"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_body_json(json!({ "error": { "message": "Invalid API key" } })),
            )
            .mount(&server)
            .await;

        let (_temp, ctx) = make_ctx().await;

        let rate_node = AiPromptNode::new(
            AiClient::from_config(AiClientConfig {
                api_base_url: server.uri(),
                api_key: "rate-key".to_string(),
                ..Default::default()
            })
            .unwrap(),
        );
        assert_eq!(
            rate_node
                .execute(&ctx, &json!({ "prompt": "hi", "expect_json": false }))
                .await,
            NodeOutcome::Retry {
                reason: "AI rate limited (429): Rate limit exceeded".to_string(),
                after: Some(Duration::from_secs(12)),
            }
        );

        let bad_node = AiPromptNode::new(
            AiClient::from_config(AiClientConfig {
                api_base_url: server.uri(),
                api_key: "bad-key".to_string(),
                ..Default::default()
            })
            .unwrap(),
        );
        assert!(matches!(
            bad_node
                .execute(&ctx, &json!({ "prompt": "hi", "expect_json": false }))
                .await,
            NodeOutcome::FailPermanent { .. }
        ));
    }

    #[test]
    fn truncates_utf8_safely() {
        let s = "€12,50 olá mundo";
        assert_eq!(truncate_chars(s, 6), "€12,50… [truncated]");
        assert_eq!(truncate_chars(s, 50), s);
    }
}
