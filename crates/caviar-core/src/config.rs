//! Layered configuration management powered by [`bakunin_config`].
//!
//! Resolution order (lowest to highest priority):
//! 1. In-memory defaults (`default` layer)
//! 2. Optional persisted TOML file (`file` layer, auto-initialized when requested)
//! 3. Environment variable overrides (`env` layer with `CAVIAR_` prefix and `__` nesting)

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bakunin_config::config_layer::{ConfigLayer, ConfigLayerError};
use bakunin_config::{BakuninConfig, Value, value_map};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Default environment variable prefix for Caviar overrides.
pub const ENV_PREFIX: &str = "CAVIAR_";

/// Name of the default in-memory configuration layer.
pub const LAYER_DEFAULT: &str = "default";

/// Name of the persisted file configuration layer.
pub const LAYER_FILE: &str = "file";

/// Name of the environment override configuration layer.
pub const LAYER_ENV: &str = "env";

/// Errors produced while loading, deserializing, or writing configuration.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("configuration backend error: {0}")]
    Backend(#[from] bakunin_config::BakuninError),

    #[error("configuration model deserialization error: {0}")]
    Model(#[from] bakunin_config::model::ModelError),

    #[error("failed to create configuration parent directory '{path}': {source}")]
    CreateDir {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("configuration layer '{0}' is not registered")]
    MissingLayer(&'static str),
}

/// Top-level typed Caviar configuration.
///
/// Trigger-specific and node-specific configurations remain dynamic
/// [`bakunin_config::Value`] maps so built-in Rust nodes and future custom/JS
/// nodes can deserialize their own schemas independently.
#[derive(Clone, PartialEq)]
pub struct CaviarConfig {
    pub server: ServerConfig,
    pub storage: StorageConfig,
    pub worker: WorkerConfig,
    /// Single-user login password loaded from `CAVIAR_PASSWORD`, hashed in memory on boot.
    pub password: Option<String>,
    pub triggers: HashMap<String, Value>,
    pub nodes: HashMap<String, Value>,
}

impl std::fmt::Debug for CaviarConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaviarConfig")
            .field("server", &self.server)
            .field("storage", &self.storage)
            .field("worker", &self.worker)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("triggers", &self.triggers)
            .field("nodes", &self.nodes)
            .finish()
    }
}

/// HTTP server settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub log_level: String,
    #[serde(default = "default_cookie_secure")]
    pub cookie_secure: bool,
    #[serde(default)]
    pub ui_dir: Option<PathBuf>,
}

const fn default_cookie_secure() -> bool {
    true
}

/// On-disk storage paths (SQLite DB and per-job workspaces).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageConfig {
    pub data_dir: PathBuf,
    pub database_file: String,
    pub workspace_dir: String,
}

/// Workflow worker runtime limits and retry defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerConfig {
    pub max_concurrent_jobs: usize,
    pub poll_interval_secs: u64,
    pub default_max_attempts: u32,
    pub shutdown_timeout_secs: u64,
}

impl StorageConfig {
    /// Returns the full path to the SQLite database file.
    #[must_use]
    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join(&self.database_file)
    }

    /// Returns the full path to the per-job workspaces root directory.
    #[must_use]
    pub fn workspace_root(&self) -> PathBuf {
        self.data_dir.join(&self.workspace_dir)
    }
}

impl CaviarConfig {
    /// Parses a [`CaviarConfig`] from a merged [`bakunin_config::Value`].
    pub fn from_value(value: &Value) -> Result<Self, ConfigError> {
        let server: ServerConfig = value.get("server").deserialize()?;
        let storage: StorageConfig = value.get("storage").deserialize()?;
        let worker: WorkerConfig = value.get("worker").deserialize()?;
        let password = match value.get("password") {
            Value::None => None,
            raw => {
                let s = raw.try_into_string()?;
                if s.is_empty() { None } else { Some(s) }
            }
        };

        let triggers = extract_section_map(value.get("triggers"));
        let nodes = extract_section_map(value.get("nodes"));

        Ok(Self {
            server,
            storage,
            worker,
            password,
            triggers,
            nodes,
        })
    }

    /// Returns the raw [`Value`] configured for a trigger by ID, if present.
    #[must_use]
    pub fn trigger_value(&self, trigger_id: &str) -> Option<&Value> {
        self.triggers.get(trigger_id)
    }

    /// Deserializes a trigger's dynamic [`Value`] configuration into a typed struct `T`.
    pub fn trigger_config<T: DeserializeOwned>(
        &self,
        trigger_id: &str,
    ) -> Result<Option<T>, ConfigError> {
        match self.triggers.get(trigger_id) {
            Some(value) => Ok(Some(value.clone().deserialize()?)),
            None => Ok(None),
        }
    }

