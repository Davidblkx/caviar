//! Built-in triggers and workflow nodes for Caviar.
//!
//! MVP workflow (`ev_charging_invoice`):
//! 1. [`protonmail_imap::ProtonMailImapTrigger`] — polls Proton Mail Bridge IMAP
//! 2. [`pdf_parser::PdfParserNode`] — extracts PDF text via `pdftotext -layout`
//! 3. [`ev_invoice_extractor::EvInvoiceExtractorNode`] — extracts amount/kWh/date into `message.json`
//! 4. [`telegram_sender::TelegramSenderNode`] — sends Telegram alert with retry semantics
//! 5. [`cleanup::CleanupNode`] — records history summary and removes job workspace

pub mod cleanup;
pub mod ev_invoice_extractor;
pub mod pdf_parser;
pub mod protonmail_imap;
pub mod telegram_sender;

use std::sync::Arc;
use std::time::Duration;

use caviar_core::{CaviarConfig, RetryPolicy, Workflow};
use thiserror::Error;

pub use cleanup::CleanupNode;
pub use ev_invoice_extractor::{
    EvInvoiceExtractorConfig, EvInvoiceExtractorNode, ExtractedInvoice, MESSAGE_FILE,
    NotificationMessage,
};
pub use pdf_parser::{
    ParsedPdf, ParsedPdfPage, PdfExtractError, PdfExtractor, PdfParserConfig, PdfParserNode,
    PdftotextExtractor,
};
pub use protonmail_imap::{
    AsyncImapFetcher, EMAIL_METADATA_FILE, EmailMetadata, ImapError, ImapFetchBatch, ImapFetcher,
    ImapTlsMode, ProtonMailImapConfig, ProtonMailImapTrigger, ProtonSidecarClient, RawImapMessage,
    SIDECAR_TOKEN_HEADER, SidecarClientError,
};
pub use telegram_sender::{
    TELEGRAM_RESULT_FILE, TelegramDeliveryResult, TelegramSenderConfig, TelegramSenderNode,
};

/// Default topic for the EV charging invoice workflow.
pub const TOPIC_EV_CHARGING_INVOICE: &str = "ev_charging_invoice";

/// Errors produced when assembling built-in nodes or workflows from [`CaviarConfig`].
#[derive(Debug, Error)]
pub enum NodeBuildError {
    #[error("configuration error: {0}")]
    Config(#[from] caviar_core::ConfigError),

    #[error("extractor configuration error: {0}")]
    Extractor(#[from] ev_invoice_extractor::ExtractorConfigError),

    #[error("telegram client error: {0}")]
    Telegram(#[from] telegram_sender::TelegramClientError),
}

/// Runtime secrets supplied via environment variables (kept separate from `config.toml`).
#[derive(Debug, Default, Clone)]
pub struct NodeSecrets {
    pub imap_username: Option<String>,
    pub imap_password: Option<String>,
    pub sidecar_token: Option<String>,
    pub telegram_bot_token: Option<String>,
    pub telegram_chat_id: Option<String>,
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
