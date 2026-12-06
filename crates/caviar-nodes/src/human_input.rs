//! Generic `human_input` (Human Intervention) node: pauses a workflow job durably
//! in `waiting_input` status until an operator opens any provided links, uploads
//! requested files (e.g. a portal-downloaded PDF invoice), and/or fills form fields.

use std::sync::Arc;

use async_trait::async_trait;
use caviar_core::{NodeContext, NodeHandler, NodeOutcome};
use caviar_protocol::{
    ConfigFieldSchema, ConfigFieldType, HumanInputField, HumanInputLink, HumanInputRequest,
    NodeTypeDescriptor, OutputFieldSchema,
};
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};

use crate::telegram_sender::TelegramSenderNode;

/// Node type identifier for human-in-the-loop pause/resume steps.
pub const NODE_ID: &str = "human_input";

#[derive(Debug, Deserialize)]
struct HumanInputStepConfig {
    title: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    links: Vec<HumanInputLink>,
    #[serde(default)]
    accept_file: bool,
    #[serde(default)]
    accepted_extensions: Vec<String>,
    #[serde(default)]
    fields: Vec<HumanInputField>,
    #[serde(default)]
    notify_telegram: bool,
}

/// Stateless [`NodeHandler`] that transitions a job into `waiting_input`.
#[derive(Clone, Default)]
pub struct HumanInputNode {
    telegram: Option<Arc<TelegramSenderNode>>,
}

impl HumanInputNode {
    /// Creates a [`HumanInputNode`] with an optional Telegram notifier for reminders.
    #[must_use]
    pub fn new(telegram: Option<Arc<TelegramSenderNode>>) -> Self {
        Self { telegram }
    }
}

