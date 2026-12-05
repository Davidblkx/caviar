# Caviar — MVP Project Plan

## 1. Vision & MVP Scope

**Caviar** is a self-hosted, open-source (MIT) personal assistant built in Rust, designed to run lean on a cheap VPS via Docker. It follows an event-driven workflow architecture (inspired by n8n) where **Triggers** enqueue durable jobs backed by SQLite and an on-disk per-job workspace, and composable **Nodes** process those jobs step-by-step with automatic retries and crash recovery.

### In Scope for MVP
- **Core Workflow Engine**: Reusable Rust primitives (`Trigger`, `Node`, `Workflow`, durable SQLite queue, UUID v7 job workspaces, exponential backoff retries, crash recovery, dead-letter handling, and execution history).
- **First End-to-End Workflow (`ev_charging_invoice`)**:
  1. Poll ProtonMail via a local **Proton Mail Bridge** Docker sidecar (IMAP).
  2. Parse PDF invoice attachments to structured JSON.
  3. Extract the charging amount (and optional metadata) via regex/custom parser.
  4. Send a Telegram notification with retry resilience.
  5. Record history and delete `/data/workspace/<queue_id>/`.
- **Single-User Auth + API Tokens**: Password login (Argon2id + secure session cookies) for the web UI, plus long-lived Bearer tokens for future mobile apps and external triggers.
- **Dioxus Operational Dashboard**: Login, live queue monitor (with retry/cancel), job history log, trigger status + manual "Run Now", and API token management.
- **DevOps & Deployment**: GitHub repository, PR validation CI, GHCR Docker image publishing, `docker-compose.yml` with Proton Mail Bridge, and automated VPS updates.

### Explicitly Deferred to Post-MVP (Phase 2+)
- **LLM & Agent Providers**: Gemini, Claude, OpenRouter integrations, plus architecture & Terms-of-Service research for `agy` and Claude Code CLI sidecars.
- **Invoice Archiving**: Persisting invoice PDFs to `/data/invoices/YYYY/MM/` before cleanup.
- **Extensibility**: Custom JavaScript/WASM nodes and a custom workflow definition language (DSL).
- **Mobile Application**: Native/cross-platform mobile client (the MVP API & crate structure are designed upfront to support this cleanly).

---

## 2. System Architecture

```mermaid
flowchart LR
    subgraph VPS["VPS (Docker Compose)"]
        Proxy["Reverse Proxy (Caddy / HTTPS)"]
        subgraph InternalNet["Internal Docker Network"]
            Caviar["Caviar (Rust / Axum + Dioxus UI)"]
            Bridge["Proton Mail Bridge (IMAP Sidecar)"]
        end
        Data[("Volume: /data\ncaviar.db + workspace/")]
        BridgeVol[("Volume: /bridge-data\nGPG + Credentials")]
    end

    User["Browser / Future Mobile App"] -->|HTTPS| Proxy
    Proxy --> Caviar
    Caviar <--> Data
    Caviar <-->|"IMAP (localhost/internal)"| Bridge
    Bridge <--> BridgeVol
    Bridge <-->|"Encrypted API"| Proton["ProtonMail Servers"]
    Caviar -->|"HTTPS Bot API"| Telegram["Telegram API"]
```

### Cargo Workspace Layout
Splitting the project into focused crates keeps the core engine decoupled from web/UI concerns and allows a future mobile app (or CLI) to share `caviar-protocol` directly:

```text
caviar/
├── Cargo.toml                  # Workspace manifest
├── LICENSE                     # MIT
├── crates/
│   ├── caviar-protocol/        # Pure DTOs, API types, enums, UUIDv7 wrappers (WASM & mobile-friendly)
│   ├── caviar-core/            # Trigger/Node/Workflow traits, engine, scheduler, workspace manager, config
│   ├── caviar-storage/         # SQLite (sqlx), migrations, repositories (queue, history, triggers, auth)
│   ├── caviar-nodes/           # Built-in triggers & nodes (ProtonMail IMAP, PDF, Extractor, Telegram, Cleanup)
│   ├── caviar-server/          # Axum HTTP API, auth middleware, static Dioxus SPA serving, runtime wiring
│   └── caviar-ui/              # Dioxus Web WASM operational dashboard
├── deploy/
│   ├── Dockerfile              # Multi-stage build (cargo-chef + dx + debian-slim + poppler-utils)
│   ├── docker-compose.yml      # caviar + protonmail-bridge (+ optional caddy)
│   └── config.example.toml     # Annotated configuration template
├── docs/
│   ├── setup.md                # Local dev setup, prerequisites, running tests
│   ├── configuration.md        # bakunin_config layers, env overrides, secrets
│   ├── deployment.md           # Docker Compose, Proton Mail Bridge init, VPS updates
│   └── nodes/
│       ├── README.md           # Node & Trigger contract + workspace conventions
│       ├── protonmail-imap.md  # Trigger config, IMAP/Bridge notes, dedup behavior
│       ├── pdf-parser.md       # Inputs, output JSON schema, poppler dependency
│       ├── ev-invoice-extractor.md # Regex config, message.json output, troubleshooting
│       ├── telegram-sender.md  # Bot setup, retry/rate-limit behavior
│       └── cleanup.md          # History persistence & workspace deletion
└── .github/workflows/
    ├── ci.yml                  # PR checks: fmt, clippy, test, wasm build
    └── release.yml             # Docker build & push to GHCR (+ optional VPS deploy)
```

> [!TIP]
> **Why Axum REST API + Dioxus SPA (in one binary) instead of opaque RPCs?**
> Serving the compiled Dioxus WASM bundle directly from Axum while exposing a clean versioned JSON API (`/api/v1/...`) backed by `caviar-protocol` ensures the exact same endpoints work for both the web dashboard and a future mobile app or external webhooks—while still deploying as a single Rust binary.

---

## 3. Core Workflow Engine Primitives

### 3.1 Job Lifecycle

```mermaid
stateDiagram-v2
    [*] --> pending: Trigger emits job (UUID v7 + topic)
    pending --> running: Worker acquires job
    running --> pending: Node returns Continue (next step)
    running --> waiting_retry: Node returns Retry (exponential backoff)
    waiting_retry --> running: next_run_at reached
    running --> dead_letter: FailPermanent or max_attempts exceeded
    dead_letter --> pending: Manual Retry from UI
    dead_letter --> [*]: Manual Cancel & Cleanup
    running --> completed: Cleanup node succeeds (moved to job_history)
    completed --> [*]
```

### 3.2 SQLite Schema (`caviar-storage`, WAL Mode)

| Table | Purpose | Key Columns |
| :--- | :--- | :--- |
| `queue_jobs` | Active, durable jobs | `id` (UUID v7 PK), `topic`, `workflow_name`, `step_index`, `current_node_id`, `status` (`pending`/`running`/`waiting_retry`/`dead_letter`), `attempt`, `max_attempts`, `next_run_at`, `metadata_json`, `node_trace_json`, `last_error`, `created_at`, `updated_at` |
| `job_history` | Completed / failed audit log | `id` (UUID v7 PK), `topic`, `workflow_name`, `status` (`completed`/`failed`/`cancelled`), `trigger_source`, `summary_json`, `node_trace_json`, `started_at`, `finished_at` |
| `trigger_state` | Persistent cursor & health per trigger | `trigger_id` (PK), `cursor_json` (e.g., IMAP `uidvalidity`, `last_uid`), `last_run_at`, `last_status`, `last_error` |
| `processed_events` | Strict trigger deduplication | `trigger_id`, `external_id` (composite PK, e.g., email `Message-ID`), `job_id`, `created_at` |
| `users` | Single-user credentials | `id` (PK), `username`, `password_hash` (Argon2id), `updated_at` |
| `sessions` | Web UI cookie sessions | `id` (PK), `token_hash` (SHA-256), `expires_at`, `last_used_at`, `user_agent`, `created_at` |
| `api_tokens` | Long-lived Bearer tokens | `id` (PK), `name`, `token_prefix`, `token_hash` (SHA-256), `expires_at`, `revoked_at`, `last_used_at`, `created_at` |

