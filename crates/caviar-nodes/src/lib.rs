//! Built-in triggers and workflow nodes for Caviar.
//!
//! Planned MVP nodes (Milestone 2):
//! - `protonmail_imap` (trigger)
//! - `pdf_parser`
//! - `ev_invoice_extractor`
//! - `telegram_sender`
//! - `cleanup`

use thiserror::Error;

/// Identifier for the EV charging invoice workflow topic.
pub const TOPIC_EV_CHARGING_INVOICE: &str = "ev_charging_invoice";

/// Error type for built-in node implementations.
#[derive(Debug, Error)]
pub enum NodeError {
    #[error("node '{0}' is not implemented yet")]
    NotImplemented(&'static str),
}
