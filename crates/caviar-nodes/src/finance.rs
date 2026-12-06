//! Built-in personal finance workflow nodes (`ledger_record_document`,
//! `ledger_classify`, `budget_check`) plus reusable OpenRouter AI helpers for
//! expense classification and bank CSV column-profile auto-detection.

use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;

use async_trait::async_trait;
use caviar_core::{
    FinanceStore, LedgerQueryFilter, NodeContext, NodeHandler, NodeOutcome, format_eur_cents,
    match_classification_rule, parse_bank_csv, parse_date_iso, parse_eur_to_cents,
};
use caviar_protocol::{
    ClassificationSource, ConfigFieldSchema, ConfigFieldType, CsvProfile, EntryKind, Essentiality,
    FinanceLedgerEntry, NodeTypeDescriptor, OutputFieldSchema, RecordDocumentRequest,
    UpdateLedgerEntryRequest,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};
use uuid::Uuid;

use crate::ai_prompt::{AiClient, AiCompletionRequest};

pub const RECORD_DOCUMENT_NODE_ID: &str = "ledger_record_document";
pub const CLASSIFY_NODE_ID: &str = "ledger_classify";
pub const BUDGET_CHECK_NODE_ID: &str = "budget_check";

/// Returns the current UTC month formatted as `YYYY-MM`.
#[must_use]
pub fn current_year_month_utc() -> String {
    Utc::now().format("%Y-%m").to_string()
}

/// Returns the current UTC date formatted as `YYYY-MM-DD`.
#[must_use]
pub fn current_date_iso_utc() -> String {
    Utc::now().format("%Y-%m-%d").to_string()
}