### 3.3 Filesystem Workspace (`/data/workspace/<queue_id>/`)
- Every queue entry gets an isolated directory named by its **UUID v7** (`<queue_id>`), which naturally sorts chronologically on disk.
- **Atomic writes**: Helper methods on `NodeContext` write files to `<file>.tmp` and `rename()` them into place, preventing partial/corrupted files if the container restarts mid-write.
- **Crash recovery on startup**: On boot, the worker resets any `queue_jobs` still marked `running` (from an unclean container stop) back to `pending` so they resume cleanly.
- **Dead-letter inspection**: If a job fails permanently, its workspace directory is **preserved** so you can inspect the raw/parsed files from the dashboard, fix a regex or config issue, and click **Retry** (or **Cancel & Cleanup** to delete it).

### 3.4 Core Rust Traits (`caviar-core`)
- **`Trigger`**:
  - Identifies itself (`id`, `schedule` or `webhook_path`).
  - Receives a `TriggerContext` with `has_processed(external_id)` and `create_job(topic, external_id, metadata)` returning a `WorkspaceDraft`.
  - Can emit **0, 1, or N** queue entries per activation.
  - Committing a draft atomically inserts the `queue_jobs` and `processed_events` rows in a single SQLite transaction; dropping an uncommitted draft cleans up its temporary workspace directory.
- **`WorkflowRegistry`**:
  - Maps `topic: String` **1-to-1** to a `Workflow` (an ordered `Vec<NodeStep>`, where each step pairs a `Box<dyn Node>` with a `RetryPolicy`).
  - A topic maps to either `1` or `0` workflows.
- **`Node`**:
  - `async fn execute(&self, ctx: &NodeContext) -> NodeOutcome`
  - Returns one of:
    - `NodeOutcome::Continue` — advance `step_index`, reset `attempt = 0`.
    - `NodeOutcome::Retry { reason, after: Option<Duration> }` — transient error; schedules retry via exponential backoff (or explicit `after`, e.g., Telegram `429 retry_after`).
    - `NodeOutcome::FailPermanent { reason }` — non-recoverable error; transitions immediately to `dead_letter`.
    - `NodeOutcome::Complete { summary: Value }` — marks workflow complete.

### 3.5 Runtime Concurrency (Tokio)
- **Trigger Scheduler**: Spawns one supervised task per periodic trigger, coordinated with a `CancellationToken`. Also exposes an explicit `trigger_now(id)` channel for the dashboard's **Run Now** button.
- **Queue Worker**: Event-driven (`tokio::sync::Notify` triggered immediately on enqueue) + periodic fallback sweep (e.g., every 5s) for due `waiting_retry` jobs. Bounded concurrency via a `tokio::sync::Semaphore` (default `2` concurrent jobs for low-RAM VPS).
- **Graceful Shutdown**: On `SIGTERM`/`SIGINT`, stops scheduling new work and waits up to 15s for in-flight nodes to finish cleanly before exiting.

---

## 4. MVP Workflow: EV Charging Invoice -> Telegram

Topic: `ev_charging_invoice`

```mermaid
flowchart LR
    T["Trigger: protonmail_imap\n(Hourly + Manual)"] -->|"Creates 0..N jobs\nWrites email.json + *.pdf"| N1["Node 1: pdf_parser\nWrites *.pdf.json"]
    N1 --> N2["Node 2: ev_invoice_extractor\nWrites message.json"]
    N2 --> N3["Node 3: telegram_sender\nSends Telegram alert\n(Retries on network/5xx/429)"]
    N3 --> N4["Node 4: cleanup\nLogs job_history\nDeletes workspace dir"]
```

