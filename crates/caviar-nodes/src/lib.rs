//! Caviar nodes: built-in workflow node implementations.

use std::sync::Arc;

use caviar_core::node::{NodeRegistry, RegistryError};

pub mod flow;
pub mod human;
mod util;

/// Version of this crate, as declared in the workspace manifest.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Registers `start`, `end`, `switch`, `emit_event`, `deduplicate`, `delay`, `transform`,
/// `await_validation`, `await_input` and `file_upload`.
pub fn register_flow_and_human_nodes(registry: &mut NodeRegistry) -> Result<(), RegistryError> {
    registry.register(Arc::new(flow::Start))?;
    registry.register(Arc::new(flow::End))?;
    registry.register(Arc::new(flow::Switch))?;
    registry.register(Arc::new(flow::EmitEvent))?;
    registry.register(Arc::new(flow::Deduplicate))?;
    registry.register(Arc::new(flow::Delay))?;
    registry.register(Arc::new(flow::Transform))?;
    registry.register(Arc::new(human::AwaitValidation))?;
    registry.register(Arc::new(human::AwaitInput))?;
    registry.register(Arc::new(human::FileUpload))?;
    Ok(())
}