/// Classifies a single ledger entry using the 3-tier waterfall:
/// 1. Deterministic `finance_rules`
/// 2. Confirmed `manual` merchant memory
/// 3. OpenRouter AI structured JSON classification (when `ai.is_configured()`)
pub async fn classify_entry_waterfall(
    ai: &AiClient,
    store: &dyn FinanceStore,
    entry_id: &str,
    model_override: Option<&str>,
) -> Result<FinanceLedgerEntry, String> {
    let entry = store
        .get_ledger_entry(entry_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("ledger entry '{entry_id}' not found"))?;

    let rules = store.list_rules().await.map_err(|e| e.to_string())?;
    let categories = store.list_categories().await.map_err(|e| e.to_string())?;

    // Tier 1: Deterministic rule
    if let Some(rule) =
        match_classification_rule(&rules, &entry.description, &entry.merchant_name, "")
    {
        let essentiality = rule.essentiality.or_else(|| {
            rule.category_id.as_ref().and_then(|cid| {
                categories
                    .iter()
                    .find(|c| c.id == *cid)
                    .map(|c| c.default_essentiality)
            })
        });
        let updated = store
            .update_ledger_entry(
                entry_id,
                &UpdateLedgerEntryRequest {
                    merchant_name: rule.merchant_override.clone(),
                    category_id: rule.category_id.clone(),
                    essentiality,
                    kind: rule.kind_override,
                    needs_review: Some(false),
                    classification_source: Some(ClassificationSource::Rule),
                    classification_confidence: Some(1.0),
                    classification_reason: Some(format!("Matched rule '{}'", rule.pattern)),
                    ..Default::default()
                },
            )
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("ledger entry '{entry_id}' vanished"))?;
        return Ok(updated);
    }

    // Tier 2: Previously confirmed merchant memory
    if let Some(mem) = store
        .find_merchant_memory(&entry.description)
        .await
        .map_err(|e| e.to_string())?
    {
        let updated = store
            .update_ledger_entry(
                entry_id,
                &UpdateLedgerEntryRequest {
                    merchant_name: Some(mem.merchant_name),
                    category_id: mem.category_id,
                    essentiality: Some(mem.essentiality),
                    needs_review: Some(false),
                    classification_source: Some(ClassificationSource::Memory),
                    classification_confidence: Some(0.95),
                    classification_reason: Some(
                        "Matched previously confirmed merchant".to_string(),
                    ),
                    ..Default::default()
                },
            )
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("ledger entry '{entry_id}' vanished"))?;
        return Ok(updated);
    }

    // Tier 3: OpenRouter AI classification
    if !ai.is_configured() {
        return Err("AI API key is not configured for Tier-3 classification".to_string());
    }

    let category_list: Vec<JsonValue> = categories
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "default_essentiality": c.default_essentiality.as_str(),
            })
        })
        .collect();

    let system_prompt = "You are a personal finance expense classifier for a user in Europe (EUR). \
        Given a bank transaction or invoice, normalize the merchant name, choose the best matching \
        category_id from the provided list, classify essentiality as 'essential', 'non_essential', \
        or 'excluded' (use 'excluded' for internal transfers/salary/savings), set kind to \
        'expense', 'income', or 'transfer', and provide confidence (0.0 to 1.0) and a brief reason. \
        Return ONLY valid JSON.";

    let prompt = format!(
        "Transaction:\n- Date: {}\n- Amount: {}\n- Merchant: {}\n- Raw Description: {}\n\nAvailable Categories:\n{}\n\nReturn JSON with keys: merchant_name, category_id, essentiality, kind, confidence, reason.",
        entry.entry_date,
        format_eur_cents(entry.amount_cents),
        entry.merchant_name,
        entry.description,
        serde_json::to_string_pretty(&category_list).unwrap_or_default(),
    );

    let resp = ai
        .complete(&AiCompletionRequest {
            model: model_override.map(ToString::to_string),
            system_prompt: Some(system_prompt.to_string()),
            prompt,
            expect_json: true,
            json_schema: None,
            temperature: Some(0.0),
            max_tokens: Some(512),
        })
        .await
        .map_err(|e| e.to_string())?;

    let parsed = resp
        .parsed_json
        .ok_or_else(|| "AI did not return JSON".to_string())?;

    let merchant_name = parsed
        .get("merchant_name")
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let category_id = parsed
        .get("category_id")
        .and_then(JsonValue::as_str)
        .filter(|cid| categories.iter().any(|c| c.id == *cid))
        .map(ToString::to_string);
    let essentiality = parsed
        .get("essentiality")
        .and_then(JsonValue::as_str)
        .and_then(|s| Essentiality::from_str(s).ok())
        .or_else(|| {
            category_id.as_ref().and_then(|cid| {
                categories
                    .iter()
                    .find(|c| c.id == *cid)
                    .map(|c| c.default_essentiality)
            })
        });
    let kind = parsed
        .get("kind")
        .and_then(JsonValue::as_str)
        .and_then(|s| EntryKind::from_str(s).ok());
    let confidence = parsed
        .get("confidence")
        .and_then(JsonValue::as_f64)
        .map(|c| c.clamp(0.0, 1.0))
        .unwrap_or(0.5);
    let reason = parsed
        .get("reason")
        .and_then(JsonValue::as_str)
        .map(ToString::to_string);

    let updated = store
        .update_ledger_entry(
            entry_id,
            &UpdateLedgerEntryRequest {
                merchant_name,
                category_id,
                essentiality,
                kind,
                needs_review: Some(confidence < 0.80),
                classification_source: Some(ClassificationSource::Ai),
                classification_confidence: Some(confidence),
                classification_reason: reason,
                ..Default::default()
            },
        )
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("ledger entry '{entry_id}' vanished"))?;

    Ok(updated)
}