### Node Specifications

#### 1. Trigger: `protonmail_imap`
- **Connection**: Connects to `protonmail-bridge` over the internal Docker network via IMAP (`STARTTLS`/TLS with local bridge cert acceptance configured explicitly for the internal bridge host).
- **Polling & Deduplication**:
  - Runs every hour (configurable) + supports manual trigger.
  - Instead of relying *only* on "sent in the last hour" (which would miss an email if the VPS or Bridge was down for 2 hours), it searches the configured folder (e.g. `INBOX`) using a wider safety window (e.g. `SINCE <yesterday>` or `UID > last_uid` filtered by configured `sender` and optional `subject_contains`) and deduplicates against `processed_events` using the email's `Message-ID` (falling back to `UIDVALIDITY:UID`).
- **Output per matching email**:
  - Allocates UUID v7 workspace `/data/workspace/<queue_id>/`.
  - Saves `email.json` (sender, subject, date, message_id, plain-text body).
  - Extracts and saves all `*.pdf` attachments using `mail-parser`.
  - Enqueues job under topic `ev_charging_invoice`.

#### 2. Node: `pdf_parser` (Generic)
- **Input**: All `*.pdf` files in `/data/workspace/<queue_id>/`.
- **Extraction Engine**: Uses `pdftotext -layout` (from `poppler-utils` bundled in the Docker image) invoked via `tokio::process::Command` behind an internal `PdfExtractor` trait. *Rationale*: Real-world utility/EV invoices frequently have multi-column tables and tricky font encodings where pure-Rust extractors (`pdf-extract`/`lopdf`) break, whereas `poppler-utils` is battle-tested and adds only ~15 MB to the container.
- **Output Format (`<name>.pdf.json`)**:
  JSON is the right format here—specifically a lightweight envelope containing both concatenated text (easy for regex) and per-page text (useful for future JS/LLM nodes):
  ```json
  {
    "source_file": "invoice.pdf",
    "page_count": 1,
    "full_text": "...full extracted text...",
    "pages": [
      { "page": 1, "text": "...page 1 text..." }
    ]
  }
  ```

