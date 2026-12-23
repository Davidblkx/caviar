//! Schema-driven, hot-reloadable runtime configuration.
//!
//! The whole configuration is one [`RRValue`] tree persisted as `<data_folder>/config.json`
//! (mode `0600`, atomic writes). Every setting is declared by a [`ConfigFieldSchema`]; secret
//! fields are redacted as [`HIDDEN_SENTINEL`] when read and restored when the sentinel is
//! sent back on update.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rr_value::{RRValue, RRValueError};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

/// Placeholder returned instead of a configured secret, and accepted back as "unchanged".
pub const HIDDEN_SENTINEL: &str = "**HIDDEN**";

pub const CONFIG_FILE_NAME: &str = "config.json";
const CONFIG_TMP_FILE_NAME: &str = "config.json.tmp";

/// Type and constraints of a configuration value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "params", rename_all = "snake_case")]
pub enum ConfigFieldType {
    String,
    Int { min: Option<i64>, max: Option<i64> },
    Float,
    Bool,
    Enum(Vec<String>),
}

/// Declaration of one configuration setting, used for defaults, validation and the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigFieldSchema {
    /// Tab name in the settings UI.
    pub section: String,
    /// `RRValue` dot path, e.g. `nodes.openrouter.api_key`.
    pub path: String,
    pub label: String,
    pub description: String,
    pub value_type: ConfigFieldType,
    pub default: RRValue,
    pub is_secret: bool,
}

impl ConfigFieldSchema {
    pub fn new(
        section: &str,
        path: &str,
        label: &str,
        description: &str,
        value_type: ConfigFieldType,
        default: impl Into<RRValue>,
    ) -> Self {
        Self {
            section: section.into(),
            path: path.into(),
            label: label.into(),
            description: description.into(),
            value_type,
            default: default.into(),
            is_secret: false,
        }
    }

    /// Marks the field as a secret (redacted on read).
    pub fn secret(mut self) -> Self {
        self.is_secret = true;
        self
    }

    /// Checks `value` against this field's type and constraints.
    fn validate(&self, value: Option<&RRValue>) -> Result<(), String> {
        let Some(value) = value else {
            return Err("value is missing".into());
        };
        let mismatch =
            |expected: &str| Err(format!("expected {expected}, found {}", value.type_name()));
        match &self.value_type {
            ConfigFieldType::String => match value {
                RRValue::String(_) => Ok(()),
                _ => mismatch("string"),
            },
            ConfigFieldType::Int { min, max } => {
                let RRValue::Int(n) = value else {
                    return mismatch("integer");
                };
                if let Some(min) = min
                    && n < min
                {
                    return Err(format!("{n} is below the minimum of {min}"));
                }
                if let Some(max) = max
                    && n > max
                {
                    return Err(format!("{n} is above the maximum of {max}"));
                }
                Ok(())
            }
            ConfigFieldType::Float => match value {
                RRValue::Float(_) | RRValue::Int(_) => Ok(()),
                _ => mismatch("number"),
            },
            ConfigFieldType::Bool => match value {
                RRValue::Bool(_) => Ok(()),
                _ => mismatch("boolean"),
            },
            ConfigFieldType::Enum(options) => match value.as_str() {
                Some(s) if options.iter().any(|o| o == s) => Ok(()),
                Some(s) => Err(format!("{s:?} is not one of: {}", options.join(", "))),
                None => mismatch("string"),
            },
        }
    }
}

/// One rejected field of a configuration update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldError {
    pub path: String,
    pub message: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("config I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("invalid config JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid config path: {0}")]
    Path(#[from] RRValueError),
    #[error("config root must be an object")]
    NotAnObject,
    #[error("invalid config: {}", .0.iter().map(|e| format!("`{}`: {}", e.path, e.message)).collect::<Vec<_>>().join("; "))]
    Validation(Vec<FieldError>),
}

/// In-memory configuration state.
#[derive(Debug, Clone)]
pub struct InMemConfig {
    pub value: RRValue,
    /// Paths of every secret field, derived from `schema`.
    pub hidden: Vec<String>,
    pub schema: Vec<ConfigFieldSchema>,
}

impl InMemConfig {
    fn validate(&self, value: &RRValue) -> Result<(), ConfigError> {
        let errors: Vec<FieldError> = self
            .schema
            .iter()
            .filter_map(|field| {
                field
                    .validate(value.get_path(&field.path))
                    .err()
                    .map(|message| FieldError {
                        path: field.path.clone(),
                        message,
                    })
            })
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::Validation(errors))
        }
    }
}