/// Uses OpenRouter AI to inspect the header + first few lines of a bank CSV and
/// propose a [`CsvProfile`] column mapping, verified against [`parse_bank_csv`].
pub async fn detect_csv_profile_with_ai(
    ai: &AiClient,
    csv_text: &str,
    model_override: Option<&str>,
) -> Result<(CsvProfile, usize), String> {
    let sample: String = csv_text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(10)
        .collect::<Vec<_>>()
        .join("\n");
    if sample.trim().is_empty() {
        return Err("CSV file is empty".to_string());
    }

    let system_prompt = "You detect CSV column mappings for European/Portuguese bank statements. \
        Column indices are 0-based. Return ONLY a JSON object matching: \
        { \"delimiter\": \";\" or \",\", \"has_header\": true, \"skip_rows\": 0, \
          \"date_column\": 0, \"date_format\": \"%d-%m-%Y\" or \"%Y-%m-%d\" or \"%d/%m/%Y\", \
          \"description_column\": 1, \"amount_column\": 2 or null, \
          \"debit_column\": null or index, \"credit_column\": null or index, \
          \"decimal_separator\": \",\" or \".\", \"thousands_separator\": \".\" or \",\" or null }.";

    let resp = ai
        .complete(&AiCompletionRequest {
            model: model_override.map(ToString::to_string),
            system_prompt: Some(system_prompt.to_string()),
            prompt: format!(
                "Inspect this bank CSV sample and return its CsvProfile JSON:\n\n{sample}"
            ),
            expect_json: true,
            json_schema: None,
            temperature: Some(0.0),
            max_tokens: Some(512),
        })
        .await
        .map_err(|e| e.to_string())?;

    let parsed = resp
        .parsed_json
        .ok_or_else(|| "AI did not return CsvProfile JSON".to_string())?;
    let profile: CsvProfile = serde_json::from_value(parsed)
        .map_err(|err| format!("AI returned invalid CsvProfile schema: {err}"))?;

    let rows = parse_bank_csv(&sample, "preview", &profile)?;
    Ok((profile, rows.len()))
}

// ---------------------------------------------------------------------------
// Node 1: ledger_record_document
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct RecordDocumentStepConfig {
    vendor: String,
    #[serde(default)]
    invoice_date: Option<String>,
    amount_eur: JsonValue,
    #[serde(default)]
    is_income: bool,
    #[serde(default)]
    external_id: Option<String>,
    #[serde(default = "default_source")]
    source: String,
    #[serde(default = "default_true")]
    create_provisional: bool,
    #[serde(default)]
    category_id: Option<String>,
    #[serde(default)]
    essentiality: Option<String>,
    #[serde(default)]
    extracted_json: Option<JsonValue>,
    #[serde(default = "default_true")]
    archive_pdf: bool,
}

fn default_source() -> String {
    "email".to_string()
}

const fn default_true() -> bool {
    true
}

/// Stateless node that records an extracted invoice/receipt into `finance_documents`,
/// archives any workspace PDF permanently under `<data_dir>/documents/`, and reconciles
/// or creates a provisional `finance_ledger_entries` row.
#[derive(Clone)]
pub struct LedgerRecordDocumentNode {
    store: Arc<dyn FinanceStore>,
    documents_dir: PathBuf,
}

impl LedgerRecordDocumentNode {
    #[must_use]
    pub fn new(store: Arc<dyn FinanceStore>, documents_dir: PathBuf) -> Self {
        Self {
            store,
            documents_dir,
        }
    }
}

