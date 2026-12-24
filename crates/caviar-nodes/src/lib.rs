//! Caviar nodes: built-in workflow node implementations.

use std::sync::Arc;

use caviar_core::node::{NodeRegistry, RegistryError};

pub mod external;
pub mod files;
pub mod finance;
pub mod flow;
pub mod gemini;
pub mod gemini_decision;
pub mod human;
pub mod notifications;
pub mod packages;
pub mod proton;
pub mod sql;
pub mod tickets;
mod util;
mod web_push;

pub use util::extract_json_value;

/// Version of this crate, as declared in the workspace manifest.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Registers `start`, `end`, `switch`, `emit_event`, `deduplicate`, `delay`, `transform`,
/// `merge`, `for_each`, `invoke_workflow`, `await_validation`, `await_input` and `file_upload`.
pub fn register_flow_and_human_nodes(registry: &mut NodeRegistry) -> Result<(), RegistryError> {
    registry.register(Arc::new(flow::Start))?;
    registry.register(Arc::new(flow::End))?;
    registry.register(Arc::new(flow::Switch))?;
    registry.register(Arc::new(flow::EmitEvent))?;
    registry.register(Arc::new(flow::Deduplicate))?;
    registry.register(Arc::new(flow::Delay))?;
    registry.register(Arc::new(flow::Transform))?;
    registry.register(Arc::new(flow::Merge))?;
    registry.register(Arc::new(flow::ForEach))?;
    registry.register(Arc::new(flow::InvokeWorkflow))?;
    registry.register(Arc::new(human::AwaitValidation))?;
    registry.register(Arc::new(human::AwaitInput))?;
    registry.register(Arc::new(human::FileUpload))?;
    Ok(())
}

/// Registers `proton_mail_reader`, `proton_mail_download`, `pdf_reader`, `csv_reader`,
/// `backup`, `sql_query`, `openrouter`, `gemini`, `gemini_decision`, `telegram`, `notify` and
/// `request`. HTTP nodes share `http`.
pub fn register_io_external_nodes(
    registry: &mut NodeRegistry,
    http: reqwest::Client,
) -> Result<(), RegistryError> {
    registry.register(Arc::new(proton::ProtonMailReader::new(http.clone())))?;
    registry.register(Arc::new(proton::ProtonMailDownload::new(http.clone())))?;
    registry.register(Arc::new(files::PdfReader::default()))?;
    registry.register(Arc::new(files::CsvReader))?;
    registry.register(Arc::new(files::Backup))?;
    registry.register(Arc::new(sql::SqlQuery))?;
    registry.register(Arc::new(external::OpenRouter::new(http.clone())))?;
    registry.register(Arc::new(gemini::Gemini::new(http.clone())))?;
    registry.register(Arc::new(gemini_decision::GeminiDecision::new(http.clone())))?;
    registry.register(Arc::new(external::Telegram::new(http.clone())))?;
    registry.register(Arc::new(notifications::Notify::new(http.clone())))?;
    registry.register(Arc::new(external::Request::new(http)))?;
    Ok(())
}

/// Registers the finance, package and ticket/event nodes.
pub fn register_domain_nodes(registry: &mut NodeRegistry) -> Result<(), RegistryError> {
    registry.register(Arc::new(finance::CreateInvoice))?;
    registry.register(Arc::new(finance::UpdateInvoice))?;
    registry.register(Arc::new(finance::FindInvoices))?;
    registry.register(Arc::new(finance::ConsolidateInvoice))?;
    registry.register(Arc::new(finance::CreateLedgerRow))?;
    registry.register(Arc::new(finance::FindLedgerRows))?;
    registry.register(Arc::new(finance::LookupCategory))?;
    registry.register(Arc::new(finance::ListCategories))?;
    registry.register(Arc::new(finance::BudgetStatus))?;
    registry.register(Arc::new(packages::PackageCreate))?;
    registry.register(Arc::new(packages::PackageUpdate))?;
    registry.register(Arc::new(packages::PackageFind))?;
    registry.register(Arc::new(tickets::TicketsCreateEvent))?;
    registry.register(Arc::new(tickets::TicketsUpdateEvent))?;
    registry.register(Arc::new(tickets::TicketsAddTicket))?;
    registry.register(Arc::new(tickets::TicketsFindEvents))?;
    Ok(())
}

/// Every built-in node. HTTP nodes share `http` (the server's client).
pub fn build_default_registry(http: reqwest::Client) -> Result<NodeRegistry, RegistryError> {
    let mut registry = NodeRegistry::new();
    register_flow_and_human_nodes(&mut registry)?;
    register_io_external_nodes(&mut registry, http)?;
    register_domain_nodes(&mut registry)?;
    Ok(registry)
}
