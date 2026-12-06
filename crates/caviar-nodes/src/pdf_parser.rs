//! Generic `pdf_parser` node: extracts text from all `*.pdf` files in a job
//! workspace into `<filename>.pdf.json` envelopes using `pdftotext -layout`.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use caviar_core::{Node, NodeContext, NodeHandler, NodeOutcome};
use caviar_protocol::{ConfigFieldSchema, ConfigFieldType, NodeTypeDescriptor, OutputFieldSchema};
use serde::{Deserialize, Serialize};
use serde_json::{Value as JsonValue, json};
use thiserror::Error;
use tokio::process::Command;

/// Node identifier for the PDF parser node.
pub const NODE_ID: &str = "pdf_parser";

/// Configuration for [`PdfParserNode`], deserialized from `nodes.pdf_parser`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfParserConfig {
    #[serde(default = "default_pdftotext_bin")]
    pub pdftotext_bin: String,
}

impl Default for PdfParserConfig {
    fn default() -> Self {
        Self {
            pdftotext_bin: default_pdftotext_bin(),
        }
    }
}

fn default_pdftotext_bin() -> String {
    "pdftotext".to_string()
}

/// Output JSON schema written to `<filename>.pdf.json` for each parsed PDF.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedPdf {
    pub source_file: String,
    pub page_count: usize,
    pub full_text: String,
    pub pages: Vec<ParsedPdfPage>,
}

/// Single page of extracted PDF text (1-indexed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedPdfPage {
    pub page: usize,
    pub text: String,
}

/// Errors produced by [`PdfExtractor`] backends.
#[derive(Debug, Error)]
pub enum PdfExtractError {
    #[error("failed to invoke PDF extractor binary '{bin}': {source}")]
    Spawn { bin: String, source: std::io::Error },

    #[error("PDF extractor exited with status {code:?}: {stderr}")]
    CommandFailed { code: Option<i32>, stderr: String },

    #[error("PDF extractor produced invalid UTF-8 output: {0}")]
    InvalidUtf8(#[from] std::string::FromUtf8Error),
}

/// Pluggable PDF text extraction backend.
#[async_trait]
pub trait PdfExtractor: Send + Sync {
    async fn extract(
        &self,
        pdf_path: &Path,
        source_file: &str,
    ) -> Result<ParsedPdf, PdfExtractError>;
}

/// Production PDF extractor backed by `poppler-utils` (`pdftotext -layout`).
#[derive(Debug, Clone)]
pub struct PdftotextExtractor {
    bin: String,
}

impl PdftotextExtractor {
    /// Creates an extractor invoking the given `pdftotext` binary path/name.
    #[must_use]
    pub fn new(bin: impl Into<String>) -> Self {
        Self { bin: bin.into() }
    }
}

#[async_trait]
impl PdfExtractor for PdftotextExtractor {
    async fn extract(
        &self,
        pdf_path: &Path,
        source_file: &str,
    ) -> Result<ParsedPdf, PdfExtractError> {
        let output = Command::new(&self.bin)
            .arg("-layout")
            .arg("-enc")
            .arg("UTF-8")
            .arg(pdf_path)
            .arg("-")
            .output()
            .await
            .map_err(|source| PdfExtractError::Spawn {
                bin: self.bin.clone(),
                source,
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(PdfExtractError::CommandFailed {
                code: output.status.code(),
                stderr,
            });
        }

        let raw_text = String::from_utf8(output.stdout)?;
        Ok(parse_pdftotext_output(source_file, &raw_text))
    }
}

/// Splits `pdftotext` stdout on form-feed (`\x0c`) page boundaries into [`ParsedPdf`].
#[must_use]
pub fn parse_pdftotext_output(source_file: &str, raw_text: &str) -> ParsedPdf {
    let mut raw_pages: Vec<&str> = raw_text.split('\x0c').collect();
    // `pdftotext` typically appends a trailing form-feed after the last page.
    if raw_pages.len() > 1 && raw_pages.last().is_some_and(|tail| tail.trim().is_empty()) {
        raw_pages.pop();
    }

    let pages: Vec<ParsedPdfPage> = raw_pages
        .into_iter()
        .enumerate()
        .map(|(idx, content)| ParsedPdfPage {
            page: idx + 1,
            text: content.trim_end().to_string(),
        })
        .collect();

    let full_text = pages
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");

    ParsedPdf {
        source_file: source_file.to_string(),
        page_count: pages.len(),
        full_text,
        pages,
    }
}

/// Workflow node that parses all `*.pdf` files in a workspace into `<name>.pdf.json`.
pub struct PdfParserNode {
    extractor: Arc<dyn PdfExtractor>,
}

impl PdfParserNode {
    /// Creates a `PdfParserNode` configured to invoke `pdftotext`.
    #[must_use]
    pub fn from_config(config: PdfParserConfig) -> Self {
        Self {
            extractor: Arc::new(PdftotextExtractor::new(config.pdftotext_bin)),
        }
    }

