//! Generic `telegram_sender` node: reads `message.json` and sends it via the
//! Telegram Bot API with retry semantics for network errors, `5xx`, and `429`.

use std::time::Duration;

use async_trait::async_trait;
use caviar_core::{Node, NodeContext, NodeOutcome};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ev_invoice_extractor::{MESSAGE_FILE, NotificationMessage};

/// Node identifier for the Telegram sender node.
pub const NODE_ID: &str = "telegram_sender";

/// Workspace file storing the delivery result from Telegram.
pub const TELEGRAM_RESULT_FILE: &str = "telegram_result.json";

/// Configuration for [`TelegramSenderNode`], deserialized from `nodes.telegram_sender`
/// with credentials supplied via `CAVIAR_TELEGRAM_BOT_TOKEN` and `CAVIAR_TELEGRAM_CHAT_ID`.
#[derive(Clone, Serialize, Deserialize)]
pub struct TelegramSenderConfig {
    #[serde(default = "default_api_base_url")]
    pub api_base_url: String,
    #[serde(default)]
    pub bot_token: String,
    #[serde(default)]
    pub chat_id: String,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

impl std::fmt::Debug for TelegramSenderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TelegramSenderConfig")
            .field("api_base_url", &self.api_base_url)
            .field("bot_token", &"<redacted>")
            .field("chat_id", &self.chat_id)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

impl Default for TelegramSenderConfig {
    fn default() -> Self {
        Self {
            api_base_url: default_api_base_url(),
            bot_token: String::new(),
            chat_id: String::new(),
            timeout_secs: default_timeout_secs(),
        }
    }
}

fn default_api_base_url() -> String {
    "https://api.telegram.org".to_string()
}

const fn default_timeout_secs() -> u64 {
    15
}

/// Errors produced when building [`TelegramSenderNode`].
#[derive(Debug, Error)]
pub enum TelegramClientError {
    #[error("failed to construct HTTP client: {0}")]
    BuildClient(#[from] reqwest::Error),
}

/// Result written to `telegram_result.json` after a successful `sendMessage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramDeliveryResult {
    pub message_id: i64,
}

#[derive(Debug, Serialize)]
struct SendMessageRequest<'a> {
    chat_id: &'a str,
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    parse_mode: Option<&'a str>,
}

#[derive(Debug, Deserialize)]
struct TelegramApiResponse {
    ok: bool,
    result: Option<TelegramMessageRef>,
    description: Option<String>,
    parameters: Option<TelegramResponseParameters>,
}

#[derive(Debug, Deserialize)]
struct TelegramMessageRef {
    message_id: i64,
}

#[derive(Debug, Deserialize)]
struct TelegramResponseParameters {
    retry_after: Option<u64>,
}

/// Workflow node that delivers `message.json` to a Telegram chat via Bot API.
pub struct TelegramSenderNode {
    client: reqwest::Client,
    config: TelegramSenderConfig,
}

impl TelegramSenderNode {
    /// Builds a [`TelegramSenderNode`] with an HTTP client configured with timeout.
    pub fn from_config(config: TelegramSenderConfig) -> Result<Self, TelegramClientError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(config.timeout_secs.max(1)))
            .build()?;
        Ok(Self { client, config })
    }
}

#[async_trait]
impl Node for TelegramSenderNode {
    fn id(&self) -> &str {
        NODE_ID
    }

