//! Generic `regex_extractor` node: extracts named fields from any templated text
//! using regular expressions and emits them as structured JSON output.

use std::collections::BTreeMap;

use async_trait::async_trait;
use caviar_core::{NodeContext, NodeHandler, NodeOutcome};
use caviar_protocol::{ConfigFieldSchema, ConfigFieldType, NodeTypeDescriptor, OutputFieldSchema};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as JsonValue, json};

/// Node type identifier for the generic regex extractor.
pub const NODE_ID: &str = "regex_extractor";

/// Configuration for a single extracted field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RegexFieldSpec {
    /// Shorthand: a raw regex string (treated as optional, no decimal normalization).
    Pattern(String),
    /// Full field specification.
    Detailed {
        regex: String,
        #[serde(default)]
        required: bool,
        #[serde(default)]
        normalize_decimal: bool,
        #[serde(default)]
        default: Option<JsonValue>,
    },
}

impl RegexFieldSpec {
    fn regex_str(&self) -> &str {
        match self {
            Self::Pattern(pat) => pat,
            Self::Detailed { regex, .. } => regex,
        }
    }

    fn is_required(&self) -> bool {
        match self {
            Self::Pattern(_) => false,
            Self::Detailed { required, .. } => *required,
        }
    }

    fn normalize_decimal(&self) -> bool {
        match self {
            Self::Pattern(_) => false,
            Self::Detailed {
                normalize_decimal, ..
            } => *normalize_decimal,
        }
    }

    fn default_value(&self) -> Option<&JsonValue> {
        match self {
            Self::Pattern(_) => None,
            Self::Detailed { default, .. } => default.as_ref(),
        }
    }
}

/// Resolved step configuration accepted by [`RegexExtractorHandler`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegexExtractorStepConfig {
    pub input_text: String,
    pub fields: BTreeMap<String, RegexFieldSpec>,
}

/// Stateless [`NodeHandler`] that extracts named fields from text via regular expressions.
#[derive(Debug, Default, Clone, Copy)]
pub struct RegexExtractorHandler;

#[async_trait]
impl NodeHandler for RegexExtractorHandler {
    fn descriptor(&self) -> NodeTypeDescriptor {
        NodeTypeDescriptor {
            type_id: NODE_ID.to_string(),
            display_name: "Regex Extractor".to_string(),
            description: "Extracts named fields from text using regular expressions.".to_string(),
            config_schema: vec![
                ConfigFieldSchema {
                    key: "input_text".to_string(),
                    label: "Input Text".to_string(),
                    field_type: ConfigFieldType::Multiline,
                    required: true,
                    supports_templates: true,
                    default_value: Some(json!("{{ trigger.body_text }}")),
                    description: "Text to run the extraction patterns against (e.g. {{ trigger.body_text }}).".to_string(),
                },
                ConfigFieldSchema {
                    key: "fields".to_string(),
                    label: "Extraction Fields (JSON)".to_string(),
                    field_type: ConfigFieldType::Json,
                    required: true,
                    supports_templates: false,
                    default_value: Some(json!({
                        "amount": {
                            "regex": "(?i)total[^\\d]*(\\d+[.,]\\d{2})",
                            "required": true,
                            "normalize_decimal": true
                        }
                    })),
                    description: "Map of output field name to { regex, required, normalize_decimal, default } (or a shorthand regex string).".to_string(),
                },
            ],
            outputs_schema: vec![
                OutputFieldSchema {
                    key: "<field_name>".to_string(),
                    description: "Each configured field key extracted from input_text (capture group 1 if present, else full match).".to_string(),
                },
            ],
        }
    }