    /// Creates a `PdfParserNode` with a custom [`PdfExtractor`] (useful for unit tests).
    #[must_use]
    pub fn with_extractor(extractor: Arc<dyn PdfExtractor>) -> Self {
        Self { extractor }
    }
}

#[async_trait]
impl Node for PdfParserNode {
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

        let pdf_files: Vec<String> = files
            .into_iter()
            .filter(|name| name.to_ascii_lowercase().ends_with(".pdf"))
            .collect();

        if pdf_files.is_empty() {
            return NodeOutcome::FailPermanent {
                reason: "no *.pdf files found in workspace".to_string(),
            };
        }

        for filename in pdf_files {
            let pdf_path = match ctx.workspace.resolve(&filename) {
                Ok(path) => path,
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("invalid PDF filename '{filename}': {err}"),
                    };
                }
            };

            let parsed = match self.extractor.extract(&pdf_path, &filename).await {
                Ok(parsed) => parsed,
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("failed to parse '{filename}': {err}"),
                    };
                }
            };

            let out_name = format!("{filename}.json");
            if let Err(err) = ctx.workspace.write_json(&out_name, &parsed).await {
                return NodeOutcome::FailPermanent {
                    reason: format!("failed to write '{out_name}': {err}"),
                };
            }

            tracing::debug!(
                job_id = %ctx.job_id,
                source = %filename,
                output = %out_name,
                pages = parsed.page_count,
                "parsed PDF attachment"
            );
        }

        NodeOutcome::Continue
    }
}

#[derive(Debug, Deserialize)]
struct PdfParserStepConfig {
    #[serde(default)]
    files: Vec<String>,
    #[serde(default = "default_fail_if_empty")]
    fail_if_empty: bool,
}

const fn default_fail_if_empty() -> bool {
    true
}