    async fn execute(&self, ctx: &NodeContext) -> NodeOutcome {
        if self.config.bot_token.trim().is_empty() || self.config.chat_id.trim().is_empty() {
            return NodeOutcome::FailPermanent {
                reason: "telegram bot_token or chat_id is not configured".to_string(),
            };
        }

        let message: NotificationMessage = match ctx.workspace.read_json(MESSAGE_FILE).await {
            Ok(msg) => msg,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: format!("failed to read '{MESSAGE_FILE}': {err}"),
                };
            }
        };

        let parse_mode = match message.format.to_ascii_lowercase().as_str() {
            "html" => Some("HTML"),
            "markdown" | "markdownv2" => Some("MarkdownV2"),
            _ => None,
        };

        let base = self.config.api_base_url.trim_end_matches('/');
        let url = format!("{base}/bot{}/sendMessage", self.config.bot_token);
        let payload = SendMessageRequest {
            chat_id: &self.config.chat_id,
            text: &message.text,
            parse_mode,
        };

        let response = match self.client.post(&url).json(&payload).send().await {
            Ok(resp) => resp,
            Err(err) => {
                return NodeOutcome::Retry {
                    reason: format!("telegram network/timeout error: {err}"),
                    after: None,
                };
            }
        };

        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let parsed: Option<TelegramApiResponse> = serde_json::from_str(&body).ok();

        if status.is_success() {
            if let Some(resp) = &parsed
                && !resp.ok
            {
                let description = resp
                    .description
                    .clone()
                    .unwrap_or_else(|| "telegram returned ok=false".to_string());
                return NodeOutcome::FailPermanent {
                    reason: format!("telegram rejected request: {description}"),
                };
            }

            let message_id = parsed
                .as_ref()
                .and_then(|r| r.result.as_ref())
                .map_or(0, |r| r.message_id);

            if let Err(err) = ctx
                .workspace
                .write_json(TELEGRAM_RESULT_FILE, &TelegramDeliveryResult { message_id })
                .await
            {
                return NodeOutcome::Retry {
                    reason: format!("failed to persist telegram result: {err}"),
                    after: Some(Duration::from_secs(1)),
                };
            }

            return NodeOutcome::Continue;
        }

        let description = parsed
            .as_ref()
            .and_then(|r| r.description.clone())
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| body.clone());

        if status == StatusCode::TOO_MANY_REQUESTS {
            let retry_after = parsed
                .as_ref()
                .and_then(|r| r.parameters.as_ref())
                .and_then(|p| p.retry_after)
                .map(Duration::from_secs);

            return NodeOutcome::Retry {
                reason: format!("telegram rate limited (429): {description}"),
                after: retry_after,
            };
        }

        if status.is_server_error() {
            return NodeOutcome::Retry {
                reason: format!("telegram server error ({}): {description}", status.as_u16()),
                after: None,
            };
        }

        // 400, 401, 403, 404 etc. are non-recoverable without operator intervention.
        NodeOutcome::FailPermanent {
            reason: format!(
                "telegram rejected request ({}): {description}",
                status.as_u16()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use caviar_core::WorkspaceManager;
    use caviar_protocol::JobId;
    use serde_json::json;
    use tempfile::TempDir;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn setup_workspace_with_message() -> (TempDir, NodeContext) {
        let temp = TempDir::new().expect("temp dir");
        let workspaces = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let workspace = workspaces.open(job_id).await.expect("open workspace");
        workspace
            .write_json(
                MESSAGE_FILE,
                &NotificationMessage {
                    format: "html".to_string(),
                    text: "<b>12.45 EUR</b>".to_string(),
                    summary: json!({ "amount": "12.45" }),
                },
            )
            .await
            .unwrap();

        let ctx = NodeContext {
            job_id,
            topic: "ev_charging_invoice".to_string(),
            workflow_name: "ev_charging_invoice".to_string(),
            step_index: 2,
            attempt: 0,
            metadata: json!({}),
            workspace,
        };
        (temp, ctx)
    }

    #[tokio::test]
    async fn sends_message_and_persists_message_id() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/botTEST_TOKEN/sendMessage"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ok": true,
                "result": { "message_id": 4242 }
            })))
            .expect(1)
            .mount(&server)
            .await;

        let (_temp, ctx) = setup_workspace_with_message().await;
        let node = TelegramSenderNode::from_config(TelegramSenderConfig {
            api_base_url: server.uri(),
            bot_token: "TEST_TOKEN".to_string(),
            chat_id: "123456".to_string(),
            timeout_secs: 5,
        })
        .unwrap();

        assert_eq!(node.execute(&ctx).await, NodeOutcome::Continue);
        let result: TelegramDeliveryResult = ctx
            .workspace
            .read_json(TELEGRAM_RESULT_FILE)
            .await
            .expect("read telegram result");
        assert_eq!(result.message_id, 4242);
    }

    #[tokio::test]
    async fn handles_429_retry_after_and_5xx_retries_and_401_permanent_failure() {
        let server = MockServer::start().await;

        // 429 with retry_after
        Mock::given(method("POST"))
            .and(path("/botRATE_LIMITED/sendMessage"))
            .respond_with(ResponseTemplate::new(429).set_body_json(json!({
                "ok": false,
                "description": "Too Many Requests: retry after 17",
                "parameters": { "retry_after": 17 }
            })))
            .mount(&server)
            .await;

        // 503 server error
        Mock::given(method("POST"))
            .and(path("/botSERVER_ERR/sendMessage"))
            .respond_with(ResponseTemplate::new(503).set_body_string("upstream unavailable"))
            .mount(&server)
            .await;

        // 401 unauthorized
        Mock::given(method("POST"))
            .and(path("/botBAD_TOKEN/sendMessage"))
            .respond_with(ResponseTemplate::new(401).set_body_json(json!({
                "ok": false,
                "description": "Unauthorized"
            })))
            .mount(&server)
            .await;

        let (_temp, ctx) = setup_workspace_with_message().await;

        let rate_node = TelegramSenderNode::from_config(TelegramSenderConfig {
            api_base_url: server.uri(),
            bot_token: "RATE_LIMITED".to_string(),
            chat_id: "123".to_string(),
            timeout_secs: 5,
        })
        .unwrap();
        assert_eq!(
            rate_node.execute(&ctx).await,
            NodeOutcome::Retry {
                reason: "telegram rate limited (429): Too Many Requests: retry after 17"
                    .to_string(),
                after: Some(Duration::from_secs(17)),
            }
        );

        let err5xx_node = TelegramSenderNode::from_config(TelegramSenderConfig {
            api_base_url: server.uri(),
            bot_token: "SERVER_ERR".to_string(),
            chat_id: "123".to_string(),
            timeout_secs: 5,
        })
        .unwrap();
        assert!(matches!(
            err5xx_node.execute(&ctx).await,
            NodeOutcome::Retry { after: None, .. }
        ));

        let bad_token_node = TelegramSenderNode::from_config(TelegramSenderConfig {
            api_base_url: server.uri(),
            bot_token: "BAD_TOKEN".to_string(),
            chat_id: "123".to_string(),
            timeout_secs: 5,
        })
        .unwrap();
        assert!(matches!(
            bad_token_node.execute(&ctx).await,
            NodeOutcome::FailPermanent { .. }
        ));
    }
}