/// Shared handle to the runtime configuration and its backing file.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    inner: Arc<RwLock<InMemConfig>>,
    file_path: PathBuf,
}

impl ConfigStore {
    /// Loads `<data_folder>/config.json`, filling in defaults for every schema field that is
    /// missing, or creates the file from defaults on first run.
    pub fn load_or_init(
        data_folder: &Path,
        schemas: Vec<ConfigFieldSchema>,
    ) -> Result<Self, ConfigError> {
        fs::create_dir_all(data_folder)?;
        let file_path = data_folder.join(CONFIG_FILE_NAME);

        let mut defaults = RRValue::empty_map();
        for field in &schemas {
            defaults.set_path(&field.path, field.default.clone())?;
        }

        let loaded = match fs::read(&file_path) {
            Ok(bytes) => {
                let loaded: RRValue = serde_json::from_slice(&bytes)?;
                if !loaded.is_map() {
                    return Err(ConfigError::NotAnObject);
                }
                Some(loaded)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };

        let value = match &loaded {
            Some(loaded) => defaults.merge(loaded.clone()),
            None => defaults,
        };

        let config = InMemConfig {
            hidden: schemas
                .iter()
                .filter(|f| f.is_secret)
                .map(|f| f.path.clone())
                .collect(),
            schema: schemas,
            value,
        };
        config.validate(&config.value)?;

        // Persist on first run, and when new schema fields added defaults to an existing file.
        if loaded.as_ref() != Some(&config.value) {
            write_atomic(&file_path, &config.value)?;
        }

        Ok(Self {
            inner: Arc::new(RwLock::new(config)),
            file_path,
        })
    }

    /// Path of the backing `config.json`.
    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    /// Current configuration with every configured secret replaced by [`HIDDEN_SENTINEL`].
    /// Unset secrets keep their empty value so the UI can tell them apart.
    pub async fn redacted_snapshot(&self) -> (RRValue, Vec<ConfigFieldSchema>) {
        let config = self.inner.read().await;
        let mut value = config.value.clone();
        for path in &config.hidden {
            if let Some(slot) = value.get_path_mut(path)
                && !is_unset(slot)
            {
                *slot = RRValue::from(HIDDEN_SENTINEL);
            }
        }
        (value, config.schema.clone())
    }

    /// Applies `incoming` over the current configuration, validates it, persists it
    /// atomically and only then swaps it in memory. On any error nothing changes.
    ///
    /// Secret fields: [`HIDDEN_SENTINEL`] keeps the stored value, `""` or `null` clears it,
    /// and an absent path keeps the stored value.
    pub async fn update(&self, incoming: RRValue) -> Result<(), ConfigError> {
        if !incoming.is_map() {
            return Err(ConfigError::NotAnObject);
        }
        let mut config = self.inner.write().await;

        let mut incoming = incoming;
        for path in &config.hidden {
            let replacement = match incoming.get_path(path) {
                Some(RRValue::String(s)) if s == HIDDEN_SENTINEL => {
                    config.value.get_path(path).cloned().unwrap_or_default()
                }
                Some(v) if is_unset(v) => RRValue::from(""),
                _ => continue,
            };
            incoming.set_path(path, replacement)?;
        }

        let next = config.value.clone().merge(incoming);
        config.validate(&next)?;

        let path = self.file_path.clone();
        let to_write = next.clone();
        tokio::task::spawn_blocking(move || write_atomic(&path, &to_write))
            .await
            .map_err(io::Error::other)??;

        config.value = next;
        Ok(())
    }

    pub async fn get_path(&self, path: &str) -> Option<RRValue> {
        self.inner.read().await.value.get_path(path).cloned()
    }

    pub async fn get_string(&self, path: &str) -> Option<String> {
        self.inner
            .read()
            .await
            .value
            .get_path(path)
            .and_then(RRValue::as_str)
            .map(str::to_owned)
    }

    pub async fn get_i64(&self, path: &str) -> Option<i64> {
        self.inner.read().await.value.get_path(path)?.as_i64()
    }

    /// `general.default_currency`, upper-cased; `EUR` when unset.
    pub async fn default_currency(&self) -> String {
        self.get_string("general.default_currency")
            .await
            .map(|c| c.trim().to_uppercase())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "EUR".into())
    }