#### 3. Node: `ev_invoice_extractor`
- **Input**: `email.json` and `*.pdf.json` in `/data/workspace/<queue_id>/`.
- **Logic**: Runs configurable regex patterns (from the node's `bakunin_config::Value` config section, with sensible defaults) to extract the total paid amount (required) and optional fields (date, kWh, station/provider).
- **Output**: Writes `/data/workspace/<queue_id>/message.json`:
  ```json
  {
    "format": "html",
    "text": "⚡ <b>EV Charging Invoice</b>\nAmount: <b>12.45 €</b>\nDate: 2026-12-05",
    "summary": {
      "amount": "12.45",
      "currency": "EUR",
      "invoice_date": "2026-12-05"
    }
  }
  ```
- **Failure Mode**: If no PDF is present or the amount regex fails to match, returns `NodeOutcome::FailPermanent` (moves to `dead_letter` keeping the workspace intact for inspection).

#### 4. Node: `telegram_sender` (Generic)
- **Input**: `/data/workspace/<queue_id>/message.json`.
- **Logic**: Calls `POST https://api.telegram.org/bot<TOKEN>/sendMessage` via `reqwest`.
- **Retry Behavior**:
  - Network/timeout errors or HTTP `5xx` -> `NodeOutcome::Retry` (exponential backoff: e.g. 30s, 2m, 10m, 30m, 1h).
  - HTTP `429 Too Many Requests` -> `NodeOutcome::Retry` respecting Telegram's `parameters.retry_after`.
  - HTTP `400`/`401`/`403` -> `NodeOutcome::FailPermanent`.

#### 5. Node: `cleanup` (Generic)
- **Logic**:
  1. Reads summary metadata (from `message.json` / node trace).
  2. In one SQLite transaction: inserts row into `job_history` (`status = 'completed'`) and deletes row from `queue_jobs`.
  3. Removes `/data/workspace/<queue_id>/` recursively (idempotent if already removed).

---

## 5. Authentication, Security & Configuration

### Authentication Model
- **Single-User Bootstrap**: On first boot (when `users` table is empty), Caviar reads `CAVIAR_ADMIN_PASSWORD` from the environment, hashes it with **Argon2id**, and stores it in SQLite. A CLI subcommand (`caviar reset-password`) allows password recovery directly on the VPS.
- **Web Dashboard Sessions**:
  - `POST /api/v1/auth/login` verifies password (with basic in-memory rate limiting).
  - Sets an opaque 256-bit random token in an `HttpOnly; Secure; SameSite=Lax` cookie; stores only its SHA-256 hash in `sessions` (e.g., 30-day sliding expiry).
- **Long-Lived API Tokens** (for mobile app & external triggers):
  - Format: `cvr_<random_base64url>` with visible prefix (e.g. `cvr_9fK2...`).
  - Displayed **once** on creation; only SHA-256 hash stored in `api_tokens`.
  - Passed via `Authorization: Bearer cvr_...`.
  - Unified Axum extractor accepts either Session Cookie or Bearer Token for operational endpoints; sensitive account actions (creating/revoking tokens, changing password) require an active browser session.

### Configuration (`bakunin_config`)
Configuration is powered by [`bakunin_config`](https://docs.rs/bakunin_config/latest/bakunin_config/), giving Caviar layered config loading, environment variable overrides, programmatic write-back, and dynamic node config out of the box:
- **Layered Resolution** (lowest to highest priority):
  1. **In-memory defaults**: Safe out-of-the-box defaults defined in code (`init: true` auto-bootstraps the config file on first run if missing).
  2. **Persisted config file** (e.g. `/data/config.toml`, TOML/JSON): Server settings, concurrency, retry policies, and per-trigger / per-node blocks.
  3. **Environment variable overrides** (`CAVIAR_` prefix): Seamlessly overrides any config key in Docker/VPS deployments and keeps secrets out of the config file.
- **Write-Back Support**: `bakunin_config` supports writing edits back to a specific file layer, which prepares Caviar for editing non-secret configuration directly from the CLI or web dashboard without manual file surgery.
- **Flexible `Value` for Future Nodes**: Core app settings deserialize via `serde` into typed structs, while trigger and node configurations (`triggers.<id>`, `nodes.<id>`) are stored and passed as `bakunin_config::Value` maps. Built-in Rust nodes deserialize their slice into typed config structs, and future custom/JS nodes can consume dynamic `Value` configs without requiring changes to Caviar's core config schema.
- **Secrets via Environment Overrides** (stored in `.env` with `chmod 600` on VPS):
  - `CAVIAR_ADMIN_PASSWORD` (initial bootstrap only)
  - `CAVIAR_IMAP_USERNAME`, `CAVIAR_IMAP_PASSWORD` (Bridge-generated password, *not* your main Proton account password)
  - `CAVIAR_TELEGRAM_BOT_TOKEN`, `CAVIAR_TELEGRAM_CHAT_ID`

---

## 6. REST API & Dioxus Operational Dashboard

### Versioned REST API (`/api/v1`)
- **Auth**: `POST /auth/login`, `POST /auth/logout`, `GET /auth/me`, `POST /auth/password`
- **Tokens**: `GET /tokens`, `POST /tokens`, `DELETE /tokens/{id}`
- **Triggers**: `GET /triggers`, `POST /triggers/{id}/run`
- **Queue**: `GET /queue`, `GET /queue/{id}`, `GET /queue/{id}/files`, `POST /queue/{id}/retry`, `DELETE /queue/{id}`
- **History**: `GET /history` (paginated, filterable by topic/status)
- **Health**: `GET /healthz` (unauthenticated liveness check for Docker/reverse proxy)

### Dioxus UI Views (Operational Dashboard)
1. **Login**: Clean single-password login screen.
2. **Queue Monitor**: Active & dead-letter jobs table (UUID, topic, current node, status badge, attempts, next retry, last error) with **Retry**, **Cancel & Cleanup**, and **Inspect Workspace Files** actions.
3. **History**: Chronological log of completed/failed jobs showing extracted EV charging amounts, durations, and per-node execution trace.
4. **Triggers**: Status card per trigger (last run time, last status/error, cursor info) + **"Run Now"** button.
5. **API Tokens & Security**: Create/revoke long-lived Bearer tokens (copy-once modal) and update password.

---

## 7. Docker, CI/CD & VPS Deployment

### Docker Image (`ghcr.io/<owner>/caviar`)
- **Build**: Multi-stage `Dockerfile`:
  1. `cargo-chef` planner/cacher stage for fast Rust dependency builds.
  2. Build `caviar-ui` WASM bundle (`dx build --release`).
  3. Build `caviar-server` release binary.
  4. Runtime stage: `debian:bookworm-slim` + `ca-certificates` + `poppler-utils` (`pdftotext`), running as a dedicated non-root user (`caviar:caviar`), serving static WASM assets + Axum API on port `8080`.

### Proton Mail Bridge Sidecar Setup
- Runs as a sibling service in `docker-compose.yml` (e.g., `shenxn/protonmail-bridge`, pinned to a specific digest/tag) attached **only** to an internal Docker network (never exposing IMAP ports to the host/internet).
- **One-time VPS initialization**:
  1. Run `docker compose run --rm protonmail-bridge init` interactively to sign into ProtonMail (with 2FA) and retrieve the generated Bridge IMAP password.
  2. Credentials persist in the `bridge-data` Docker volume across restarts.
  3. Store the generated IMAP username/password in Caviar's `.env`.

> [!WARNING]
> **VPS Sizing & Bridge Caveat**
> Proton Mail Bridge typically uses ~150–250 MB RAM and can occasionally expire sessions (requiring re-login). Target a VPS with at least **1 GB RAM (+ 1 GB swap)** and monitor Bridge auth failures: if `protonmail_imap` hits an IMAP auth error, Caviar should surface it clearly on the dashboard (and optionally send a Telegram warning!).

### GitHub Actions Pipelines
1. **PR Validation (`.github/workflows/ci.yml`)**:
   - `cargo fmt --all --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - Dioxus WASM build verification (`caviar-ui`)
2. **Publish & Deploy (`.github/workflows/release.yml`)**:
   - On push to `main` or tag `v*`: builds & pushes Docker image to `ghcr.io/<owner>/caviar` (`latest`, `sha-<short>`, and semver tags).
   - **VPS Auto-Update**: Recommended approach is a **GitHub Actions SSH deploy step** (after image push, SSHes into VPS with a scoped deploy key and runs `docker compose pull caviar && docker compose up -d caviar`). *Alternative*: **Watchtower** with `--label-enable` watching only the `caviar` container if you prefer not to store an SSH key in GitHub Secrets.

---

## 8. Documentation (`docs/`)

Every operational workflow, setup step, and built-in node will be documented alongside the code under `docs/`:

- **`docs/setup.md`**: Local development prerequisites (Rust toolchain, `dx` CLI, `poppler-utils`, `sqlx`), running locally, and executing the test suite.
- **`docs/configuration.md`**: How `bakunin_config` layers work (defaults, `/data/config.toml`, `CAVIAR_` env overrides), complete key reference, and secrets handling.
- **`docs/deployment.md`**: Step-by-step VPS deployment with Docker Compose, first-time interactive Proton Mail Bridge initialization & 2FA, Telegram bot creation, reverse proxy (Caddy/HTTPS), and automatic update setup.
- **`docs/nodes/`**: One markdown page per built-in trigger/node plus an index (`README.md`) documenting:
  - Purpose & trigger/node ID
  - Required workspace input files & produced output files (with JSON examples)
  - Configuration keys (`bakunin_config::Value` schema & defaults)
  - Retry vs permanent-failure semantics and troubleshooting tips

---

## 9. Phased Implementation Plan

| Milestone | Scope & Deliverables | Exit Criteria |
| :--- | :--- | :--- |
| **M0: Project Skeleton & CI** | Cargo workspace (`6` crates), MIT license, `bakunin_config` loader + defaults, initial `docs/setup.md` & `docs/configuration.md`, GitHub repo setup, PR validation workflow (`ci.yml`). | `cargo check`, `clippy`, `fmt`, and `test` pass locally and in GitHub Actions PR checks. |
| **M1: Storage & Workflow Engine** | `sqlx` SQLite migrations, repositories, UUID v7 `WorkspaceManager` (atomic file ops), `Trigger`/`Node`/`Workflow` traits, Tokio scheduler + worker loop with retries & startup crash recovery. | Integration tests pass with mock trigger & mock nodes covering multi-step execution, transient retries, permanent `dead_letter`, and simulated restart recovery. |
| **M2: EV Invoice Workflow Nodes** | `protonmail_imap` trigger (with dedup), `pdf_parser` (`pdftotext` -> JSON), `ev_invoice_extractor` (regex), `telegram_sender` (with `wiremock` retry tests), `cleanup` (history + workspace delete), plus per-node docs in `docs/nodes/`. | End-to-end local test runs a fixture email + real anonymized EV invoice PDF through all nodes and sends a test Telegram message, leaving a clean workspace and history entry; every node is documented in `docs/nodes/`. |
| **M3: Auth, API & Dioxus Dashboard** | Argon2id single-user auth, session cookies + Bearer tokens, Axum `/api/v1/*` routes, Dioxus operational dashboard (Login, Queue, History, Triggers, Tokens) bundled with Axum. | Can log in via browser, create an API token, trigger a workflow manually via UI or `curl -H "Authorization: Bearer ..."`, inspect queue/history, and retry/clean dead-letter jobs. |
| **M4: Docker, Bridge & VPS Launch** | Multi-stage `Dockerfile`, `docker-compose.yml` (Caviar + Proton Bridge + Caddy), GHCR `release.yml`, automated VPS update mechanism, `docs/deployment.md`, live production smoke test. | Pushing to `main` publishes to GHCR and updates the VPS; a real EV charging invoice arriving in ProtonMail triggers a Telegram alert within the polling window. |

---

## 10. Post-MVP Roadmap (Phase 2+)

1. **Invoice Archiving Node**: Optional node before `cleanup` to copy invoices to `/data/invoices/YYYY/MM/<provider>_<date>.pdf`.
2. **LLM & Agent Layer**:
   - Direct API provider abstraction (`LlmProvider` trait) starting with **OpenRouter**, **Gemini**, and **Claude** APIs.
   - Research spike on **Antigravity CLI (`agy`)** and **Claude Code CLI** ToS/fair-use compliance and Docker HTTP sidecar architecture.
   - Generic `llm_extractor` node to replace brittle regexes for arbitrary invoices/emails.
3. **Additional Triggers & Channels**: Telegram Bot incoming message trigger (two-way chat with Caviar), filesystem watcher trigger, generic webhook trigger.
4. **Custom Workflows & Scripting**: Embedded JS/TypeScript node runtime (e.g., `rquickjs`/`boa`) and declarative workflow DSL loaded at runtime without recompiling Rust.
5. **Mobile Client**: Reuse `caviar-protocol` + Bearer token auth for a companion mobile app.
