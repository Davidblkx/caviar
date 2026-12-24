//! Caviar storage layer: SQLite pool, migrations and repositories.
//!
//! Queries use runtime `sqlx::query` / `query_as` (never the compile-time checked macros) so
//! builds never need a `DATABASE_URL` or an offline `.sqlx` cache.

pub mod auth;
pub mod custom_types;
pub mod db;
pub mod dedup;
pub mod files;
pub mod finance;
pub mod jobs;
pub mod notifications;
pub mod packages;
pub mod readonly;
pub mod tickets;
pub mod time;
pub mod type_folders;
pub mod workflow_folders;
pub mod workflows;

pub use db::{SqlitePool, StorageError, begin_write, connect_in_memory, connect_sqlite};

/// Version of this crate, as declared in the workspace manifest.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");