    /// `general.timezone` as an IANA zone; UTC when unset or unknown.
    pub async fn timezone(&self) -> chrono_tz::Tz {
        let name = self.get_string("general.timezone").await;
        match name.as_deref().map(str::parse::<chrono_tz::Tz>) {
            Some(Ok(tz)) => tz,
            Some(Err(_)) => {
                tracing::warn!(timezone = ?name, "unknown timezone; using UTC");
                chrono_tz::UTC
            }
            None => chrono_tz::UTC,
        }
    }

    /// Today's date in the configured timezone.
    pub async fn today(&self) -> chrono::NaiveDate {
        chrono::Utc::now()
            .with_timezone(&self.timezone().await)
            .date_naive()
    }

    pub async fn get_bool(&self, path: &str) -> Option<bool> {
        self.inner.read().await.value.get_path(path)?.as_bool()
    }
}

fn is_unset(value: &RRValue) -> bool {
    match value {
        RRValue::None => true,
        RRValue::String(s) => s.is_empty(),
        _ => false,
    }
}

/// Writes `value` to `config.json.tmp` with `0600` permissions, then renames it over `path`.
fn write_atomic(path: &Path, value: &RRValue) -> Result<(), ConfigError> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    let tmp = path.with_file_name(CONFIG_TMP_FILE_NAME);

    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    // `mode` only applies on creation; enforce it for a leftover temp file too.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);

    fs::rename(&tmp, path)?;
    Ok(())
}

