//! Generic `cleanup` node: gathers execution summary metadata, deletes the
//! per-job workspace directory idempotently, and returns [`NodeOutcome::Complete`].

use std::time::Duration;

use async_trait::async_trait;
use caviar_core::{Node, NodeContext, NodeHandler, NodeOutcome};
use caviar_protocol::{ConfigFieldSchema, ConfigFieldType, NodeTypeDescriptor, OutputFieldSchema};
use serde_json::{Map, Value as JsonValue, json};

use crate::ev_invoice_extractor::{MESSAGE_FILE, NotificationMessage};
use crate::telegram_sender::{TELEGRAM_RESULT_FILE, TelegramDeliveryResult};

/// Node identifier for the cleanup node.
pub const NODE_ID: &str = "cleanup";

/// Workflow node that deletes the job workspace and signals completion with summary data.
#[derive(Debug, Default, Clone, Copy)]
pub struct CleanupNode;

#[async_trait]
impl Node for CleanupNode {
    fn id(&self) -> &str {
        NODE_ID
    }

    async fn execute(&self, ctx: &NodeContext) -> NodeOutcome {
        let mut summary_map = Map::new();

        if let Ok(message) = ctx
            .workspace
            .read_json::<NotificationMessage>(MESSAGE_FILE)
            .await
        {
            if let JsonValue::Object(map) = message.summary {
                summary_map.extend(map);
            } else {
                summary_map.insert("summary".to_string(), message.summary);
            }
        }

        if let Ok(delivery) = ctx
            .workspace
            .read_json::<TelegramDeliveryResult>(TELEGRAM_RESULT_FILE)
            .await
        {
            summary_map.insert(
                "telegram_message_id".to_string(),
                JsonValue::from(delivery.message_id),
            );
        }

        if let Err(err) = ctx.delete_workspace().await {
            return NodeOutcome::Retry {
                reason: format!("failed to remove workspace directory: {err}"),
                after: Some(Duration::from_secs(5)),
            };
        }

        NodeOutcome::Complete {
            summary: JsonValue::Object(summary_map),
        }
    }
}

#[async_trait]
impl NodeHandler for CleanupNode {
    fn descriptor(&self) -> NodeTypeDescriptor {
        NodeTypeDescriptor {
            type_id: NODE_ID.to_string(),
            display_name: "Cleanup Workspace".to_string(),
            description: "Records a summary in job history and deletes the job workspace directory idempotently."
                .to_string(),
            config_schema: vec![ConfigFieldSchema {
                key: "summary".to_string(),
                label: "History Summary (JSON)".to_string(),
                field_type: ConfigFieldType::Json,
                required: false,
                supports_templates: true,
                default_value: Some(json!({})),
                description:
                    "Structured summary object stored in job_history; if omitted, all step outputs are collected."
                        .to_string(),
            }],
            outputs_schema: vec![OutputFieldSchema {
                key: "cleaned".to_string(),
                description: "Always true once workspace is removed.".to_string(),
            }],
        }
    }

    async fn execute(&self, ctx: &NodeContext, config: &JsonValue) -> NodeOutcome {
        let summary = match config.get("summary") {
            Some(val) if !val.is_null() && val != &json!({}) => val.clone(),
            _ => {
                // Default: gather all persisted step outputs into a summary object.
                let mut map = Map::new();
                if let Ok(steps) = ctx.workspace.read_all_step_outputs().await {
                    for (step_id, val) in steps {
                        map.insert(step_id, val);
                    }
                }
                JsonValue::Object(map)
            }
        };

        if let Err(err) = ctx.delete_workspace().await {
            return NodeOutcome::Retry {
                reason: format!("failed to remove workspace directory: {err}"),
                after: Some(Duration::from_secs(5)),
            };
        }

        NodeOutcome::Complete { summary }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use caviar_core::WorkspaceManager;
    use caviar_protocol::JobId;
    use serde_json::json;
    use tempfile::TempDir;

    #[tokio::test]
    async fn collects_summary_deletes_workspace_and_is_idempotent() {
        let temp = TempDir::new().expect("temp dir");
        let workspaces = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let workspace = workspaces.open(job_id).await.expect("open workspace");

        workspace
            .write_json(
                MESSAGE_FILE,
                &NotificationMessage {
                    format: "html".to_string(),
                    text: "Amount: 10.00 EUR".to_string(),
                    summary: json!({ "amount": "10.00", "currency": "EUR" }),
                },
            )
            .await
            .unwrap();
        workspace
            .write_json(
                TELEGRAM_RESULT_FILE,
                &TelegramDeliveryResult { message_id: 99 },
            )
            .await
            .unwrap();

        let ctx = NodeContext {
            job_id,
            topic: "ev_charging_invoice".to_string(),
            workflow_name: "ev_charging_invoice".to_string(),
            step_index: 3,
            attempt: 0,
            metadata: json!({}),
            workspace: workspace.clone(),
        };

        let outcome = Node::execute(&CleanupNode, &ctx).await;
        assert_eq!(
            outcome,
            NodeOutcome::Complete {
                summary: json!({
                    "amount": "10.00",
                    "currency": "EUR",
                    "telegram_message_id": 99
                })
            }
        );
        assert!(!workspace.path().exists());

        // Idempotent on retry when directory is already gone
        let second = Node::execute(&CleanupNode, &ctx).await;
        assert_eq!(second, NodeOutcome::Complete { summary: json!({}) });
    }
}
