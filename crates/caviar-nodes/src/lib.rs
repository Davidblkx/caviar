//! Built-in triggers and workflow nodes for Caviar.
//!
//! MVP workflow (`ev_charging_invoice`):
//! 1. [`protonmail_imap::ProtonMailImapTrigger`] — polls Proton Mail Bridge IMAP
//! 2. [`pdf_parser::PdfParserNode`] — extracts PDF text via `pdftotext -layout`
//! 3. [`ev_invoice_extractor::EvInvoiceExtractorNode`] — extracts amount/kWh/date into `message.json`
//! 4. [`telegram_sender::TelegramSenderNode`] — sends Telegram alert with retry semantics
//! 5. [`cleanup::CleanupNode`] — records history summary and removes job workspace

pub mod ai_prompt;
pub mod cleanup;
pub mod ev_invoice_extractor;
pub mod finance;
pub mod human_input;
pub mod pdf_parser;
pub mod protonmail_imap;
pub mod regex_extractor;
pub mod telegram_sender;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use caviar_core::engine::now_epoch_ms;
use caviar_core::{
    CaviarConfig, FinanceStore, NodeCatalog, RetryPolicy, StoreError, TriggerCatalog, Workflow,
    WorkflowStore,
};
use caviar_protocol::{StepRetryPolicy, WorkflowDefinition, WorkflowStepDef, WorkflowTriggerDef};
use serde_json::{Map, json};
use thiserror::Error;

pub use ai_prompt::{
    AiClient, AiClientConfig, AiClientError, AiCompletionRequest, AiCompletionResponse,
    AiPromptNode, AiUsage,
};
pub use cleanup::CleanupNode;
pub use ev_invoice_extractor::{
    EvInvoiceExtractorConfig, EvInvoiceExtractorNode, ExtractedInvoice, MESSAGE_FILE,
    NotificationMessage,
};
pub use finance::{
    BudgetCheckNode, LedgerClassifyNode, LedgerRecordDocumentNode, classify_entry_waterfall,
    current_date_iso_utc, current_year_month_utc, detect_csv_profile_with_ai,
    format_budget_alerts_html,
};
pub use human_input::HumanInputNode;
pub use pdf_parser::{
    ParsedPdf, ParsedPdfPage, PdfExtractError, PdfExtractor, PdfParserConfig, PdfParserNode,
    PdftotextExtractor,
};
pub use protonmail_imap::{
    AsyncImapFetcher, EMAIL_METADATA_FILE, EmailMetadata, ImapError, ImapFetchBatch, ImapFetcher,
    ImapTlsMode, ProtonMailImapConfig, ProtonMailImapTrigger, ProtonSidecarClient, RawImapMessage,
    SIDECAR_TOKEN_HEADER, SidecarClientError,
};
pub use regex_extractor::{RegexExtractorHandler, RegexExtractorStepConfig, RegexFieldSpec};
pub use telegram_sender::{
    TELEGRAM_RESULT_FILE, TelegramDeliveryResult, TelegramSenderConfig, TelegramSenderNode,
};

/// Default topic for the EV charging invoice workflow.
pub const TOPIC_EV_CHARGING_INVOICE: &str = "ev_charging_invoice";