/// Settings owned by the core and the built-in integrations.
pub fn core_config_schema() -> Vec<ConfigFieldSchema> {
    use ConfigFieldType as T;
    let int = |min, max| T::Int {
        min: Some(min),
        max: Some(max),
    };
    vec![
        // General
        ConfigFieldSchema::new(
            "General",
            "general.default_currency",
            "Default currency",
            "ISO 4217 code used when a document does not state its currency.",
            T::String,
            "EUR",
        ),
        ConfigFieldSchema::new(
            "General",
            "general.timezone",
            "Timezone",
            "IANA timezone used for schedules and date display (e.g. Europe/Lisbon).",
            T::String,
            "UTC",
        ),
        ConfigFieldSchema::new(
            "General",
            "general.base_url",
            "Base URL",
            "Public URL of this Caviar instance, used in links sent by notifications.",
            T::String,
            "",
        ),
        // Engine
        ConfigFieldSchema::new(
            "Engine",
            "engine.max_concurrent_jobs",
            "Max concurrent jobs",
            "Number of workflow jobs executed in parallel.",
            int(1, 32),
            2,
        ),
        ConfigFieldSchema::new(
            "Engine",
            "engine.max_event_depth",
            "Max event depth",
            "How many workflow-to-workflow event hops are allowed before a chain is stopped.",
            int(1, 20),
            5,
        ),
        ConfigFieldSchema::new(
            "Engine",
            "engine.workspace_retention",
            "Workspace retention",
            "What happens to a job's workspace folder once the job finishes.",
            T::Enum(vec![
                "delete_on_success".into(),
                "keep_24h".into(),
                "keep_always".into(),
            ]),
            "delete_on_success",
        ),
        ConfigFieldSchema::new(
            "Engine",
            "engine.default_retry_max_attempts",
            "Default retry attempts",
            "Retries for a failed node when the workflow does not override it.",
            int(0, 20),
            3,
        ),
        ConfigFieldSchema::new(
            "Engine",
            "engine.default_retry_base_secs",
            "Default retry base delay (s)",
            "Base delay for exponential retry backoff, in seconds.",
            int(1, 3600),
            30,
        ),
        // Proton Bridge
        ConfigFieldSchema::new(
            "Proton Bridge",
            "nodes.proton.sidecar_url",
            "Sidecar URL",
            "Base URL of the caviar-proton-sidecar HTTP API.",
            T::String,
            "http://protonmail-bridge:8090",
        ),
        ConfigFieldSchema::new(
            "Proton Bridge",
            "nodes.proton.sidecar_token",
            "Sidecar token",
            "Bearer token shared with the Proton sidecar.",
            T::String,
            "",
        )
        .secret(),
        // OpenRouter
        ConfigFieldSchema::new(
            "OpenRouter",
            "nodes.openrouter.api_key",
            "API key",
            "OpenRouter API key used by AI nodes.",
            T::String,
            "",
        )
        .secret(),
        ConfigFieldSchema::new(
            "OpenRouter",
            "nodes.openrouter.base_url",
            "Base URL",
            "OpenRouter-compatible API base URL.",
            T::String,
            "https://openrouter.ai/api/v1",
        ),
        ConfigFieldSchema::new(
            "OpenRouter",
            "nodes.openrouter.default_model",
            "Default model",
            "Model slug used when a node does not choose one.",
            T::String,
            "google/gemini-3.1-flash-lite",
        ),
        // Gemini
        ConfigFieldSchema::new(
            "Gemini",
            "nodes.gemini.api_key",
            "API key",
            "Google AI Studio API key (aistudio.google.com).",
            T::String,
            "",
        )
        .secret(),
        ConfigFieldSchema::new(
            "Gemini",
            "nodes.gemini.default_model",
            "Default model",
            "Gemini model used when the node leaves model blank (e.g. gemini-3.5-flash-lite).",
            T::String,
            "gemini-3.5-flash-lite",
        ),
        ConfigFieldSchema::new(
            "Gemini",
            "nodes.gemini.default_decision_model",
            "Default decision model",
            "Gemini Decision model used by gemini_decision when model is left blank (e.g. gemini-decision-2).",
            T::String,
            "gemini-decision-2",
        ),
        // Telegram
        ConfigFieldSchema::new(
            "Telegram",
            "nodes.telegram.bot_token",
            "Bot token",
            "Telegram bot token used by notification nodes.",
            T::String,
            "",
        )
        .secret(),
        ConfigFieldSchema::new(
            "Telegram",
            "nodes.telegram.default_chat_id",
            "Default chat ID",
            "Chat that receives notifications when a node does not set one.",
            T::String,
            "",
        ),
        // Studio
        ConfigFieldSchema::new(
            "Studio",
            "studio.assistant.models",
            "Expression assistant models",
            "One model per line (or comma-separated) prefixed with its provider: \
             `gemini/<model>` or `openrouter/<model>`. Reuses the configured Gemini and \
             OpenRouter API keys. Leave empty to use each provider's default model.",
            T::String,
            "",
        ),
        // GitHub
        ConfigFieldSchema::new(
            "GitHub",
            "integrations.github.token",
            "Personal access token",
            "Fine-grained GitHub token with the Issues (Read and write) permission on the \
             repository. Add Contents (Read and write) to upload screenshots.",
            T::String,
            "",
        )
        .secret(),
        ConfigFieldSchema::new(
            "GitHub",
            "integrations.github.repo",
            "Repository",
            "Where reports go: a GitHub repository URL or owner/repo. Reports to a public \
             repository are public.",
            T::String,
            "https://github.com/Davidblkx/caviar",
        ),
        ConfigFieldSchema::new(
            "GitHub",
            "integrations.github.attachments_branch",
            "Attachments branch",
            "Branch that stores uploaded screenshots. It is created when needed and shares no \
             history with the code.",
            T::String,
            "caviar-attachments",
        ),
        ConfigFieldSchema::new(
            "GitHub",
            "integrations.github.default_labels",
            "Default labels",
            "Comma-separated labels added to every report (e.g. triage, from-app).",
            T::String,
            "",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const API_KEY: &str = "nodes.openrouter.api_key";
    const BOT_TOKEN: &str = "nodes.telegram.bot_token";

    fn store(dir: &TempDir) -> ConfigStore {
        ConfigStore::load_or_init(dir.path(), core_config_schema()).unwrap()
    }

    fn read_disk(dir: &TempDir) -> RRValue {
        let bytes = fs::read(dir.path().join(CONFIG_FILE_NAME)).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn current(store: &ConfigStore) -> RRValue {
        store.inner.read().await.value.clone()
    }

    #[test]
    fn assistant_models_setting_is_optional_and_visible() {
        let schema = core_config_schema();
        let field = schema
            .iter()
            .find(|f| f.path == "studio.assistant.models")
            .unwrap();
        assert_eq!(field.default, RRValue::from(""));
        assert_eq!(field.section, "Studio");
        assert!(!field.is_secret);
    }

    #[tokio::test]
    async fn first_run_bootstraps_defaults() {
        let dir = TempDir::new().unwrap();
        let nested = dir.path().join("nested/data");
        let store = ConfigStore::load_or_init(&nested, core_config_schema()).unwrap();

        let file = nested.join(CONFIG_FILE_NAME);
        assert!(file.exists());
        assert!(!nested.join(CONFIG_TMP_FILE_NAME).exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let on_disk: RRValue = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        for field in core_config_schema() {
            assert_eq!(
                on_disk.get_path(&field.path),
                Some(&field.default),
                "{}",
                field.path
            );
        }
        assert_eq!(store.get_i64("engine.max_concurrent_jobs").await, Some(2));
        assert_eq!(
            store
                .get_string("general.default_currency")
                .await
                .as_deref(),
            Some("EUR")
        );
        assert_eq!(store.get_bool("general.default_currency").await, None);
        assert_eq!(
            store.inner.read().await.hidden,
            vec![
                "nodes.proton.sidecar_token".to_string(),
                API_KEY.into(),
                "nodes.gemini.api_key".into(),
                BOT_TOKEN.into(),
                "integrations.github.token".into()
            ]
        );
    }

    #[tokio::test]
    async fn snapshot_hides_configured_secrets_only() {
        let dir = TempDir::new().unwrap();
        let store = store(&dir);
        let mut update = RRValue::empty_map();
        update.set_path(API_KEY, "sk-or-test").unwrap();
        store.update(update).await.unwrap();

        let (snapshot, schema) = store.redacted_snapshot().await;
        assert_eq!(
            snapshot.get_path(API_KEY),
            Some(&RRValue::from(HIDDEN_SENTINEL))
        );
        assert_eq!(snapshot.get_path(BOT_TOKEN), Some(&RRValue::from("")));
        assert_eq!(schema.len(), core_config_schema().len());
        // The real value is still available to nodes.
        assert_eq!(
            store.get_string(API_KEY).await.as_deref(),
            Some("sk-or-test")
        );
    }

    #[tokio::test]
    async fn gemini_api_key_is_redacted() {
        let dir = TempDir::new().unwrap();
        let store = store(&dir);
        let mut update = RRValue::empty_map();
        update
            .set_path("nodes.gemini.api_key", "AIza-test")
            .unwrap();
        store.update(update).await.unwrap();
        let (snapshot, schema) = store.redacted_snapshot().await;
        assert_eq!(
            snapshot.get_path("nodes.gemini.api_key"),
            Some(&RRValue::from(HIDDEN_SENTINEL))
        );
        assert!(
            schema
                .iter()
                .any(|f| f.path == "nodes.gemini.api_key" && f.is_secret)
        );
        assert_eq!(
            store
                .get_string("nodes.gemini.default_model")
                .await
                .as_deref(),
            Some("gemini-3.5-flash-lite")
        );
    }

    #[tokio::test]
    async fn sentinel_preserves_secret_while_updating_siblings() {
        let dir = TempDir::new().unwrap();
        let store = store(&dir);
        let mut update = RRValue::empty_map();
        update.set_path(API_KEY, "sk-or-test").unwrap();
        store.update(update).await.unwrap();

        // The UI sends back the full redacted snapshot with one field changed.
        let (mut edited, _) = store.redacted_snapshot().await;
        edited
            .set_path("nodes.openrouter.default_model", "other/model")
            .unwrap();
        store.update(edited).await.unwrap();

        assert_eq!(
            store.get_string(API_KEY).await.as_deref(),
            Some("sk-or-test")
        );
        assert_eq!(
            store
                .get_string("nodes.openrouter.default_model")
                .await
                .as_deref(),
            Some("other/model")
        );
        assert_eq!(
            read_disk(&dir).get_path(API_KEY),
            Some(&RRValue::from("sk-or-test"))
        );
    }

    #[tokio::test]
    async fn empty_or_null_clears_secret() {
        let dir = TempDir::new().unwrap();
        let store = store(&dir);
        let mut set = RRValue::empty_map();
        set.set_path(API_KEY, "sk-or-test").unwrap();
        set.set_path(BOT_TOKEN, "123:abc").unwrap();
        store.update(set).await.unwrap();

        let mut clear = RRValue::empty_map();
        clear.set_path(API_KEY, "").unwrap();
        clear.set_path(BOT_TOKEN, RRValue::None).unwrap();
        store.update(clear).await.unwrap();

        for path in [API_KEY, BOT_TOKEN] {
            assert_eq!(store.get_string(path).await.as_deref(), Some(""));
            assert_eq!(read_disk(&dir).get_path(path), Some(&RRValue::from("")));
        }
        let (snapshot, _) = store.redacted_snapshot().await;
        assert_eq!(snapshot.get_path(API_KEY), Some(&RRValue::from("")));
    }

    #[tokio::test]
    async fn invalid_updates_change_nothing() {
        let dir = TempDir::new().unwrap();
        let store = store(&dir);
        let before_mem = current(&store).await;
        let before_disk = read_disk(&dir);

        let cases: [(&str, RRValue); 5] = [
            ("engine.max_concurrent_jobs", RRValue::from("two")),
            ("engine.max_concurrent_jobs", RRValue::from(0)),
            ("engine.max_event_depth", RRValue::from(21)),
            ("engine.workspace_retention", RRValue::from("keep_forever")),
            ("general.timezone", RRValue::from(true)),
        ];
        for (path, bad) in cases {
            let mut update = RRValue::empty_map();
            update.set_path(path, bad).unwrap();
            // A valid sibling change must not leak through either.
            update.set_path("general.default_currency", "USD").unwrap();
            match store.update(update).await {
                Err(ConfigError::Validation(errors)) => {
                    assert_eq!(errors.len(), 1, "{path}");
                    assert_eq!(errors[0].path, path);
                }
                other => panic!("expected validation error for {path}, got {other:?}"),
            }
            assert_eq!(current(&store).await, before_mem);
            assert_eq!(read_disk(&dir), before_disk);
        }

        assert!(matches!(
            store.update(RRValue::from(1)).await,
            Err(ConfigError::NotAnObject)
        ));
    }

    #[tokio::test]
    async fn reload_preserves_values_and_adds_new_defaults() {
        let dir = TempDir::new().unwrap();
        {
            let store = store(&dir);
            let mut update = RRValue::empty_map();
            update.set_path("engine.max_concurrent_jobs", 8).unwrap();
            update.set_path(API_KEY, "sk-or-test").unwrap();
            store.update(update).await.unwrap();
        }

        let mut schema = core_config_schema();
        schema.push(ConfigFieldSchema::new(
            "Test",
            "nodes.test.ratio",
            "Ratio",
            "A float setting added by a newer release.",
            ConfigFieldType::Float,
            RRValue::try_from(0.5).unwrap(),
        ));
        schema.push(ConfigFieldSchema::new(
            "Test",
            "nodes.test.enabled",
            "Enabled",
            "A bool setting added by a newer release.",
            ConfigFieldType::Bool,
            true,
        ));
        let store = ConfigStore::load_or_init(dir.path(), schema).unwrap();

        assert_eq!(store.get_i64("engine.max_concurrent_jobs").await, Some(8));
        assert_eq!(
            store.get_string(API_KEY).await.as_deref(),
            Some("sk-or-test")
        );
        assert_eq!(
            store.get_path("nodes.test.ratio").await,
            Some(RRValue::Float(0.5))
        );
        assert_eq!(store.get_bool("nodes.test.enabled").await, Some(true));
        // New defaults are written back to disk.
        assert_eq!(
            read_disk(&dir).get_path("nodes.test.ratio"),
            Some(&RRValue::Float(0.5))
        );
    }

    #[test]
    fn json_roundtrip_keeps_value_kinds() {
        let mut value = RRValue::empty_map();
        value.set_path("a.int", 1).unwrap();
        value
            .set_path("a.float", RRValue::try_from(1.0).unwrap())
            .unwrap();
        value.set_path("a.bool", false).unwrap();
        value.set_path("a.text", "1").unwrap();
        value.set_path("a.none", RRValue::None).unwrap();
        let json = serde_json::to_string(&value).unwrap();
        let back: RRValue = serde_json::from_str(&json).unwrap();
        assert_eq!(back, value);
        assert_eq!(back.get_path("a.int"), Some(&RRValue::Int(1)));
        assert_eq!(back.get_path("a.float"), Some(&RRValue::Float(1.0)));
    }

    #[test]
    fn corrupt_or_non_object_file_is_rejected() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join(CONFIG_FILE_NAME);
        fs::write(&file, "[1, 2]").unwrap();
        assert!(matches!(
            ConfigStore::load_or_init(dir.path(), core_config_schema()),
            Err(ConfigError::NotAnObject)
        ));
        fs::write(&file, "{ not json").unwrap();
        assert!(matches!(
            ConfigStore::load_or_init(dir.path(), core_config_schema()),
            Err(ConfigError::Json(_))
        ));
    }

    #[test]
    fn field_type_serializes_for_the_ui() {
        let json = serde_json::to_value(ConfigFieldType::Int {
            min: Some(1),
            max: None,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "kind": "int", "params": { "min": 1, "max": null } })
        );
        let json = serde_json::to_value(ConfigFieldType::Enum(vec!["a".into()])).unwrap();
        assert_eq!(json, serde_json::json!({ "kind": "enum", "params": ["a"] }));
        let json = serde_json::to_value(ConfigFieldType::String).unwrap();
        assert_eq!(json, serde_json::json!({ "kind": "string" }));
    }
}
