//! `ev_invoice_extractor` node: extracts EV charging total amount (and optional
//! energy / date fields) from `*.pdf.json` files and writes `message.json`.

use async_trait::async_trait;
use caviar_core::{Node, NodeContext, NodeOutcome};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value as JsonValue, json};
use thiserror::Error;

use crate::pdf_parser::ParsedPdf;
use crate::protonmail_imap::{EMAIL_METADATA_FILE, EmailMetadata};

/// Node identifier for the EV invoice extractor node.
pub const NODE_ID: &str = "ev_invoice_extractor";

/// Workspace filename written by extractors and consumed by message senders.
pub const MESSAGE_FILE: &str = "message.json";

/// Configuration for [`EvInvoiceExtractorNode`], deserialized from `nodes.ev_invoice_extractor`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvInvoiceExtractorConfig {
    #[serde(default = "default_amount_regex")]
    pub amount_regex: String,
    #[serde(default = "default_kwh_regex")]
    pub kwh_regex: Option<String>,
    #[serde(default = "default_date_regex")]
    pub date_regex: Option<String>,
    #[serde(default = "default_currency")]
    pub currency: String,
}

impl Default for EvInvoiceExtractorConfig {
    fn default() -> Self {
        Self {
            amount_regex: default_amount_regex(),
            kwh_regex: default_kwh_regex(),
            date_regex: default_date_regex(),
            currency: default_currency(),
        }
    }
}

fn default_amount_regex() -> String {
    r"(?i)total[^\d]*(\d+[.,]\d{2})".to_string()
}

fn default_kwh_regex() -> Option<String> {
    Some(r"(?i)(\d+[.,]\d{1,3})\s*kWh".to_string())
}

fn default_date_regex() -> Option<String> {
    Some(r"(\d{4}-\d{2}-\d{2}|\d{2}[/-]\d{2}[/-]\d{4})".to_string())
}

fn default_currency() -> String {
    "EUR".to_string()
}

/// Errors produced when compiling extractor regexes.
#[derive(Debug, Error)]
pub enum ExtractorConfigError {
    #[error("invalid regex for '{field}': {source}")]
    InvalidRegex {
        field: &'static str,
        source: regex::Error,
    },
}

/// Message envelope written to `message.json` and read by sender/cleanup nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotificationMessage {
    pub format: String,
    pub text: String,
    pub summary: JsonValue,
}

/// Extracted invoice values from a parsed PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedInvoice {
    pub source_file: String,
    pub amount: String,
    pub currency: String,
    pub kwh: Option<String>,
    pub invoice_date: Option<String>,
}

/// Workflow node that extracts EV charging invoice amounts using compiled regexes.
pub struct EvInvoiceExtractorNode {
    amount_re: Regex,
    kwh_re: Option<Regex>,
    date_re: Option<Regex>,
    currency: String,
}

impl EvInvoiceExtractorNode {
    /// Compiles regex patterns from [`EvInvoiceExtractorConfig`].
    pub fn from_config(config: EvInvoiceExtractorConfig) -> Result<Self, ExtractorConfigError> {
        let amount_re = Regex::new(&config.amount_regex).map_err(|source| {
            ExtractorConfigError::InvalidRegex {
                field: "amount_regex",
                source,
            }
        })?;

        let kwh_re = match config.kwh_regex.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(pat) => {
                Some(
                    Regex::new(pat).map_err(|source| ExtractorConfigError::InvalidRegex {
                        field: "kwh_regex",
                        source,
                    })?,
                )
            }
            None => None,
        };

        let date_re = match config
            .date_regex
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            Some(pat) => {
                Some(
                    Regex::new(pat).map_err(|source| ExtractorConfigError::InvalidRegex {
                        field: "date_regex",
                        source,
                    })?,
                )
            }
            None => None,
        };

        Ok(Self {
            amount_re,
            kwh_re,
            date_re,
            currency: config.currency,
        })
    }

    /// Attempts to extract an [`ExtractedInvoice`] from a single [`ParsedPdf`].
    #[must_use]
    pub fn extract_from_pdf(&self, pdf: &ParsedPdf) -> Option<ExtractedInvoice> {
        self.extract_from_text(&pdf.source_file, &pdf.full_text)
    }

    /// Attempts to extract an [`ExtractedInvoice`] from arbitrary text (e.g. email body or PDF text).
    #[must_use]
    pub fn extract_from_text(&self, source_name: &str, text: &str) -> Option<ExtractedInvoice> {
        let amount =
            capture_first_group(&self.amount_re, text).map(|raw| normalize_decimal(&raw))?;
        let kwh = self
            .kwh_re
            .as_ref()
            .and_then(|re| capture_first_group(re, text))
            .map(|raw| normalize_decimal(&raw));
        let invoice_date = self
            .date_re
            .as_ref()
            .and_then(|re| capture_first_group(re, text));

        Some(ExtractedInvoice {
            source_file: source_name.to_string(),
            amount,
            currency: self.currency.clone(),
            kwh,
            invoice_date,
        })
    }
}

