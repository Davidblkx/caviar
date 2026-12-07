//! Caviar core: configuration, workflow engine, job runner and domain services.

pub mod auth;
pub mod config;
pub mod env;

/// Version of this crate, as declared in the workspace manifest.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");