#[async_trait]
impl NodeHandler for PdfParserNode {
    fn descriptor(&self) -> NodeTypeDescriptor {
        NodeTypeDescriptor {
            type_id: NODE_ID.to_string(),
            display_name: "PDF Parser".to_string(),
            description: "Extracts UTF-8 text from PDF attachments in the job workspace using pdftotext."
                .to_string(),
            config_schema: vec![
                ConfigFieldSchema {
                    key: "files".to_string(),
                    label: "PDF Files (optional JSON array)".to_string(),
                    field_type: ConfigFieldType::Json,
                    required: false,
                    supports_templates: true,
                    default_value: Some(json!([])),
                    description:
                        "Specific PDF filenames to parse (e.g. {{ trigger.attachments }}); leave empty to parse all *.pdf files in the workspace."
                            .to_string(),
                },
                ConfigFieldSchema {
                    key: "fail_if_empty".to_string(),
                    label: "Fail if no PDFs found".to_string(),
                    field_type: ConfigFieldType::Boolean,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!(true)),
                    description: "Move job to dead_letter when no *.pdf attachments exist."
                        .to_string(),
                },
            ],
            outputs_schema: vec![
                OutputFieldSchema {
                    key: "files".to_string(),
                    description: "List of parsed PDF filenames.".to_string(),
                },
                OutputFieldSchema {
                    key: "full_text".to_string(),
                    description: "Concatenated UTF-8 text extracted from all parsed PDFs."
                        .to_string(),
                },
                OutputFieldSchema {
                    key: "page_count".to_string(),
                    description: "Total page count across all parsed PDFs.".to_string(),
                },
            ],
        }
    }

    async fn execute(&self, ctx: &NodeContext, config: &JsonValue) -> NodeOutcome {
        let step_cfg: PdfParserStepConfig = if config.is_null() {
            PdfParserStepConfig {
                files: vec![],
                fail_if_empty: true,
            }
        } else {
            match serde_json::from_value(config.clone()) {
                Ok(cfg) => cfg,
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("invalid pdf_parser config: {err}"),
                    };
                }
            }
        };

        let pdf_files: Vec<String> = if step_cfg.files.is_empty() {
            match ctx.workspace.list_files().await {
                Ok(files) => files
                    .into_iter()
                    .filter(|name| name.to_ascii_lowercase().ends_with(".pdf"))
                    .collect(),
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("failed to list workspace files: {err}"),
                    };
                }
            }
        } else {
            step_cfg
                .files
                .into_iter()
                .filter(|name| name.to_ascii_lowercase().ends_with(".pdf"))
                .collect()
        };

        if pdf_files.is_empty() {
            if step_cfg.fail_if_empty {
                return NodeOutcome::FailPermanent {
                    reason: "no *.pdf files found in workspace".to_string(),
                };
            }
            return NodeOutcome::ContinueWithOutput {
                output: json!({
                    "files": [],
                    "full_text": "",
                    "page_count": 0
                }),
            };
        }

        let mut parsed_files = Vec::with_capacity(pdf_files.len());
        let mut combined_text = Vec::with_capacity(pdf_files.len());
        let mut total_pages = 0usize;

        for filename in pdf_files {
            let pdf_path = match ctx.workspace.resolve(&filename) {
                Ok(path) => path,
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("invalid PDF filename '{filename}': {err}"),
                    };
                }
            };

            let parsed = match self.extractor.extract(&pdf_path, &filename).await {
                Ok(parsed) => parsed,
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("failed to parse '{filename}': {err}"),
                    };
                }
            };

            let out_name = format!("{filename}.json");
            if let Err(err) = ctx.workspace.write_json(&out_name, &parsed).await {
                return NodeOutcome::FailPermanent {
                    reason: format!("failed to write '{out_name}': {err}"),
                };
            }

            total_pages += parsed.page_count;
            combined_text.push(parsed.full_text);
            parsed_files.push(filename);
        }

        NodeOutcome::ContinueWithOutput {
            output: json!({
                "files": parsed_files,
                "full_text": combined_text.join("\n\n"),
                "page_count": total_pages,
            }),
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

    /// Builds a minimal valid single-page PDF 1.4 containing the given ASCII text lines.
    pub(crate) fn build_minimal_pdf(lines: &[&str]) -> Vec<u8> {
        let mut content = String::from("BT\n/F1 12 Tf\n72 720 Td\n");
        for (idx, line) in lines.iter().enumerate() {
            let escaped = line
                .replace('\\', "\\\\")
                .replace('(', "\\(")
                .replace(')', "\\)");
            if idx > 0 {
                content.push_str("0 -18 Td\n");
            }
            content.push_str(&format!("({escaped}) Tj\n"));
        }
        content.push_str("ET\n");

        let objects = [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_string(),
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n".to_string(),
            format!(
                "4 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n",
                content.len(),
                content
            ),
            "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
        ];

        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = Vec::with_capacity(objects.len());
        for obj in &objects {
            offsets.push(pdf.len());
            pdf.extend_from_slice(obj.as_bytes());
        }

        let xref_offset = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn splits_pdftotext_pages_on_form_feed() {
        let parsed = parse_pdftotext_output("sample.pdf", "Page 1 line\x0cPage 2 line\x0c");
        assert_eq!(parsed.source_file, "sample.pdf");
        assert_eq!(parsed.page_count, 2);
        assert_eq!(parsed.pages[0].page, 1);
        assert_eq!(parsed.pages[0].text, "Page 1 line");
        assert_eq!(parsed.pages[1].page, 2);
        assert_eq!(parsed.pages[1].text, "Page 2 line");
        assert_eq!(parsed.full_text, "Page 1 line\n\nPage 2 line");
    }

    #[tokio::test]
    async fn pdftotext_extracts_minimal_pdf_into_workspace_json() {
        let temp = TempDir::new().expect("temp dir");
        let workspaces = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let workspace = workspaces.open(job_id).await.expect("open workspace");

        let pdf_bytes = build_minimal_pdf(&[
            "EV Charge Network Invoice",
            "Date: 2026-12-05",
            "Energy: 28.40 kWh",
            "Total Paid: 12.45 EUR",
        ]);
        workspace
            .write_bytes("invoice.pdf", &pdf_bytes)
            .await
            .expect("write pdf");

        let node = PdfParserNode::from_config(PdfParserConfig::default());
        let ctx = NodeContext {
            job_id,
            topic: "ev_charging_invoice".to_string(),
            workflow_name: "ev_charging_invoice".to_string(),
            step_index: 0,
            attempt: 0,
            metadata: json!({}),
            workspace: workspace.clone(),
        };

        let outcome = Node::execute(&node, &ctx).await;
        assert_eq!(outcome, NodeOutcome::Continue);

        let parsed: ParsedPdf = workspace
            .read_json("invoice.pdf.json")
            .await
            .expect("read parsed json");
        assert_eq!(parsed.source_file, "invoice.pdf");
        assert_eq!(parsed.page_count, 1);
        assert!(parsed.full_text.contains("12.45 EUR"));
        assert!(parsed.full_text.contains("28.40 kWh"));
    }

    #[tokio::test]
    async fn fails_permanently_when_no_pdf_present() {
        let temp = TempDir::new().expect("temp dir");
        let workspaces = WorkspaceManager::new(temp.path().join("workspace"));
        let job_id = JobId::new();
        let workspace = workspaces.open(job_id).await.expect("open workspace");

        let node = PdfParserNode::from_config(PdfParserConfig::default());
        let ctx = NodeContext {
            job_id,
            topic: "ev_charging_invoice".to_string(),
            workflow_name: "ev_charging_invoice".to_string(),
            step_index: 0,
            attempt: 0,
            metadata: json!({}),
            workspace,
        };

        let outcome = Node::execute(&node, &ctx).await;
        assert!(matches!(outcome, NodeOutcome::FailPermanent { .. }));
    }
}