fn capture_first_group(re: &Regex, text: &str) -> Option<String> {
    let caps = re.captures(text)?;
    let matched = caps.get(1).or_else(|| caps.get(0))?;
    Some(matched.as_str().trim().to_string())
}

fn normalize_decimal(raw: &str) -> String {
    raw.replace(',', ".")
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn build_notification(extracted: &ExtractedInvoice) -> NotificationMessage {
    let amount = escape_html(&extracted.amount);
    let currency = escape_html(&extracted.currency);
    let mut lines = vec![
        "⚡ <b>EV Charging Invoice</b>".to_string(),
        format!("Amount: <b>{amount} {currency}</b>"),
    ];

    if let Some(kwh) = &extracted.kwh {
        lines.push(format!("Energy: {} kWh", escape_html(kwh)));
    }
    if let Some(date) = &extracted.invoice_date {
        lines.push(format!("Date: {}", escape_html(date)));
    }

    NotificationMessage {
        format: "html".to_string(),
        text: lines.join("\n"),
        summary: json!({
            "source_file": extracted.source_file,
            "amount": extracted.amount,
            "currency": extracted.currency,
            "kwh": extracted.kwh,
            "invoice_date": extracted.invoice_date,
        }),
    }
}

#[async_trait]
impl Node for EvInvoiceExtractorNode {
    fn id(&self) -> &str {
        NODE_ID
    }

    async fn execute(&self, ctx: &NodeContext) -> NodeOutcome {
        let files = match ctx.workspace.list_files().await {
            Ok(files) => files,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: format!("failed to list workspace files: {err}"),
                };
            }
        };

        let parsed_pdf_files: Vec<String> = files
            .iter()
            .filter(|name| name.to_ascii_lowercase().ends_with(".pdf.json"))
            .cloned()
            .collect();
        let has_email_file = files.iter().any(|name| name == EMAIL_METADATA_FILE);

        if parsed_pdf_files.is_empty() && !has_email_file {
            return NodeOutcome::FailPermanent {
                reason: format!("no *.pdf.json or {EMAIL_METADATA_FILE} files found in workspace"),
            };
        }

        let mut matched: Option<ExtractedInvoice> = None;
        let mut checked_sources = Vec::new();

        for file in &parsed_pdf_files {
            checked_sources.push(file.clone());
            let parsed: ParsedPdf = match ctx.workspace.read_json(file).await {
                Ok(parsed) => parsed,
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("failed to read '{file}': {err}"),
                    };
                }
            };

            if let Some(extracted) = self.extract_from_pdf(&parsed) {
                matched = Some(extracted);
                break;
            }
        }

        if matched.is_none() && has_email_file {
            checked_sources.push(EMAIL_METADATA_FILE.to_string());
            let email: EmailMetadata = match ctx.workspace.read_json(EMAIL_METADATA_FILE).await {
                Ok(email) => email,
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("failed to read '{EMAIL_METADATA_FILE}': {err}"),
                    };
                }
            };

            let combined = format!("{}\n{}", email.subject, email.body_text);
            matched = self.extract_from_text(EMAIL_METADATA_FILE, &combined);
        }

        let Some(extracted) = matched else {
            return NodeOutcome::FailPermanent {
                reason: format!(
                    "amount regex did not match any workspace source ({})",
                    checked_sources.join(", ")
                ),
            };
        };

        let message = build_notification(&extracted);
        if let Err(err) = ctx.workspace.write_json(MESSAGE_FILE, &message).await {
            return NodeOutcome::FailPermanent {
                reason: format!("failed to write '{MESSAGE_FILE}': {err}"),
            };
        }

        NodeOutcome::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf_parser::ParsedPdfPage;
    use caviar_core::WorkspaceManager;
    use caviar_protocol::JobId;
    use tempfile::TempDir;

    fn sample_parsed_pdf(text: &str) -> ParsedPdf {
        ParsedPdf {
            source_file: "invoice.pdf".to_string(),
            page_count: 1,
            full_text: text.to_string(),
            pages: vec![ParsedPdfPage {
                page: 1,
                text: text.to_string(),
            }],
        }
    }

    #[tokio::test]
    async fn extracts_amount_kwh_date_and_writes_message_json() {
        let temp = TempDir::new().expect("temp dir");
        let workspaces = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let workspace = workspaces.open(job_id).await.expect("open workspace");

        let parsed = sample_parsed_pdf(
            "Fatura Carregamento EV\nData: 2026-12-05\nEnergia: 31,25 kWh\nTotal a pagar: 14,90 €",
        );
        workspace
            .write_json("invoice.pdf.json", &parsed)
            .await
            .expect("write parsed pdf");

        let node =
            EvInvoiceExtractorNode::from_config(EvInvoiceExtractorConfig::default()).unwrap();
        let ctx = NodeContext {
            job_id,
            topic: "ev_charging_invoice".to_string(),
            workflow_name: "ev_charging_invoice".to_string(),
            step_index: 1,
            attempt: 0,
            metadata: json!({}),
            workspace: workspace.clone(),
        };

        assert_eq!(node.execute(&ctx).await, NodeOutcome::Continue);

        let message: NotificationMessage = workspace
            .read_json(MESSAGE_FILE)
            .await
            .expect("read message.json");
        assert_eq!(message.format, "html");
        assert!(message.text.contains("<b>14.90 EUR</b>"));
        assert!(message.text.contains("31.25 kWh"));
        assert!(message.text.contains("2026-12-05"));
        assert_eq!(message.summary["amount"], "14.90");
        assert_eq!(message.summary["kwh"], "31.25");
    }

    #[tokio::test]
    async fn extracts_directly_from_email_body_when_no_pdf_present() {
        let temp = TempDir::new().expect("temp dir");
        let workspaces = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let workspace = workspaces.open(job_id).await.expect("open workspace");

        let email = EmailMetadata {
            message_id: "msg-body-1@example.com".to_string(),
            uid: 10,
            from: "no-reply@evcharge.example".to_string(),
            subject: "Charging session summary".to_string(),
            date: Some("2026-12-05T18:00:00Z".to_string()),
            body_text: "Date: 05/12/2026\nEnergy: 22,5 kWh\nTotal: 8,75 €".to_string(),
            attachments: vec![],
        };
        workspace
            .write_json(EMAIL_METADATA_FILE, &email)
            .await
            .unwrap();

        let node =
            EvInvoiceExtractorNode::from_config(EvInvoiceExtractorConfig::default()).unwrap();
        let ctx = NodeContext {
            job_id,
            topic: "ev_charging_invoice".to_string(),
            workflow_name: "ev_charging_invoice".to_string(),
            step_index: 0,
            attempt: 0,
            metadata: json!({}),
            workspace: workspace.clone(),
        };

        assert_eq!(node.execute(&ctx).await, NodeOutcome::Continue);
        let message: NotificationMessage = workspace.read_json(MESSAGE_FILE).await.unwrap();
        assert_eq!(message.summary["amount"], "8.75");
        assert_eq!(message.summary["kwh"], "22.5");
        assert_eq!(message.summary["invoice_date"], "05/12/2026");
        assert_eq!(message.summary["source_file"], EMAIL_METADATA_FILE);
    }

    #[tokio::test]
    async fn fails_permanently_when_amount_does_not_match() {
        let temp = TempDir::new().expect("temp dir");
        let workspaces = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let workspace = workspaces.open(job_id).await.expect("open workspace");

        workspace
            .write_json("invoice.pdf.json", &sample_parsed_pdf("No price here"))
            .await
            .unwrap();

        let node =
            EvInvoiceExtractorNode::from_config(EvInvoiceExtractorConfig::default()).unwrap();
        let ctx = NodeContext {
            job_id,
            topic: "ev_charging_invoice".to_string(),
            workflow_name: "ev_charging_invoice".to_string(),
            step_index: 1,
            attempt: 0,
            metadata: json!({}),
            workspace,
        };

        assert!(matches!(
            node.execute(&ctx).await,
            NodeOutcome::FailPermanent { .. }
        ));
    }
}