#[async_trait]
impl NodeHandler for LedgerRecordDocumentNode {
    fn descriptor(&self) -> NodeTypeDescriptor {
        NodeTypeDescriptor {
            type_id: RECORD_DOCUMENT_NODE_ID.to_string(),
            display_name: "Record Invoice / Document".to_string(),
            description: "Saves an extracted invoice into the finance ledger, archives workspace PDFs permanently, and auto-reconciles with bank rows."
                .to_string(),
            config_schema: vec![
                ConfigFieldSchema {
                    key: "vendor".to_string(),
                    label: "Vendor / Merchant".to_string(),
                    field_type: ConfigFieldType::String,
                    required: true,
                    supports_templates: true,
                    default_value: Some(json!("{{ steps.extract.vendor }}")),
                    description: "Merchant or billing provider name.".to_string(),
                },
                ConfigFieldSchema {
                    key: "invoice_date".to_string(),
                    label: "Invoice Date (YYYY-MM-DD)".to_string(),
                    field_type: ConfigFieldType::String,
                    required: false,
                    supports_templates: true,
                    default_value: Some(json!("{{ steps.extract.invoice_date | default(\"\") }}")),
                    description: "ISO date of the invoice (defaults to today UTC if empty)."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "amount_eur".to_string(),
                    label: "Amount (EUR)".to_string(),
                    field_type: ConfigFieldType::String,
                    required: true,
                    supports_templates: true,
                    default_value: Some(json!("{{ steps.extract.amount_eur }}")),
                    description: "Total EUR amount (e.g. \"14.99\" or \"14,99\").".to_string(),
                },
                ConfigFieldSchema {
                    key: "external_id".to_string(),
                    label: "Deduplication Key (optional)".to_string(),
                    field_type: ConfigFieldType::String,
                    required: false,
                    supports_templates: true,
                    default_value: Some(json!("{{ trigger.message_id | default(\"\") }}")),
                    description: "Unique external ID (e.g. email Message-ID) preventing duplicates."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "create_provisional".to_string(),
                    label: "Create Provisional Expense".to_string(),
                    field_type: ConfigFieldType::Boolean,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!(true)),
                    description: "Create a provisional ledger entry immediately (uncheck for month-end consolidated receipts like EV sessions)."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "category_id".to_string(),
                    label: "Category ID (optional)".to_string(),
                    field_type: ConfigFieldType::String,
                    required: false,
                    supports_templates: true,
                    default_value: Some(json!("{{ steps.extract.category_id | default(\"\") }}")),
                    description: "Optional category ID (e.g. housing_utilities, shopping)."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "essentiality".to_string(),
                    label: "Essentiality (optional)".to_string(),
                    field_type: ConfigFieldType::String,
                    required: false,
                    supports_templates: true,
                    default_value: Some(json!("{{ steps.extract.essentiality | default(\"\") }}")),
                    description: "essential, non_essential, or excluded.".to_string(),
                },
                ConfigFieldSchema {
                    key: "archive_pdf".to_string(),
                    label: "Archive Workspace PDF".to_string(),
                    field_type: ConfigFieldType::Boolean,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!(true)),
                    description: "Copy workspace *.pdf files permanently into /data/documents/."
                        .to_string(),
                },
            ],
            outputs_schema: vec![
                OutputFieldSchema {
                    key: "document_id".to_string(),
                    description: "Saved finance_documents UUID.".to_string(),
                },
                OutputFieldSchema {
                    key: "ledger_entry_id".to_string(),
                    description: "Created or reconciled ledger entry ID (or null).".to_string(),
                },
                OutputFieldSchema {
                    key: "reconciled".to_string(),
                    description: "True if matched against an existing bank row.".to_string(),
                },
                OutputFieldSchema {
                    key: "year_month".to_string(),
                    description: "YYYY-MM month of the invoice.".to_string(),
                },
            ],
        }
    }

    async fn execute(&self, ctx: &NodeContext, config: &JsonValue) -> NodeOutcome {
        let step_cfg: RecordDocumentStepConfig = match serde_json::from_value(config.clone()) {
            Ok(cfg) => cfg,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: format!("invalid ledger_record_document config: {err}"),
                };
            }
        };

        let raw_amount = match &step_cfg.amount_eur {
            JsonValue::String(s) => s.clone(),
            JsonValue::Number(n) => n.to_string(),
            _ => {
                return NodeOutcome::FailPermanent {
                    reason: "ledger_record_document 'amount_eur' must be a string or number"
                        .to_string(),
                };
            }
        };
        let Some(parsed_cents) = parse_eur_to_cents(&raw_amount, ".", None) else {
            return NodeOutcome::FailPermanent {
                reason: format!("could not parse amount_eur '{raw_amount}'"),
            };
        };
        let amount_cents = if step_cfg.is_income {
            parsed_cents.abs()
        } else {
            -parsed_cents.abs()
        };

        let invoice_date = step_cfg
            .invoice_date
            .as_deref()
            .and_then(|d| parse_date_iso(d, "%Y-%m-%d"))
            .unwrap_or_else(current_date_iso_utc);
        let year_month = invoice_date.chars().take(7).collect::<String>();

        // Archive first PDF from workspace if requested.
        let mut artifact_path: Option<String> = None;
        if step_cfg.archive_pdf
            && let Ok(files) = ctx.workspace.list_files().await
            && let Some(pdf_name) = files
                .into_iter()
                .find(|f| f.to_ascii_lowercase().ends_with(".pdf"))
            && let Ok(bytes) = ctx.workspace.read_bytes(&pdf_name).await
        {
            let folder_id = Uuid::now_v7().to_string();
            let base_name = pdf_name.rsplit('/').next().unwrap_or(&pdf_name);
            let target_dir = self.documents_dir.join(&folder_id);
            let target_file = target_dir.join(base_name);
            if tokio::fs::create_dir_all(&target_dir).await.is_ok()
                && tokio::fs::write(&target_file, &bytes).await.is_ok()
            {
                artifact_path = Some(format!("{folder_id}/{base_name}"));
            }
        }

        let external_id = step_cfg
            .external_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let category_id = step_cfg
            .category_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let essentiality = step_cfg
            .essentiality
            .as_deref()
            .and_then(|s| Essentiality::from_str(s).ok());

        let req = RecordDocumentRequest {
            job_id: Some(ctx.job_id.to_string()),
            source: step_cfg.source,
            external_id,
            vendor: step_cfg.vendor,
            invoice_date: invoice_date.clone(),
            amount_cents,
            currency: "EUR".to_string(),
            extracted_json: step_cfg.extracted_json.unwrap_or_else(|| json!({})),
            artifact_path,
            create_provisional: step_cfg.create_provisional,
            category_id,
            essentiality,
        };

        match self.store.record_document_and_reconcile(&req).await {
            Ok(res) => NodeOutcome::ContinueWithOutput {
                output: json!({
                    "document_id": res.document.id,
                    "ledger_entry_id": res.ledger_entry_id,
                    "deduplicated": res.deduplicated,
                    "reconciled": res.reconciled,
                    "match_status": res.document.match_status.as_str(),
                    "amount_cents": res.document.amount_cents,
                    "invoice_date": invoice_date,
                    "year_month": year_month,
                }),
            },
            Err(err) => NodeOutcome::FailPermanent {
                reason: format!("failed to record finance document: {err}"),
            },
        }
    }
}