    /// Returns the raw [`Value`] configured for a node by ID, if present.
    #[must_use]
    pub fn node_value(&self, node_id: &str) -> Option<&Value> {
        self.nodes.get(node_id)
    }

    /// Deserializes a node's dynamic [`Value`] configuration into a typed struct `T`.
    pub fn node_config<T: DeserializeOwned>(
        &self,
        node_id: &str,
    ) -> Result<Option<T>, ConfigError> {
        match self.nodes.get(node_id) {
            Some(value) => Ok(Some(value.clone().deserialize()?)),
            None => Ok(None),
        }
    }
}

fn extract_section_map(value: Value) -> HashMap<String, Value> {
    match value {
        Value::Map(map) => map,
        _ => HashMap::new(),
    }
}

/// Returns the default configuration tree as a [`bakunin_config::Value`].
#[must_use]
pub fn default_config_value() -> Value {
    value_map! {
        server: value_map! {
            host: "0.0.0.0",
            port: 8080,
            log_level: "info",
            cookie_secure: true
        },
        storage: value_map! {
            data_dir: "./data",
            database_file: "caviar.db",
            workspace_dir: "workspace"
        },
        worker: value_map! {
            max_concurrent_jobs: 2,
            poll_interval_secs: 5,
            default_max_attempts: 5,
            shutdown_timeout_secs: 15
        },
        triggers: value_map! {
            protonmail_imap: value_map! {
                enabled: false,
                sidecar_url: "",
                host: "protonmail-bridge",
                port: 1143,
                tls_mode: "starttls",
                accept_invalid_certs: true,
                folder: "INBOX",
                poll_interval_secs: 3600,
                lookback_hours: 24,
                sender_filter: "",
                subject_contains: "",
                require_pdf: false,
                topic: "ev_charging_invoice"
            }
        },
        nodes: value_map! {
            pdf_parser: value_map! {
                pdftotext_bin: "pdftotext"
            },
            ev_invoice_extractor: value_map! {
                amount_regex: r"(?i)total[^\d]*(\d+[.,]\d{2})",
                kwh_regex: r"(?i)(\d+[.,]\d{1,3})\s*kWh",
                date_regex: r"(\d{4}-\d{2}-\d{2}|\d{2}[/-]\d{2}[/-]\d{4})",
                currency: "EUR"
            },
            telegram_sender: value_map! {
                api_base_url: "https://api.telegram.org",
                timeout_secs: 15
            }
        }
    }
}

/// Environment variable layer for [`bakunin_config`] that maps prefixed variables
/// onto nested [`Value::Map`] paths using `__` as a hierarchy separator.
///
/// For example, with prefix `CAVIAR_`:
/// - `CAVIAR_SERVER__PORT=9090` -> `{ "server": { "port": "9090" } }`
/// - `CAVIAR_NODES__PDF_PARSER__PDFTOTEXT_BIN=/usr/bin/pdftotext` ->
///   `{ "nodes": { "pdf_parser": { "pdftotext_bin": "/usr/bin/pdftotext" } } }`
#[derive(Debug, Clone)]
pub struct NestedEnvConfigLayer {
    prefix: &'static str,
    static_vars: Option<Vec<(String, String)>>,
}

impl NestedEnvConfigLayer {
    /// Creates an environment layer reading live process environment variables.
    #[must_use]
    pub const fn new(prefix: &'static str) -> Self {
        Self {
            prefix,
            static_vars: None,
        }
    }

    /// Creates an environment layer backed by explicit key/value pairs (useful for tests).
    #[must_use]
    pub fn from_pairs(prefix: &'static str, vars: Vec<(String, String)>) -> Self {
        Self {
            prefix,
            static_vars: Some(vars),
        }
    }

    fn collect_vars(&self) -> Vec<(String, String)> {
        if let Some(vars) = &self.static_vars {
            return vars.clone();
        }

        std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect()
    }
}

impl ConfigLayer for NestedEnvConfigLayer {
    fn get_name(&self) -> &'static str {
        "NestedEnvironment"
    }

    fn has_value(&self) -> bool {
        true
    }

    fn can_write(&self) -> bool {
        false
    }

    fn read_value(&self) -> bakunin_config::Result<Value> {
        if self.prefix.trim().is_empty() {
            return Err(ConfigLayerError::ErrorReadingValue(
                "Environment prefix cannot be empty".to_string(),
            )
            .into());
        }

        let mut root = Value::new_map();

        for (raw_key, raw_val) in self.collect_vars() {
            let trimmed = raw_key.trim();
            let Some(stripped) = trimmed.strip_prefix(self.prefix) else {
                continue;
            };
            if stripped.is_empty() {
                continue;
            }

            let segments: Vec<String> = stripped
                .split("__")
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_lowercase)
                .collect();

            if segments.is_empty() {
                continue;
            }

            let nested = build_nested_value(&segments, Value::String(raw_val));
            root.merge(&nested);
        }

        Ok(root)
    }

    fn write_value(&self, _value: &Value) -> bakunin_config::Result<()> {
        Err(ConfigLayerError::WriteNotSupported.into())
    }

    fn clone_layer(&self) -> Box<dyn ConfigLayer + Send + Sync> {
        Box::new(self.clone())
    }
}

