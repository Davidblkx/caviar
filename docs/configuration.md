# Configuration Guide

Caviar uses [`bakunin_config`](https://docs.rs/bakunin_config/latest/bakunin_config/) to combine layered configuration sources with environment overrides, dynamic per-node `Value` blocks, and programmatic write-back support.

## Layer Resolution Order

Layers are merged from lowest to highest priority:

1. **`default` (in-memory)** — Built-in safe defaults defined in `caviar_core::config::default_config_value()`.
2. **`file` (TOML)** — Optional persisted file pointed to by `CAVIAR_CONFIG` (e.g. `/data/config.toml`).
3. **`env` (`CAVIAR_` prefix)** — Environment variable overrides.

Because `bakunin_config::Value::merge` merges maps recursively, overriding a single nested key in a file or environment variable preserves sibling defaults.

## Environment Variable Overrides

Environment variables prefixed with `CAVIAR_` map onto nested keys using double underscores (`__`) as path separators (case-insensitive, normalized to lowercase):

| Environment Variable | Config Path | Example |
| :--- | :--- | :--- |
| `CAVIAR_CONFIG` | Path to config file (`.toml`) | `/data/config.toml` |
| `CAVIAR_SERVER__HOST` | `server.host` | `127.0.0.1` |
| `CAVIAR_SERVER__PORT` | `server.port` | `9090` |
| `CAVIAR_SERVER__LOG_LEVEL` | `server.log_level` | `debug` |
| `CAVIAR_SERVER__COOKIE_SECURE` | `server.cookie_secure` | `false` (for local HTTP dev) |
| `CAVIAR_SERVER__UI_DIR` | `server.ui_dir` | `/app/dist` |
| `CAVIAR_STORAGE__DATA_DIR` | `storage.data_dir` | `/data` |
| `CAVIAR_WORKER__MAX_CONCURRENT_JOBS` | `worker.max_concurrent_jobs` | `4` |
| `CAVIAR_TRIGGERS__PROTONMAIL_IMAP__ENABLED` | `triggers.protonmail_imap.enabled` | `true` |
| `CAVIAR_TRIGGERS__PROTONMAIL_IMAP__SIDECAR_URL` | `triggers.protonmail_imap.sidecar_url` | `http://protonmail-bridge:8090` |
| `CAVIAR_NODES__PDF_PARSER__PDFTOTEXT_BIN` | `nodes.pdf_parser.pdftotext_bin` | `/usr/bin/pdftotext` |

## Dynamic Trigger & Node Configuration

Core server, storage, and worker settings deserialize into strongly typed structs (`ServerConfig`, `StorageConfig`, `WorkerConfig`).

Trigger and node settings under `[triggers.<id>]` and `[nodes.<id>]` are retained as flexible `bakunin_config::Value` maps on `CaviarConfig`. Each trigger or node deserializes its own slice via `CaviarConfig::trigger_config::<T>(id)` or `CaviarConfig::node_config::<T>(id)`, allowing future built-in or custom/JS nodes to define arbitrary configuration keys without changing Caviar's core schema.

## Write-Back Capabilities

`ConfigManager::save_to_file_layer(&value)` persists an updated `bakunin_config::Value` directly back to the configured file layer. When initialized with `init_if_missing = true`, Caviar automatically creates parent directories and writes the default configuration file on first boot.

## Secrets Handling

Keep secrets out of `config.toml` and pass them via environment variables (or a `chmod 600` `.env` file in Docker Compose):

- `CAVIAR_PASSWORD` — Single-user login password (hashed in memory with Argon2id on startup; never persisted to `config.toml` or SQLite)
- `CAVIAR_SIDECAR_TOKEN` — Optional shared internal header secret (`X-Sidecar-Token`) between Caviar and `caviar-proton-sidecar`
- `CAVIAR_TELEGRAM_BOT_TOKEN` / `CAVIAR_TELEGRAM_CHAT_ID` — Telegram Bot API credentials
- `CAVIAR_IMAP_USERNAME` / `CAVIAR_IMAP_PASSWORD` — Only needed when running `protonmail_imap` in direct IMAP mode (e.g., local desktop GUI Bridge without the HTTP sidecar)

See [deploy/config.example.toml](../deploy/config.example.toml) for a full annotated template.
