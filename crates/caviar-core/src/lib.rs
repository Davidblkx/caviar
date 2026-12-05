//! Core workflow domain primitives, configuration management, and runtime
//! orchestration for Caviar.

pub mod config;

pub use config::{
    CaviarConfig, ConfigError, ConfigManager, ServerConfig, StorageConfig, WorkerConfig,
};