fn build_nested_value(segments: &[String], leaf: Value) -> Value {
    let mut current = leaf;
    for segment in segments.iter().rev() {
        let mut map = HashMap::new();
        map.insert(segment.clone(), current);
        current = Value::Map(map);
    }
    current
}

/// Manages Caviar's layered [`BakuninConfig`] instance, supporting both reading
/// merged configuration and writing changes back to the persisted file layer.
#[derive(Debug, Clone)]
pub struct ConfigManager {
    inner: BakuninConfig,
    file_path: Option<PathBuf>,
}

impl ConfigManager {
    /// Creates a [`ConfigManager`] with:
    /// 1. In-memory defaults (`default`)
    /// 2. Optional persisted config file (`file`, `.toml`). When `init_if_missing`
    ///    is `true` and the file does not exist yet, it is initialized with defaults.
    /// 3. Environment variable overrides (`env`, prefix `CAVIAR_`)
    pub fn new(config_file: Option<PathBuf>, init_if_missing: bool) -> Result<Self, ConfigError> {
        Self::with_env_layer(
            config_file,
            init_if_missing,
            NestedEnvConfigLayer::new(ENV_PREFIX),
        )
    }

    /// Creates a [`ConfigManager`] with a custom [`NestedEnvConfigLayer`] (useful for testing).
    pub fn with_env_layer(
        config_file: Option<PathBuf>,
        init_if_missing: bool,
        env_layer: NestedEnvConfigLayer,
    ) -> Result<Self, ConfigError> {
        let defaults = default_config_value();
        let mut inner = BakuninConfig::new().with_memory_layer(LAYER_DEFAULT, defaults.clone());

        if let Some(path) = &config_file {
            inner.add_file_layer(LAYER_FILE, path.clone())?;
            if init_if_missing && !path.exists() {
                if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent).map_err(|source| ConfigError::CreateDir {
                        path: parent.to_path_buf(),
                        source,
                    })?;
                }
                if let Some(layer) = inner.get_layer(LAYER_FILE) {
                    layer.write_value(&defaults)?;
                    tracing::info!(path = %path.display(), "initialized default configuration file");
                }
            }
        }

        inner.push_layer(LAYER_ENV, Box::new(env_layer));

        Ok(Self {
            inner,
            file_path: config_file,
        })
    }

    /// Builds and returns the merged raw [`bakunin_config::Value`] across all layers.
    pub fn raw_value(&self) -> Result<Value, ConfigError> {
        Ok(self.inner.build_value(true)?)
    }

    /// Builds the merged configuration and parses it into [`CaviarConfig`].
    pub fn load(&self) -> Result<CaviarConfig, ConfigError> {
        let value = self.raw_value()?;
        CaviarConfig::from_value(&value)
    }

    /// Persists a [`Value`] back to the configured file layer.
    pub fn save_to_file_layer(&self, value: &Value) -> Result<(), ConfigError> {
        let layer = self
            .inner
            .get_layer(LAYER_FILE)
            .ok_or(ConfigError::MissingLayer(LAYER_FILE))?;
        layer.write_value(value)?;
        Ok(())
    }

    /// Returns the path of the attached file layer, if any.
    #[must_use]
    pub fn file_path(&self) -> Option<&Path> {
        self.file_path.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[derive(Debug, Deserialize, PartialEq, Eq)]
    struct PdfParserNodeConfig {
        pdftotext_bin: String,
    }

    #[derive(Debug, Deserialize, PartialEq, Eq)]
    struct ProtonTriggerConfig {
        enabled: bool,
        host: String,
        port: u16,
        topic: String,
    }

    #[test]
    fn loads_defaults_when_no_file_or_env_present() {
        let manager = ConfigManager::with_env_layer(
            None,
            false,
            NestedEnvConfigLayer::from_pairs(ENV_PREFIX, vec![]),
        )
        .expect("create manager");
        let cfg = manager.load().expect("load defaults");

        assert_eq!(cfg.server.host, "0.0.0.0");
        assert_eq!(cfg.server.port, 8080);
        assert_eq!(cfg.password, None);
        assert_eq!(cfg.worker.max_concurrent_jobs, 2);
        assert_eq!(
            cfg.storage.database_path(),
            PathBuf::from("./data/caviar.db")
        );
        assert_eq!(
            cfg.storage.workspace_root(),
            PathBuf::from("./data/workspace")
        );

        let pdf_cfg: PdfParserNodeConfig = cfg
            .node_config("pdf_parser")
            .expect("parse node config")
            .expect("pdf_parser present");
        assert_eq!(pdf_cfg.pdftotext_bin, "pdftotext");
    }

    #[test]
    fn auto_initializes_toml_file_and_supports_write_back() {
        let temp = TempDir::new().expect("temp dir");
        let cfg_path = temp.path().join("nested/config.toml");

        let manager = ConfigManager::with_env_layer(
            Some(cfg_path.clone()),
            true,
            NestedEnvConfigLayer::from_pairs(ENV_PREFIX, vec![]),
        )
        .expect("init manager");

        assert!(cfg_path.exists(), "config file should be auto-created");

        let mut updated = default_config_value();
        updated.merge(&value_map! {
            server: value_map! {
                port: 9191
            },
            nodes: value_map! {
                custom_js_node: value_map! {
                    script: "hello.js",
                    retries: 3
                }
            }
        });
        manager
            .save_to_file_layer(&updated)
            .expect("write back config");

        let reloaded = manager.load().expect("reload after write-back");
        assert_eq!(reloaded.server.port, 9191);
        assert_eq!(
            reloaded
                .node_value("custom_js_node")
                .expect("custom node value")
                .get("script")
                .try_into_string()
                .expect("string"),
            "hello.js"
        );
    }

    #[test]
    fn supports_toml_file_and_nested_env_overrides() {
        let temp = TempDir::new().expect("temp dir");
        let cfg_path = temp.path().join("config.toml");
        std::fs::write(
            &cfg_path,
            r#"
[server]
port = 7070

[triggers.protonmail_imap]
enabled = true
host = "bridge.local"
"#,
        )
        .expect("write toml");

        let env = NestedEnvConfigLayer::from_pairs(
            ENV_PREFIX,
            vec![
                ("CAVIAR_SERVER__PORT".to_string(), "8888".to_string()),
                (
                    "CAVIAR_TRIGGERS__PROTONMAIL_IMAP__PORT".to_string(),
                    "2143".to_string(),
                ),
                (
                    "CAVIAR_NODES__PDF_PARSER__PDFTOTEXT_BIN".to_string(),
                    "/usr/local/bin/pdftotext".to_string(),
                ),
            ],
        );

        let manager = ConfigManager::with_env_layer(Some(cfg_path), false, env).expect("manager");
        let cfg = manager.load().expect("load config");

        // Env overrides file (8888 over 7070), while file overrides default (host = "bridge.local")
        assert_eq!(cfg.server.port, 8888);
        assert_eq!(cfg.server.host, "0.0.0.0");

        let trigger: ProtonTriggerConfig = cfg
            .trigger_config("protonmail_imap")
            .expect("parse trigger")
            .expect("trigger present");
        assert!(trigger.enabled);
        assert_eq!(trigger.host, "bridge.local");
        assert_eq!(trigger.port, 2143);
        assert_eq!(trigger.topic, "ev_charging_invoice");

        let pdf: PdfParserNodeConfig = cfg
            .node_config("pdf_parser")
            .expect("parse pdf node")
            .expect("pdf node present");
        assert_eq!(pdf.pdftotext_bin, "/usr/local/bin/pdftotext");
    }

    #[test]
    fn loads_password_from_env_and_redacts_debug_output() {
        let env = NestedEnvConfigLayer::from_pairs(
            ENV_PREFIX,
            vec![(
                "CAVIAR_PASSWORD".to_string(),
                "super-secret-pass".to_string(),
            )],
        );

        let manager = ConfigManager::with_env_layer(None, false, env).expect("manager");
        let cfg = manager.load().expect("load");

        assert_eq!(cfg.password.as_deref(), Some("super-secret-pass"));
        let debug_str = format!("{cfg:?}");
        assert!(!debug_str.contains("super-secret-pass"));
        assert!(debug_str.contains("<redacted>"));
    }

    #[test]
    fn rejects_unsupported_config_extension() {
        let temp = TempDir::new().expect("temp dir");
        let cfg_path = temp.path().join("config.yaml");

        let err = ConfigManager::with_env_layer(
            Some(cfg_path),
            false,
            NestedEnvConfigLayer::from_pairs(ENV_PREFIX, vec![]),
        )
        .expect_err("yaml extension should be rejected");

        assert!(matches!(err, ConfigError::Backend(_)));
    }
}