    async fn execute(&self, _ctx: &NodeContext, config: &JsonValue) -> NodeOutcome {
        let parsed: RegexExtractorStepConfig = match serde_json::from_value(config.clone()) {
            Ok(cfg) => cfg,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: format!("invalid regex_extractor config: {err}"),
                };
            }
        };

        if parsed.fields.is_empty() {
            return NodeOutcome::FailPermanent {
                reason: "regex_extractor requires at least one field in 'fields'".to_string(),
            };
        }

        let mut output = Map::with_capacity(parsed.fields.len());

        for (field_name, spec) in &parsed.fields {
            let pattern = spec.regex_str();
            let regex = match Regex::new(pattern) {
                Ok(re) => re,
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("invalid regex for field '{field_name}': {err}"),
                    };
                }
            };

            let matched = regex.captures(&parsed.input_text).and_then(|caps| {
                caps.get(1)
                    .or_else(|| caps.get(0))
                    .map(|m| m.as_str().trim().to_string())
            });

            match matched {
                Some(mut raw) => {
                    if spec.normalize_decimal() {
                        raw = raw.replace(',', ".");
                    }
                    output.insert(field_name.clone(), JsonValue::String(raw));
                }
                None => {
                    if spec.is_required() {
                        return NodeOutcome::FailPermanent {
                            reason: format!(
                                "required field '{field_name}' did not match regex '{pattern}'"
                            ),
                        };
                    }
                    let fallback = spec.default_value().cloned().unwrap_or(JsonValue::Null);
                    output.insert(field_name.clone(), fallback);
                }
            }
        }

        NodeOutcome::ContinueWithOutput {
            output: JsonValue::Object(output),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use caviar_core::WorkspaceManager;
    use caviar_protocol::JobId;
    use tempfile::TempDir;

    async fn make_ctx() -> (TempDir, NodeContext) {
        let temp = TempDir::new().expect("temp dir");
        let workspaces = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let workspace = workspaces.open(job_id).await.expect("open workspace");
        (
            temp,
            NodeContext {
                job_id,
                topic: "ev_charging_invoice".to_string(),
                workflow_name: "EV Charging".to_string(),
                step_index: 0,
                attempt: 0,
                metadata: json!({}),
                workspace,
            },
        )
    }

    #[tokio::test]
    async fn extracts_required_optional_and_normalized_fields() {
        let (_temp, ctx) = make_ctx().await;
        let config = json!({
            "input_text": "Sessão em 05-12-2026\nEnergia carregada: 23,660 kWh\nTotal: 9,39 EUR",
            "fields": {
                "amount": {
                    "regex": "(?i)total[^\\d]*(\\d+[.,]\\d{2})",
                    "required": true,
                    "normalize_decimal": true
                },
                "kwh": {
                    "regex": "(?i)(\\d+[.,]\\d{1,3})\\s*kWh",
                    "required": false,
                    "normalize_decimal": true
                },
                "date": "(\\d{4}-\\d{2}-\\d{2}|\\d{2}[/-]\\d{2}[/-]\\d{4})",
                "station": {
                    "regex": "Station:\\s*(\\w+)",
                    "required": false
                }
            }
        });

        let outcome = RegexExtractorHandler.execute(&ctx, &config).await;
        assert_eq!(
            outcome,
            NodeOutcome::ContinueWithOutput {
                output: json!({
                    "amount": "9.39",
                    "kwh": "23.660",
                    "date": "05-12-2026",
                    "station": null
                })
            }
        );
    }

    #[tokio::test]
    async fn fails_permanently_when_required_field_missing_or_regex_invalid() {
        let (_temp, ctx) = make_ctx().await;

        let missing_cfg = json!({
            "input_text": "No total here",
            "fields": {
                "amount": { "regex": "(?i)total[^\\d]*(\\d+[.,]\\d{2})", "required": true }
            }
        });
        assert!(matches!(
            RegexExtractorHandler.execute(&ctx, &missing_cfg).await,
            NodeOutcome::FailPermanent { .. }
        ));

        let bad_regex_cfg = json!({
            "input_text": "hello",
            "fields": {
                "broken": { "regex": "[unclosed", "required": true }
            }
        });
        assert!(matches!(
            RegexExtractorHandler.execute(&ctx, &bad_regex_cfg).await,
            NodeOutcome::FailPermanent { .. }
        ));
    }
}