/// Installs the `ring` crypto provider as the process-wide `rustls` default (idempotent).
///
/// Required by `reqwest` 0.13 when built with `rustls-no-provider` so it reuses
/// `ring` without pulling in a second crypto backend.
#[allow(deprecated)]
pub(crate) fn ensure_rustls_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Errors produced when assembling built-in nodes or workflows from [`CaviarConfig`].
#[derive(Debug, Error)]
pub enum NodeBuildError {
    #[error("configuration error: {0}")]
    Config(#[from] caviar_core::ConfigError),

    #[error("extractor configuration error: {0}")]
    Extractor(#[from] ev_invoice_extractor::ExtractorConfigError),

    #[error("telegram client error: {0}")]
    Telegram(#[from] telegram_sender::TelegramClientError),

    #[error("AI client error: {0}")]
    Ai(#[from] ai_prompt::AiClientError),

    #[error("storage error: {0}")]
    Store(#[from] StoreError),
}

/// Runtime secrets supplied via environment variables (kept separate from `config.toml`).
#[derive(Debug, Default, Clone)]
pub struct NodeSecrets {
    pub imap_username: Option<String>,
    pub imap_password: Option<String>,
    pub sidecar_token: Option<String>,
    pub telegram_bot_token: Option<String>,
    pub telegram_chat_id: Option<String>,
    pub ai_api_key: Option<String>,
    pub ai_base_url: Option<String>,
    pub ai_default_model: Option<String>,
}

impl NodeSecrets {
    /// Reads built-in node secrets from process environment variables.
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            imap_username: non_empty_env("CAVIAR_IMAP_USERNAME"),
            imap_password: non_empty_env("CAVIAR_IMAP_PASSWORD"),
            sidecar_token: non_empty_env("CAVIAR_SIDECAR_TOKEN"),
            telegram_bot_token: non_empty_env("CAVIAR_TELEGRAM_BOT_TOKEN"),
            telegram_chat_id: non_empty_env("CAVIAR_TELEGRAM_CHAT_ID"),
            ai_api_key: non_empty_env("CAVIAR_AI_API_KEY")
                .or_else(|| non_empty_env("OPENROUTER_API_KEY")),
            ai_base_url: non_empty_env("CAVIAR_AI_BASE_URL"),
            ai_default_model: non_empty_env("CAVIAR_AI_DEFAULT_MODEL"),
        }
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// Builds [`ProtonMailImapConfig`] from `CaviarConfig` merged with [`NodeSecrets`].
pub fn load_protonmail_config(
    config: &CaviarConfig,
    secrets: &NodeSecrets,
) -> Result<ProtonMailImapConfig, NodeBuildError> {
    let mut cfg: ProtonMailImapConfig = config
        .trigger_config(protonmail_imap::TRIGGER_ID)?
        .unwrap_or_default();
    if let Some(user) = &secrets.imap_username {
        cfg.username = user.clone();
    }
    if let Some(pass) = &secrets.imap_password {
        cfg.password = pass.clone();
    }
    if let Some(tok) = &secrets.sidecar_token {
        cfg.sidecar_token = Some(tok.clone());
    }
    Ok(cfg)
}

/// Builds the complete `ev_charging_invoice` [`Workflow`] from [`CaviarConfig`] and [`NodeSecrets`].
///
/// The default EV charging workflow reads directly from the email body (`email.json`),
/// leaving [`PdfParserNode`] available for PDF-based workflows.
pub fn build_ev_invoice_workflow(
    config: &CaviarConfig,
    secrets: &NodeSecrets,
) -> Result<Workflow, NodeBuildError> {
    let extractor_cfg: EvInvoiceExtractorConfig = config
        .node_config(ev_invoice_extractor::NODE_ID)?
        .unwrap_or_default();
    let mut telegram_cfg: TelegramSenderConfig = config
        .node_config(telegram_sender::NODE_ID)?
        .unwrap_or_default();
    if let Some(token) = &secrets.telegram_bot_token {
        telegram_cfg.bot_token = token.clone();
    }
    if let Some(chat_id) = &secrets.telegram_chat_id {
        telegram_cfg.chat_id = chat_id.clone();
    }

    let topic = config
        .trigger_config::<ProtonMailImapConfig>(protonmail_imap::TRIGGER_ID)?
        .map(|t| t.topic)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| TOPIC_EV_CHARGING_INVOICE.to_string());

    let telegram_retry = RetryPolicy::new(
        config.worker.default_max_attempts.max(1),
        Duration::from_secs(30),
        Duration::from_secs(3600),
    );

    let workflow = Workflow::new("ev_charging_invoice", topic)
        .add_step(Arc::new(EvInvoiceExtractorNode::from_config(
            extractor_cfg,
        )?))
        .add_step_with_retry(
            Arc::new(TelegramSenderNode::from_config(telegram_cfg)?),
            telegram_retry,
        )
        .add_step(Arc::new(CleanupNode));

    Ok(workflow)
}

/// Builds an [`AiClient`] from `nodes.ai_prompt` merged with [`NodeSecrets`].
pub fn build_ai_client(
    config: &CaviarConfig,
    secrets: &NodeSecrets,
) -> Result<AiClient, NodeBuildError> {
    let mut ai_cfg: AiClientConfig = config.node_config(ai_prompt::NODE_ID)?.unwrap_or_default();
    if let Some(key) = &secrets.ai_api_key {
        ai_cfg.api_key = key.clone();
    }
    if let Some(base_url) = &secrets.ai_base_url {
        ai_cfg.api_base_url = base_url.clone();
    }
    if let Some(model) = &secrets.ai_default_model {
        ai_cfg.default_model = model.clone();
    }
    Ok(AiClient::from_config(ai_cfg)?)
}

/// Builds the default [`NodeCatalog`] containing all built-in stateless node handlers
/// (`ai_prompt`, `cleanup`, `human_input`, `pdf_parser`, `regex_extractor`, `telegram_sender`).
pub fn build_builtin_node_catalog(
    config: &CaviarConfig,
    secrets: &NodeSecrets,
) -> Result<NodeCatalog, NodeBuildError> {
    let pdf_cfg: PdfParserConfig = config.node_config(pdf_parser::NODE_ID)?.unwrap_or_default();
    let mut telegram_cfg: TelegramSenderConfig = config
        .node_config(telegram_sender::NODE_ID)?
        .unwrap_or_default();
    if let Some(token) = &secrets.telegram_bot_token {
        telegram_cfg.bot_token = token.clone();
    }
    if let Some(chat_id) = &secrets.telegram_chat_id {
        telegram_cfg.chat_id = chat_id.clone();
    }

    let telegram_node = Arc::new(TelegramSenderNode::from_config(telegram_cfg)?);
    let ai_client = build_ai_client(config, secrets)?;

    let mut catalog = NodeCatalog::new();
    catalog.register(Arc::new(PdfParserNode::from_config(pdf_cfg)));
    catalog.register(Arc::new(RegexExtractorHandler));
    catalog.register(Arc::new(AiPromptNode::new(ai_client)));
    catalog.register(Arc::new(HumanInputNode::new(Some(telegram_node.clone()))));
    catalog.register(telegram_node);
    catalog.register(Arc::new(CleanupNode));
    Ok(catalog)
}

/// Builds the full built-in [`NodeCatalog`] including the SQLite-backed personal
/// finance nodes (`ledger_record_document`, `ledger_classify`, `budget_check`).
pub fn build_builtin_node_catalog_with_finance(
    config: &CaviarConfig,
    secrets: &NodeSecrets,
    finance_store: Arc<dyn FinanceStore>,
    documents_dir: PathBuf,
) -> Result<NodeCatalog, NodeBuildError> {
    let mut catalog = build_builtin_node_catalog(config, secrets)?;
    let ai_client = build_ai_client(config, secrets)?;
    catalog.register(Arc::new(LedgerRecordDocumentNode::new(
        finance_store.clone(),
        documents_dir,
    )));
    catalog.register(Arc::new(LedgerClassifyNode::new(
        finance_store.clone(),
        ai_client,
    )));
    catalog.register(Arc::new(BudgetCheckNode::new(finance_store)));
    Ok(catalog)
}

/// Builds the default [`TriggerCatalog`] containing all built-in trigger handlers
/// (`protonmail_imap`).
#[must_use]
pub fn build_builtin_trigger_catalog(proton_cfg: ProtonMailImapConfig) -> TriggerCatalog {
    let mut catalog = TriggerCatalog::new();
    catalog.register(Arc::new(ProtonMailImapTrigger::from_config(proton_cfg)));
    catalog
}

/// Constructs the default DB-backed `ev_charging_invoice` [`WorkflowDefinition`]
/// migrated from any existing `config.toml` trigger/extractor settings.
pub fn build_default_ev_workflow_definition(
    config: &CaviarConfig,
) -> Result<WorkflowDefinition, NodeBuildError> {
    let proton_cfg: ProtonMailImapConfig = config
        .trigger_config(protonmail_imap::TRIGGER_ID)?
        .unwrap_or_default();
    let extractor_cfg: EvInvoiceExtractorConfig = config
        .node_config(ev_invoice_extractor::NODE_ID)?
        .unwrap_or_default();

    let mut fields = Map::new();
    fields.insert(
        "amount".to_string(),
        json!({
            "regex": extractor_cfg.amount_regex,
            "required": true,
            "normalize_decimal": true
        }),
    );
    if let Some(kwh_re) = extractor_cfg
        .kwh_regex
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        fields.insert(
            "kwh".to_string(),
            json!({
                "regex": kwh_re,
                "required": false,
                "normalize_decimal": true
            }),
        );
    }
    if let Some(date_re) = extractor_cfg
        .date_regex
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        fields.insert(
            "date".to_string(),
            json!({
                "regex": date_re,
                "required": false
            }),
        );
    }

    let currency = extractor_cfg.currency;
    let now = now_epoch_ms();
    let message_template = format!(
        "<b>EV Charging Session</b>\n\
         Amount: <b>{{{{ steps.extract.amount }}}} {currency}</b>\n\
         Energy: {{{{ steps.extract.kwh | default(\"N/A\") }}}} kWh\n\
         Date: {{{{ steps.extract.date | default(\"N/A\") }}}}\n\
         Subject: {{{{ trigger.subject }}}}"
    );

    Ok(WorkflowDefinition {
        id: TOPIC_EV_CHARGING_INVOICE.to_string(),
        name: "EV Charging Invoice Alert".to_string(),
        enabled: proton_cfg.enabled,
        version: 1,
        trigger: WorkflowTriggerDef {
            trigger_type: protonmail_imap::TRIGGER_ID.to_string(),
            schedule_secs: Some(proton_cfg.poll_interval_secs.max(60)),
            config: json!({
                "folder": proton_cfg.folder,
                "lookback_hours": proton_cfg.lookback_hours,
                "sender_filter": proton_cfg.sender_filter,
                "subject_contains": proton_cfg.subject_contains,
                "require_pdf": proton_cfg.require_pdf,
            }),
        },
        steps: vec![
            WorkflowStepDef {
                id: "extract".to_string(),
                node_type: regex_extractor::NODE_ID.to_string(),
                name: "Extract EV Charging Totals".to_string(),
                config: json!({
                    "input_text": "{{ trigger.body_text }}",
                    "fields": fields,
                }),
                retry_policy: None,
                when: None,
            },
            WorkflowStepDef {
                id: "notify".to_string(),
                node_type: telegram_sender::NODE_ID.to_string(),
                name: "Send Telegram Alert".to_string(),
                config: json!({
                    "format": "html",
                    "text": message_template,
                }),
                retry_policy: Some(StepRetryPolicy {
                    max_attempts: config.worker.default_max_attempts.max(1),
                    base_delay_secs: 30,
                    max_delay_secs: 3600,
                }),
                when: None,
            },
            WorkflowStepDef {
                id: "cleanup".to_string(),
                node_type: cleanup::NODE_ID.to_string(),
                name: "Cleanup Workspace".to_string(),
                config: json!({
                    "summary": {
                        "amount": "{{ steps.extract.amount }}",
                        "currency": currency,
                        "kwh": "{{ steps.extract.kwh | default(null) }}",
                        "date": "{{ steps.extract.date | default(null) }}",
                        "telegram_message_id": "{{ steps.notify.message_id }}",
                    }
                }),
                retry_policy: None,
                when: None,
            },
        ],
        created_at_ms: now,
        updated_at_ms: now,
    })
}

/// Seeds the default `ev_charging_invoice` workflow into SQLite on first boot
/// (only when the `workflows` table is completely empty).
pub async fn seed_default_workflow_if_empty(
    store: &dyn WorkflowStore,
    config: &CaviarConfig,
) -> Result<bool, NodeBuildError> {
    if !store.list_workflows().await?.is_empty() {
        return Ok(false);
    }

    let workflow = build_default_ev_workflow_definition(config)?;
    store.create_workflow(&workflow).await?;
    tracing::info!(
        workflow_id = %workflow.id,
        enabled = workflow.enabled,
        "seeded default dynamic workflow into SQLite from configuration"
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use caviar_core::ConfigManager;
    use caviar_core::config::{ENV_PREFIX, NestedEnvConfigLayer};

    #[test]
    fn loads_default_configs_from_bakunin_config_without_panicking() {
        let manager = ConfigManager::with_env_layer(
            None,
            false,
            NestedEnvConfigLayer::from_pairs(ENV_PREFIX, vec![]),
        )
        .expect("manager");
        let cfg = manager.load().expect("load defaults");
        let secrets = NodeSecrets::default();

        let imap = load_protonmail_config(&cfg, &secrets).expect("load protonmail config");
        assert_eq!(imap.tls_mode, ImapTlsMode::Starttls);
        assert_eq!(imap.host, "protonmail-bridge");

        let workflow = build_ev_invoice_workflow(&cfg, &secrets).expect("build ev workflow");
        assert_eq!(workflow.topic, TOPIC_EV_CHARGING_INVOICE);
        assert_eq!(workflow.steps.len(), 3);
    }
}