// ---------------------------------------------------------------------------
// Node 2: ledger_classify
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct ClassifyStepConfig {
    #[serde(default)]
    entry_id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default = "default_classify_limit")]
    limit: u32,
}

const fn default_classify_limit() -> u32 {
    25
}

/// Stateless node running the 3-tier Rules -> Memory -> OpenRouter classification waterfall.
#[derive(Clone)]
pub struct LedgerClassifyNode {
    store: Arc<dyn FinanceStore>,
    ai: AiClient,
}

impl LedgerClassifyNode {
    #[must_use]
    pub fn new(store: Arc<dyn FinanceStore>, ai: AiClient) -> Self {
        Self { store, ai }
    }
}

#[async_trait]
impl NodeHandler for LedgerClassifyNode {
    fn descriptor(&self) -> NodeTypeDescriptor {
        NodeTypeDescriptor {
            type_id: CLASSIFY_NODE_ID.to_string(),
            display_name: "Classify Ledger Expenses".to_string(),
            description: "Runs Rules -> Merchant Memory -> OpenRouter AI classification on one entry or all unclassified entries."
                .to_string(),
            config_schema: vec![
                ConfigFieldSchema {
                    key: "entry_id".to_string(),
                    label: "Ledger Entry ID (optional)".to_string(),
                    field_type: ConfigFieldType::String,
                    required: false,
                    supports_templates: true,
                    default_value: Some(json!("{{ steps.record.ledger_entry_id | default(\"\") }}")),
                    description: "Specific entry ID to classify; leave empty to classify all unclassified entries."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "model".to_string(),
                    label: "OpenRouter Model Override (optional)".to_string(),
                    field_type: ConfigFieldType::String,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!("google/gemini-3.1-flash-lite")),
                    description: "Optional model ID override for Tier-3 AI classification."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "limit".to_string(),
                    label: "Batch Limit".to_string(),
                    field_type: ConfigFieldType::Integer,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!(25)),
                    description: "Maximum unclassified entries to process when entry_id is omitted."
                        .to_string(),
                },
            ],
            outputs_schema: vec![
                OutputFieldSchema {
                    key: "classified_count".to_string(),
                    description: "Number of entries classified.".to_string(),
                },
                OutputFieldSchema {
                    key: "needs_review_count".to_string(),
                    description: "Number of classified entries flagged for human review."
                        .to_string(),
                },
            ],
        }
    }

    async fn execute(&self, _ctx: &NodeContext, config: &JsonValue) -> NodeOutcome {
        let step_cfg: ClassifyStepConfig = match serde_json::from_value(config.clone()) {
            Ok(cfg) => cfg,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: format!("invalid ledger_classify config: {err}"),
                };
            }
        };

        let target_ids: Vec<String> = if let Some(id) = step_cfg
            .entry_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            vec![id.to_string()]
        } else {
            match self
                .store
                .list_ledger_entries(&LedgerQueryFilter {
                    limit: step_cfg.limit.clamp(1, 100),
                    ..Default::default()
                })
                .await
            {
                Ok(entries) => entries
                    .into_iter()
                    .filter(|e| e.classification_source == ClassificationSource::Unclassified)
                    .map(|e| e.id)
                    .collect(),
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("failed to list unclassified entries: {err}"),
                    };
                }
            }
        };

        let mut classified_count = 0usize;
        let mut needs_review_count = 0usize;

        for id in target_ids {
            match classify_entry_waterfall(
                &self.ai,
                self.store.as_ref(),
                &id,
                step_cfg.model.as_deref(),
            )
            .await
            {
                Ok(updated) => {
                    classified_count += 1;
                    if updated.needs_review {
                        needs_review_count += 1;
                    }
                }
                Err(err) => {
                    tracing::warn!(entry_id = %id, %err, "failed to classify ledger entry");
                }
            }
        }

        NodeOutcome::ContinueWithOutput {
            output: json!({
                "classified_count": classified_count,
                "needs_review_count": needs_review_count,
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// Node 3: budget_check
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct BudgetCheckStepConfig {
    #[serde(default)]
    year_month: Option<String>,
}

/// Stateless node evaluating monthly EUR budgets (e.g. non-essential cap) and
/// formatting a Telegram-ready alert message whenever a new threshold is crossed.
#[derive(Clone)]
pub struct BudgetCheckNode {
    store: Arc<dyn FinanceStore>,
}

impl BudgetCheckNode {
    #[must_use]
    pub fn new(store: Arc<dyn FinanceStore>) -> Self {
        Self { store }
    }
}

#[async_trait]
impl NodeHandler for BudgetCheckNode {
    fn descriptor(&self) -> NodeTypeDescriptor {
        NodeTypeDescriptor {
            type_id: BUDGET_CHECK_NODE_ID.to_string(),
            display_name: "Check Monthly Budgets".to_string(),
            description: "Evaluates monthly EUR budgets (including non-essential cap) and outputs deduplicated Telegram alerts."
                .to_string(),
            config_schema: vec![ConfigFieldSchema {
                key: "year_month".to_string(),
                label: "Month (YYYY-MM, optional)".to_string(),
                field_type: ConfigFieldType::String,
                required: false,
                supports_templates: true,
                default_value: Some(json!("{{ steps.record.year_month | default(\"\") }}")),
                description: "Month to check (defaults to current UTC month YYYY-MM).".to_string(),
            }],
            outputs_schema: vec![
                OutputFieldSchema {
                    key: "has_alerts".to_string(),
                    description: "Boolean: true if at least one new budget threshold was crossed."
                        .to_string(),
                },
                OutputFieldSchema {
                    key: "alert_count".to_string(),
                    description: "Number of newly crossed budget alerts.".to_string(),
                },
                OutputFieldSchema {
                    key: "message_html".to_string(),
                    description: "Formatted HTML summary ready for telegram_sender.".to_string(),
                },
                OutputFieldSchema {
                    key: "non_essential_eur".to_string(),
                    description: "Month-to-date non-essential spending formatted in EUR."
                        .to_string(),
                },
            ],
        }
    }

    async fn execute(&self, _ctx: &NodeContext, config: &JsonValue) -> NodeOutcome {
        let step_cfg: BudgetCheckStepConfig = if config.is_null() {
            BudgetCheckStepConfig { year_month: None }
        } else {
            match serde_json::from_value(config.clone()) {
                Ok(cfg) => cfg,
                Err(err) => {
                    return NodeOutcome::FailPermanent {
                        reason: format!("invalid budget_check config: {err}"),
                    };
                }
            }
        };

        let year_month = step_cfg
            .year_month
            .as_deref()
            .map(str::trim)
            .filter(|s| s.len() == 7 && s.as_bytes()[4] == b'-')
            .map(ToString::to_string)
            .unwrap_or_else(current_year_month_utc);

        let alerts = match self
            .store
            .evaluate_and_record_budget_alerts(&year_month)
            .await
        {
            Ok(a) => a,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: format!("failed to evaluate budgets: {err}"),
                };
            }
        };

        let summary = match self.store.monthly_summary(&year_month).await {
            Ok(s) => s,
            Err(err) => {
                return NodeOutcome::FailPermanent {
                    reason: format!("failed to load monthly summary: {err}"),
                };
            }
        };

        let message_html =
            format_budget_alerts_html(&year_month, &alerts, summary.non_essential_cents);

        NodeOutcome::ContinueWithOutput {
            output: json!({
                "year_month": year_month,
                "has_alerts": !alerts.is_empty(),
                "alert_count": alerts.len(),
                "alerts": alerts,
                "non_essential_eur": format_eur_cents(summary.non_essential_cents),
                "essential_eur": format_eur_cents(summary.essential_cents),
                "message_html": message_html,
            }),
        }
    }
}

/// Formats newly crossed budget alerts into a concise Telegram HTML message.
#[must_use]
pub fn format_budget_alerts_html(
    year_month: &str,
    alerts: &[caviar_protocol::BudgetAlertEvent],
    non_essential_cents: i64,
) -> String {
    if alerts.is_empty() {
        return String::new();
    }
    let mut lines = vec![format!("<b>Budget Alert ({year_month})</b>")];
    for a in alerts {
        lines.push(format!(
            "• <b>{}</b>: {} / {} ({:.0}%, crossed {}%)",
            a.budget_name,
            format_eur_cents(a.spent_cents),
            format_eur_cents(a.limit_cents),
            a.percent_used,
            a.threshold_pct
        ));
    }
    lines.push(format!(
        "Total non-essential this month: <b>{}</b>",
        format_eur_cents(non_essential_cents)
    ));
    lines.join("\n")
}
