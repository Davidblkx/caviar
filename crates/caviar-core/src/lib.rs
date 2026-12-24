//! Caviar core: configuration, workflow engine, job runner and domain services.

pub mod auth;
pub mod config;
pub mod custom_types;
pub mod debug;
pub mod domain;
pub mod engine;
pub mod env;
pub mod event_bus;
pub mod events;
pub mod expr;
pub mod files;
pub mod finance;
pub mod interpolate;
pub mod node;
pub mod notifications;
pub mod packages;
pub mod sse;
pub mod tickets;
pub mod transform;
pub mod workflow;
pub mod workspace;

/// Version of this crate, as declared in the workspace manifest.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");