#[async_trait]
impl NodeHandler for HumanInputNode {
    fn descriptor(&self) -> NodeTypeDescriptor {
        NodeTypeDescriptor {
            type_id: NODE_ID.to_string(),
            display_name: "Human Intervention".to_string(),
            description: "Pauses the workflow in Action Needed until you upload a file and/or submit form fields."
                .to_string(),
            config_schema: vec![
                ConfigFieldSchema {
                    key: "title".to_string(),
                    label: "Prompt Title".to_string(),
                    field_type: ConfigFieldType::String,
                    required: true,
                    supports_templates: true,
                    default_value: Some(json!("Action needed: {{ trigger.subject }}")),
                    description: "Short headline shown on the Action Needed card.".to_string(),
                },
                ConfigFieldSchema {
                    key: "message".to_string(),
                    label: "Instructions".to_string(),
                    field_type: ConfigFieldType::Multiline,
                    required: false,
                    supports_templates: true,
                    default_value: Some(json!(
                        "Open the portal link below, download the invoice PDF, and upload it to resume the workflow."
                    )),
                    description: "Detailed instructions shown to the operator.".to_string(),
                },
                ConfigFieldSchema {
                    key: "links".to_string(),
                    label: "Clickable Links (JSON array)".to_string(),
                    field_type: ConfigFieldType::Json,
                    required: false,
                    supports_templates: true,
                    default_value: Some(json!([
                        { "label": "Open Invoice Portal", "url": "{{ steps.triage.portal_url | default(\"\") }}" }
                    ])),
                    description: "Array of { label, url } objects; entries with empty URLs are automatically omitted."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "accept_file".to_string(),
                    label: "Accept File Upload".to_string(),
                    field_type: ConfigFieldType::Boolean,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!(true)),
                    description: "Show a file upload picker and save uploaded file(s) into the job workspace."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "accepted_extensions".to_string(),
                    label: "Accepted File Extensions (JSON array)".to_string(),
                    field_type: ConfigFieldType::Json,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!([".pdf"])),
                    description: "Optional file extension hints for the upload input (e.g. [\".pdf\", \".png\"])."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "fields".to_string(),
                    label: "Form Fields (JSON array)".to_string(),
                    field_type: ConfigFieldType::Json,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!([])),
                    description: "Optional array of { key, label, field_type, required, placeholder } inputs."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "notify_telegram".to_string(),
                    label: "Send Telegram Ping".to_string(),
                    field_type: ConfigFieldType::Boolean,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!(true)),
                    description: "Send a Telegram notification when this workflow pauses waiting for your action."
                        .to_string(),
                },
            ],
            outputs_schema: vec![
                OutputFieldSchema {
                    key: "files".to_string(),
                    description: "Array of uploaded filenames saved into the job workspace."
                        .to_string(),
                },
                OutputFieldSchema {
                    key: "fields".to_string(),
                    description: "Object containing submitted form field key/value pairs."
                        .to_string(),
                },
                OutputFieldSchema {
                    key: "submitted_at_ms".to_string(),
                    description: "Unix epoch milliseconds when the operator submitted input."
                        .to_string(),
                },
            ],
        }
    }

    async fn execute(&self, ctx: &NodeContext, config: &JsonValue) -> NodeOutcome {
        let step_cfg: HumanInputStepConfig = match serde_json::from_value(config.clone()) {
            Ok(cfg) => cfg,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: format!("invalid human_input config: {err}"),
                };
            }
        };

        let title = step_cfg.title.trim().to_string();
        if title.is_empty() {
            return NodeOutcome::FailPermanent {
                reason: "human_input requires a non-empty 'title'".to_string(),
            };
        }

        // Filter out links whose templated URL resolved to an empty string.
        let links: Vec<HumanInputLink> = step_cfg
            .links
            .into_iter()
            .filter(|l| !l.url.trim().is_empty())
            .collect();

        let request = HumanInputRequest {
            title: title.clone(),
            message: step_cfg.message.trim().to_string(),
            links: links.clone(),
            accept_file: step_cfg.accept_file,
            accepted_extensions: step_cfg.accepted_extensions,
            fields: step_cfg.fields,
        };

        // Optional best-effort Telegram notification so the operator knows action is needed.
        if step_cfg.notify_telegram
            && let Some(tg) = &self.telegram
        {
            let mut text = format!(
                "<b>Action Needed: {}</b>\nWorkflow: {}",
                escape_html(&title),
                escape_html(&ctx.workflow_name)
            );
            if !request.message.is_empty() {
                text.push_str(&format!("\n{}", escape_html(&request.message)));
            }
            for link in &links {
                text.push_str(&format!(
                    "\n• <a href=\"{}\">{}</a>",
                    escape_html(&link.url),
                    escape_html(&link.label)
                ));
            }
            let _ =
                NodeHandler::execute(tg.as_ref(), ctx, &json!({ "format": "html", "text": text }))
                    .await;
        }

        let request_json = match serde_json::to_value(&request) {
            Ok(val) => val,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: format!("failed to serialize human_input request: {err}"),
                };
            }
        };

        NodeOutcome::WaitForInput {
            request: request_json,
        }
    }
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use caviar_core::WorkspaceManager;
    use caviar_protocol::JobId;
    use tempfile::TempDir;

    #[tokio::test]
    async fn produces_wait_for_input_and_filters_empty_links() {
        let temp = TempDir::new().expect("temp dir");
        let workspaces = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let workspace = workspaces.open(job_id).await.expect("open workspace");

        let ctx = NodeContext {
            job_id,
            topic: "invoices".to_string(),
            workflow_name: "Invoices".to_string(),
            step_index: 1,
            attempt: 0,
            metadata: json!({}),
            workspace,
        };

        let outcome = HumanInputNode::new(None)
            .execute(
                &ctx,
                &json!({
                    "title": "Upload EDP Invoice",
                    "message": "Download PDF from link",
                    "links": [
                        { "label": "Portal", "url": "https://edp.pt/bill/1" },
                        { "label": "Empty", "url": "   " }
                    ],
                    "accept_file": true,
                    "accepted_extensions": [".pdf"],
                    "notify_telegram": false
                }),
            )
            .await;

        let NodeOutcome::WaitForInput { request } = outcome else {
            panic!("expected WaitForInput, got {outcome:?}");
        };
        let parsed: HumanInputRequest = serde_json::from_value(request).expect("parse request");
        assert_eq!(parsed.title, "Upload EDP Invoice");
        assert_eq!(parsed.links.len(), 1);
        assert_eq!(parsed.links[0].url, "https://edp.pt/bill/1");
        assert!(parsed.accept_file);
    }
}
