# Caviar v1.0 — System Design & Architecture

> **Status:** Approved Design Blueprint
> **Scope:** Full ground-up rewrite of Caviar for v1.0 (no backward compatibility with MVP v0.x; existing MVP data will be wiped before deployment). `crates/caviar-proton-sidecar` and its independent release workflow remain untouched. Work proceeds directly on `main`.

---

## 1. Vision & Scope

**Caviar** is a self-hosted personal assistant and durable workflow automation engine built in Rust (Axum + Tokio + SQLite) with a React/TypeScript visual studio. Inspired by n8n but tailored specifically to personal automation, Caviar connects to personal email (via Proton Mail Bridge), LLM providers (OpenRouter), messaging (Telegram), and local domain databases to automate invoice tracking, personal finance, and package tracking.

### In Scope for v1.0
- **Durable DAG Workflow Engine**: Node-based visual workflow runner with SQLite persistence, crash recovery, per-job disk workspaces, cron/manual/event triggers, transactional event dispatch, deduplication, dynamic branching (`Switch`), exponential backoff retries, optional `on_error` routing, and human-in-the-loop pause/resume (`AwaitValidation`, `AwaitInput`, `FileUpload`).
- **Schema-Driven Hot-Reloadable Configuration**: Single `config.json` backed in memory by [`rr-value`](https://crates.io/crates/rr-value) (`RRValue`), automatic secret redaction (`"**HIDDEN**"`), and tabbed UI settings—zero server restarts for config edits.
- **Personal Finance System**: Household profiles (`User`), accounts, credit cards, categories, recurring budgets, invoices with file attachments, exact-cent (`i64`) ledger entries, and many-to-many invoice-to-ledger consolidation. Bank CSV imports run purely as user-defined workflows.
- **Package Tracking**: Lightweight order/delivery tracker linked to invoices and updatable manually or via workflows.
- **React + TypeScript Desktop WebApp**: Horizontal node-canvas studio (`@xyflow/react`), live SSE execution monitoring, Action Needed queue, Finance & Package workspaces, and tabbed Settings, optimized for ultra-wide monitors with a Zed OneDark default theme.
- **API-First Contract**: Versioned `/api/v1/*` REST API + SSE stream + generated OpenAPI 3.1 spec (feeding TypeScript codegen and ready for future Android/iOS companion apps).
- **Lean VPS Deployment**: Single Docker image (Axum serving the compiled React static bundle + `poppler-utils`) deployed alongside the existing `caviar-proton-sidecar` container on a 1–2 GB RAM VPS.

### Explicitly Deferred to Post-v1.0
- **Companion Mobile Apps** (Android Kotlin / iOS Swift — read-focused clients consuming `/api/v1/*` via `read_only` Bearer tokens and the generated OpenAPI spec).
- **Schedule / Calendar Management** (v1.1+).
- **Multi-Currency FX Conversion** (v1.0 stores ISO currency codes on records but aggregates in a single default currency).
- **Built-in Carrier Tracking Scrapers** (can be composed in v1.0 via `Request` + `OpenRouter` + `PackageUpdate`).
- **Distributed Batch Barriers / Cyclic Loops** (workflows are pure DAGs; fan-out uses `EmitEvent`).

---

## 2. High-Level Architecture

```mermaid
flowchart LR
    Browser["Desktop WebApp\n(React + TS SPA)"] -->|HTTPS / REST + SSE| Proxy["Reverse Proxy\n(Caddy / Traefik)"]
    Mobile["Future Mobile Apps\n(Read-Only Bearer Token)"] -->|HTTPS / REST| Proxy

    subgraph VPS["VPS (Docker Compose — 1-2 GB RAM)"]
        Proxy --> Server["Caviar Container\n(Axum + Tokio + Static React Bundle + poppler)"]
        subgraph InternalNet["Internal Docker Network"]
            Server <-->|"HTTP + x-sidecar-token"| Sidecar["caviar-proton-sidecar\n(proton-bridge + Local IMAP)"]
        end
        Data[("Volume: CAVIAR_DATA_FOLDER\ncaviar.db, config.json, files/, workspace/")]
        BridgeVol[("Volume: bridge-data\nProton Vault")]
        Server <--> Data
        Sidecar <--> BridgeVol
    end

    Sidecar <-->|Encrypted API| Proton["ProtonMail"]
    Server -->|HTTPS| OpenRouter["OpenRouter API"]
    Server -->|HTTPS| Telegram["Telegram Bot API"]
    Server -->|HTTPS| External["External URLs (Request Node)"]
```

### Key Architectural Principles
1. **Single-Container Production Runtime**: Vite compiles the React frontend during Docker build; Axum serves `web/dist/` statically with SPA fallback. No Node.js process runs in production.
2. **Pure DAG Workflows + Transactional Events**: No cyclic loops or loop stacks. Multi-item fan-out happens via `EmitEvent` (spawning independent child jobs with isolated workspaces and retries), while I/O workspace nodes natively accept arrays.
3. **Crash-Safe Durability**: All job state, workflow snapshots, dedup keys, sessions, and domain data live in SQLite (WAL mode). Event-triggered jobs are inserted in the same SQLite transaction as the emitting step or domain mutation.
4. **Strict Rust Standards**: Rust Edition 2024, `unsafe_code = "forbid"` workspace-wide (no mutating global env vars in tests), honest dependencies (zero unused deps under `clippy -D warnings`).

---

## 3. Repository & Cargo Workspace Layout

```text
caviar/
├── Cargo.toml                        # Workspace manifest (Edition 2024, unsafe_code = "forbid")
├── project_v1.md                     # This architecture & design document
├── crates/
│   ├── caviar-proton-sidecar/        # [UNCHANGED] Proton Mail Bridge HTTP sidecar
│   ├── caviar-protocol/              # /api/v1/* DTOs, SSE payloads, utoipa OpenAPI schemas
│   ├── caviar-storage/               # sqlx SQLite (WAL) migrations & repositories
│   ├── caviar-core/                  # Node trait, RRValue interpolation/expr engine,
│   │                                 # InMemConfig, DAG validator, Worker/Cron/EventBus,
│   │                                 # WorkspaceManager, Finance & Package services
│   ├── caviar-nodes/                 # Built-in v1.0 Node implementations (Flow, Human, IO, Domain)
│   └── caviar-server/                # Axum router, Auth middleware, SSE hub, OpenAPI export,
│                                     # static SPA serving, graceful shutdown
├── web/                              # Vite + React + TypeScript desktop WebApp
│   ├── package.json
│   ├── src/
│   │   ├── api/                      # Generated schema.d.ts (openapi-typescript) + fetch/SSE client
│   │   ├── themes/                   # Semantic CSS tokens (zed-onedark default, light, ...)
│   │   ├── components/               # Layout, collapsible sidebar, common UI primitives
│   │   ├── features/
│   │   │   ├── workflows/            # @xyflow/react canvas, node palette, inspector, live trace
│   │   │   ├── jobs/                 # Active jobs, DLQ retry, history, workspace file viewer
│   │   │   ├── action-needed/        # Pending AwaitValidation / AwaitInput / FileUpload tasks
│   │   │   ├── finance/              # Overview, budgets, invoices, consolidation, ledger, accounts
│   │   │   ├── packages/             # Active & delivered packages linked to invoices
│   │   │   └── settings/             # Schema-driven tabbed config, API tokens, Proton Bridge, Dedup
│   └── ...
├── deploy/
│   ├── Dockerfile                    # Multi-stage: Node (web) + cargo-chef (Rust) + debian-slim
│   ├── docker-compose.yml            # caviar + protonmail-bridge (+ reverse proxy notes)
│   └── protonmail-bridge/            # [UNCHANGED] Proton sidecar Dockerfile & entrypoint
└── .github/workflows/
    ├── ci.yml                        # fmt, clippy, cargo test, OpenAPI diff check, web build/lint
    ├── release.yml                   # Multi-stage Docker build & push to GHCR (+ VPS deploy)
    └── release-proton-bridge.yml     # [UNCHANGED] Independent sidecar release pipeline
```

*(Note: `crates/trials` is removed once its finalized types are implemented in `caviar-core` and `caviar-storage` in M0/M1.)*

---

## 4. Environment, Persistent Data & Configuration

### 4.1 Environment Variables
Only minimal bootstrap configuration comes from environment variables:

| Variable | Required | Default | Purpose |
| :--- | :---: | :--- | :--- |
| `CAVIAR_PASSWORD` | Yes | — | Single login password. Hashed once in memory at startup via Argon2id; never written to disk. Changing it requires updating the env var and restarting. |
| `CAVIAR_DATA_FOLDER` | No | `.caviar` | Root directory for all persistent state (mounted as a Docker volume in production). |
| `CAVIAR_BIND_ADDR` | No | `0.0.0.0:8080` | HTTP bind address for Axum. |
| `CAVIAR_SECURE_COOKIES` | No | `true` | Sets `Secure` attribute on session cookies (`false` for local plain-HTTP dev). |

### 4.2 Data Directory Layout (`CAVIAR_DATA_FOLDER`)
```text
<CAVIAR_DATA_FOLDER>/
├── caviar.db                 # SQLite database (WAL mode, foreign keys ON)
├── config.json               # Runtime configuration (mode 0600, atomic writes)
├── files/                    # Persistent files managed by stored_files table (e.g. YYYY/MM/<uuid>_<name>)
└── workspace/
    └── <job_id>/             # Per-job ephemeral scratch directory (UUID v7)
```

### 4.3 Schema-Driven `InMemConfig` (`RRValue`)
All runtime settings—engine concurrency, workspace retention, default currency, OpenRouter key, Telegram bot token, Proton sidecar URL/token—live in `config.json` and are loaded into memory as an `RRValue` behind `Arc<RwLock<InMemConfig>>`:

```rust
pub struct ConfigFieldSchema {
    pub section: &'static str,      // Settings tab name (e.g., "General", "Engine", "OpenRouter", "Telegram")
    pub path: &'static str,         // RRValue path (e.g., "nodes.openrouter.api_key")
    pub label: &'static str,
    pub description: &'static str,
    pub value_type: ConfigFieldType,// String | Int | Float | Bool | Enum(&[&str])
    pub default: RRValue,
    pub is_secret: bool,            // Auto-added to `hidden` list
}

pub struct InMemConfig {
    pub value: RRValue,
    pub hidden: Vec<String>,        // Static paths derived from registered `is_secret == true` fields
    pub schema: Vec<ConfigFieldSchema>,
}
```

#### Lifecycle & Redaction Rules
1. **Startup**: Core subsystems and every registered `Node` declare their `ConfigFieldSchema` entries. Defaults are merged with existing `config.json` (or bootstrapped if missing). All `is_secret: true` paths populate `hidden`.
2. **Read (`GET /api/v1/config`)**: Clones `value`, replaces every non-empty path in `hidden` with the sentinel `"**HIDDEN**"` (unset/empty secrets remain `""` / `null` so the UI knows whether a secret is configured), and returns `{ values, schema }`.
3. **Update (`PUT /api/v1/config`)**:
   - Acquires write lock on `InMemConfig`.
   - For each path in `hidden`:
     - If incoming value is `"**HIDDEN**"` → restores the existing in-memory value.
     - If incoming value is `""` or `None` → clears the secret.
     - Otherwise → stores the new secret value.
   - Validates types and constraints against `schema`.
   - Atomically writes `config.json.tmp` (with `0600` permissions on Unix) and renames to `config.json`, then updates in-memory `value`.
4. **Hot Reload**: Because nodes read their config slice from `NodeContext` on each execution (rather than cloning at startup), any secret rotation or setting update takes effect immediately on the very next node run.
5. **Security Note**: `config.json` is stored in plaintext with `0600` permissions inside `CAVIAR_DATA_FOLDER`. Host/volume backups must be treated as sensitive.

#### Core Configuration Keys (Initial Schema)
- **General**: `general.default_currency` (`"EUR"`), `general.timezone` (`"UTC"`), `general.base_url` (used in Telegram deep links to Action Needed).
- **Engine**: `engine.max_concurrent_jobs` (`2`), `engine.max_event_depth` (`5`), `engine.workspace_retention` (`"delete_on_success"` | `"keep_24h"` | `"keep_always"`), `engine.default_retry_max_attempts` (`3`), `engine.default_retry_base_secs` (`30`).
- **Proton Sidecar**: `nodes.proton.sidecar_url` (`"http://protonmail-bridge:8090"`), `nodes.proton.sidecar_token` *(secret)*.
- **OpenRouter**: `nodes.openrouter.api_key` *(secret)*, `nodes.openrouter.base_url` (`"https://openrouter.ai/api/v1"`), `nodes.openrouter.default_model` (`"google/gemini-2.5-flash"`).
- **Telegram**: `nodes.telegram.bot_token` *(secret)*, `nodes.telegram.default_chat_id`.

---

## 5. Authentication & Security

### 5.1 Single-Password Web Sessions
- On startup, `CAVIAR_PASSWORD` is hashed in memory with **Argon2id** (random salt per boot).
- `POST /api/v1/auth/login` applies in-memory IP rate limiting (e.g., 5 attempts/min with backoff), verifies the submitted password in constant time via Argon2id, generates a 256-bit cryptographically random token, stores `SHA-256(token)` in SQLite `sessions` (30-day sliding expiry, survives restarts), and sets an `HttpOnly; SameSite=Lax` (`Secure` when `CAVIAR_SECURE_COOKIES=true`) cookie.
- `POST /api/v1/auth/logout` deletes the session row and clears the cookie.

### 5.2 Scoped Bearer API Tokens (Companion Apps & Webhooks)
- Managed in Settings → **API Tokens** tab (`GET/POST/DELETE /api/v1/tokens`).
- Format: `cvr_<base64url_random>`, displaying a short visible `token_prefix` (e.g., `cvr_9fK2...`) and showing the full secret **once** on creation; only `SHA-256(token)` is persisted.
- **Scopes**:
  - `read_only`: `GET` access to Finance, Packages, Workflows, Jobs, History, and SSE stream (designed for future Android/iOS companion apps).
  - `trigger`: `POST /api/v1/workflows/{id}/run` and `POST /api/v1/events/emit` (for external webhooks / Apple Shortcuts / Tasker).
  - `full`: All operational read/write endpoints.
- **Browser-Session-Only Endpoints**: `PUT /api/v1/config`, `POST/DELETE /api/v1/tokens`, and `/api/v1/integrations/proton/{auth,logout}` strictly require an active browser session cookie (rejected for Bearer tokens).

### 5.3 Proton Sidecar Ephemeral Auth Proxy
Caviar never stores ProtonMail credentials. Axum exposes session-only proxy endpoints:
- `GET /api/v1/integrations/proton/status` → `sidecar GET /status`
- `POST /api/v1/integrations/proton/auth` → `sidecar POST /auth` (credentials forwarded ephemerally in memory)
- `POST /api/v1/integrations/proton/logout` → `sidecar POST /logout`

### 5.4 Workspace & File Safety
- `WorkspaceManager` strictly resolves paths relative to `<CAVIAR_DATA_FOLDER>/workspace/<job_id>/`, rejecting `..`, symlinks escaping the root, and absolute paths.
- Persistent files in `stored_files` are served exclusively by UUID (`GET /api/v1/files/{id}`) with safe `Content-Disposition` headers—never by user-supplied filesystem paths.

---

## 6. Durable DAG Workflow Engine

### 6.1 Graph Model & Validation
Workflows are stored in SQLite as JSON graphs representing **Directed Acyclic Graphs (DAGs)**:

```rust
pub struct WorkflowDefinition {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub status: WorkflowStatus,                 // Active | Inactive | Invalid
    pub cron: Option<String>,                   // Standard 5-field cron expression
    pub subscribed_events: Vec<String>,         // Event names that spawn a job
    pub entry_node_id: Option<String>,          // Explicit entry node (optional if single root / Start node)
    pub nodes: HashMap<String, WorkflowNode>,   // node_id -> node config + edges + UI layout
}

pub struct WorkflowNode {
    pub id: String,                             // Unique within workflow (used in {{node_id.field}})
    pub label: String,
    pub node_key: String,                       // Registered Node::key() (e.g. "openrouter", "switch")
    pub input: RRValue,                         // Map of configured inputs (may contain {{...}} templates)
    pub branches: HashMap<String, String>,      // branch_key -> target workflow node_id (single edge per branch)
    pub retry_override: Option<RetryPolicy>,    // Optional override of node's default retry policy
    pub ui: NodeUiPosition,                     // { x: f64, y: f64 } for React Flow canvas
}
```

#### Static Validation Rules
Incomplete or invalid drafts can always be saved (`WorkflowStatus::Invalid` or `Inactive`) with structured validation diagnostics returned to the canvas. A workflow can only be set to **`Active`** or executed when all checks pass:
1. **Entry point**: Either an explicit `Start` node, explicit `entry_node_id`, or a single root node with in-degree `0` among reachable nodes. (`Start` and `End` nodes are optional markers on the canvas; any unconnected branch terminates the job cleanly.)
2. **Acyclic (DAG)**: Kahn's algorithm / DFS confirms zero cycles.
3. **Node & branch integrity**: Every `node_key` exists in the `NodeRegistry`; every required `NodeField` is present; every branch key exists in `node.branches(&step.input)` (or is `"on_error"`); every branch target ID exists in `nodes`.
4. **Cron & expression syntax**: Cron expression (if set) parses cleanly; `Switch` expressions and `{{...}}` interpolation templates parse without syntax errors.
5. **Startup audit**: If a server upgrade changes a node's required inputs, affected workflows are automatically marked `Invalid` with a diagnostic message rather than crashing startup.

### 6.2 `Node` Trait, Context & Outcomes
Nodes are stateless `Send + Sync` singletons registered at startup in `NodeRegistry`:

```rust
#[async_trait]
pub trait Node: Send + Sync {
    fn key(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn category(&self) -> NodeCategory;          // Flow | Human | IoExternal | Finance | Packages
    fn description(&self) -> &'static str;
    fn config_schema(&self) -> Vec<ConfigFieldSchema> { vec![] }
    fn inputs(&self) -> &[NodeField];
    fn branches(&self, configured_input: &RRValue) -> Vec<NodeBranch>;
    fn default_retry_policy(&self) -> RetryPolicy { RetryPolicy::none() }

    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome;
}
```

- **`NodeContext`** provides:
  - `job_id: Uuid`, `workflow_id: Uuid`, `correlation_id: Uuid`, `event_depth: u8`
  - `workspace: WorkspaceHandle` (atomic `write_bytes`, `write_json`, `read_bytes`, `list_files` inside `workspace/<job_id>/`)
  - `config: ConfigReader` (reads live slices from `Arc<RwLock<InMemConfig>>`)
  - `services: Arc<AppServices>` (SQLite repos, Finance & Package services, Dedup repo, `reqwest::Client`, Proton sidecar client, `StoredFiles` manager)
  - `resume_payload: Option<RRValue>` (populated when resuming a node from `WaitingUser`)

- **`NodeOutcome`**:
  ```rust
  pub enum NodeOutcome {
      /// Advance along `branch` (or complete if branch has no outgoing edge).
      Next { branch: Arc<str>, value: RRValue, events: Vec<EmittedEvent> },
      /// Explicitly end the workflow (returned by `End` node).
      Complete { value: RRValue, events: Vec<EmittedEvent> },
      /// Pause job awaiting human action (approval, form input, or file upload).
      WaitUser { prompt: UserPromptSpec },
      /// Pause job until `wake_at`, then continue along `branch` with `value`.
      WaitUntil { wake_at: DateTime<Utc>, branch: Arc<str>, value: RRValue },
      /// Transient failure; engine retries with exponential backoff (or explicit `after`).
      Retry { reason: String, after: Option<Duration> },
      /// Permanent failure; routes to `on_error` branch if wired, else transitions job to `Failed`.
      Fail { reason: String },
  }
  ```

### 6.3 Interpolation & `Switch` Expression Engine
Input resolution runs recursively over `WorkflowNode.input` (`RRValue`) right before `Node::run`:

1. **Namespaces**:
   - `{{$path}}` — Immediate predecessor node's output `value` (or `{{$}}` for the whole value).
   - `{{$input.path}}` — Initial job trigger payload (event data, manual input, uploaded files list).
   - `{{$job.id}}`, `{{$job.workflow_id}}`, `{{$job.correlation_id}}` — Job metadata.
   - `{{<node_id>.<path>}}` — Output of any previously executed node in this job (using `rr-value`'s `get_path`, including array indices like `proton_read.messages.0.subject` and quoted keys). `{{<node_id>.$branch}}` returns the branch key taken by that node.
2. **Typed vs String Resolution**:
   - **Whole-expression string** (e.g. `"{{$messages}}"` or `"{{extract.amount_cents}}"`): resolves directly to the raw **`RRValue`**, preserving `Array`, `Map`, `Int`, `Float`, `Bool`, `None`.
   - **Mixed / multi-placeholder string** (e.g. `"Paid {{$amount}}€ to {{$vendor}}"`): interpolates each expression and formats into `RRValue::String`.
   - **Missing paths & fallbacks**: Missing paths fail fast (catching typos immediately) unless an explicit null-coalescing fallback is given via `??` (e.g., `{{parse_pdf.full_text ?? ""}}`).
3. **`Switch` Dynamic Branches & Expression Evaluator**:
   - `Switch` accepts `cases: [{ key, label, expr }]`. `Node::branches(&input)` dynamically exposes one handle per `case.key` plus `"default"`.
   - Expressions are evaluated by a small, deterministic, pure-Rust parser/evaluator over `RRValue` supporting:
     - Comparisons: `==`, `!=`, `<`, `<=`, `>`, `>=`
     - Boolean logic: `&&`, `||`, `!`, parentheses `(...)`
     - Built-in predicates/helpers: `contains(a, b)`, `starts_with(a, b)`, `ends_with(a, b)`, `is_empty(a)`, `exists(path)`, `len(a)`, `lower(a)`, `to_cents(str_or_num)`
   - The same expression helpers are reused by the **`Transform`** node.

### 6.4 Job Lifecycle, Snapshots & Crash Recovery

```mermaid
stateDiagram-v2
    [*] --> Ready: Cron / Manual / Event creates job + workflow snapshot
    Ready --> Running: Worker acquires semaphore permit
    Running --> Ready: NodeOutcome::Next (advance current_node, reset attempt)
    Running --> WaitingUser: NodeOutcome::WaitUser (emit system.job.waiting_user)
    WaitingUser --> Ready: User submits approval / form / file (sets resume_payload)
    Running --> WaitingTime: NodeOutcome::WaitUntil(wake_at)
    WaitingTime --> Ready: wake_at reached
    Running --> WaitingRetry: NodeOutcome::Retry (attempt < max_attempts)
    WaitingRetry --> Ready: next_run_at reached
    Running --> Failed: NodeOutcome::Fail or retries exhausted (no on_error edge)
    Failed --> Ready: Manual Retry (same snapshot) OR Restart on latest workflow
    Failed --> Archived: User Dismisses to job_history
    Running --> Completed: NodeOutcome::Complete or unconnected branch
    Ready --> Cancelled: User cancels job
    WaitingUser --> Cancelled: User cancels job
    WaitingTime --> Cancelled: User cancels job
    WaitingRetry --> Cancelled: User cancels job
    Completed --> Archived: Move to job_history + workspace retention policy
    Cancelled --> Archived: Move to job_history + cleanup workspace
    Archived --> [*]
```

- **Workflow Snapshot**: On creation, `jobs.workflow_snapshot_json` stores an immutable copy of the workflow graph. Automatic resumes (restart recovery, `WaitingUser`, `WaitingRetry`, `WaitingTime`) always run against this snapshot so editing a workflow on the canvas never breaks in-flight jobs.
- **Manual Retry on `Failed` Jobs**:
  - *Retry step*: re-runs `current_node` with the job's existing snapshot (for external outages / transient bugs).
  - *Restart on latest*: resets the job to the workflow's *latest* validated graph from `Start` using the original `input` (for when you fixed a prompt, regex, or edge).
- **DLQ Behavior**: `Completed` and `Cancelled` jobs move immediately to `job_history` (and clean up `workspace/<job_id>/` per `engine.workspace_retention`). `Failed` jobs remain in `jobs` with their workspace intact for inspection/retry until manually retried or dismissed to `job_history`.
- **Crash Recovery**: On boot, any `jobs` row still marked `Running` (from an unclean kill/OOM) is reset to `Ready` before the worker loop starts.
- **Runtime Concurrency**:
  - Event-driven `tokio::sync::Notify` wakes the worker immediately on new/resumed jobs, backed by a lightweight 5s timer sweep for due `WaitingRetry` / `WaitingTime` jobs.
  - Bounded concurrency via `tokio::sync::Semaphore` (`engine.max_concurrent_jobs`, default `2`).
  - Cron scheduler runs in a supervised Tokio task reloading schedules whenever a workflow is saved/toggled.
  - Graceful `SIGTERM`/`SIGINT` stops acquiring new jobs and waits up to 15s for in-flight nodes to finish.

### 6.5 Transactional Event Bus & Event Catalog
- **Transactional Dispatch**: Whenever a node emits events (`EmitEvent` or any node returning `events`) or a Finance/Package CRUD operation commits, the dispatcher resolves all `Active` workflows subscribed to each event name and inserts their new `jobs` rows **within the same SQLite transaction**, then triggers `Notify` after commit. Zero lost events on crash; no external queue broker.
- **Infinite-Loop Guard**:
  - Every job carries `correlation_id: Uuid` and `event_depth: u8` (`0` for manual/cron/API triggers; `+1` per event hop).
  - Dispatch rejects spawns exceeding `engine.max_event_depth` (default `5`) and prevents a `workflow_id` from re-triggering itself within the same `correlation_id` (unless explicitly opted in).
  - Domain-mutating nodes default to `emit_events: true` with a boolean toggle to perform silent writes.
- **Namespaced Event Catalog (`GET /api/v1/events/catalog`)**:
  - Returns every built-in system and domain event (with description + `NodeField` payload schema) plus all custom event names currently referenced by `EmitEvent` nodes across workflows—enabling autocomplete, validation, and `{{$input.*}}` hints in the React canvas.
  - **Built-in System Events**:
    - `system.job.waiting_user` (`{ job_id, workflow_id, workflow_name, node_id, title, message }`)
    - `system.job.failed` (`{ job_id, workflow_id, workflow_name, node_id, error }`)
    - `system.proton.auth_error` (`{ error }`)
  - **Built-in Domain Events**:
    - `finance.invoice.created`, `finance.invoice.updated`, `finance.invoice.paid`, `finance.invoice.deleted`
    - `finance.ledger.created`, `finance.ledger.updated`, `finance.ledger.deleted`
    - `finance.budget.created`, `finance.budget.updated`
    - `packages.package.created`, `packages.package.updated`, `packages.package.delivered`, `packages.package.deleted`
  - **Custom Events**: Any non-reserved event name emitted by `EmitEvent` (e.g., `custom.email_received`, `custom.csv_row`).

---

## 7. Starter Node Catalog (v1.0)

Categories exist strictly for organizing the UI node palette. Workspace-oriented I/O nodes natively accept arrays / `"all"` to avoid needing in-job loops.

| Category | Node Key | Purpose & Key Inputs / Outputs | Branches |
| :--- | :--- | :--- | :--- |
| **Flow** | `start` | Optional explicit entry marker; passes through `$input`. | `ok` |
| **Flow** | `end` | Optional explicit terminal marker; sets final job summary `value` & optional `events`. | *(terminal)* |
| **Flow** | `switch` | Ordered `cases: [{ key, label, expr }]` evaluated over `RRValue`. | `<case.key>...`, `default` |
| **Flow** | `emit_event` | Inputs: `events: String \| Vec<String>`, `data: RRValue`, `split_array: bool` (default `false`), `context?: Map`. When `split_array = true`, emits Cartesian `events × data` with `{ item, index, total, context }` and continues immediately. | `ok`, `empty` |
| **Flow** | `deduplicate` | Backed by `dedup_keys(scope, key, expires_at?)`. Supports single `key` mode (`new`/`duplicate`) or array filter mode (`items`, `key_path` → `new_items`). | `new` / `duplicate` (or `has_new` / `empty`) |
| **Flow** | `delay` | Pauses job in `WaitingTime` for `duration_secs` or until ISO `until` timestamp. | `ok` |
| **Flow** | `transform` | Builds an output `Map` using interpolation & expression helpers (`to_cents`, regex capture, field mapping). | `ok` |
| **Human** | `await_validation` | Pauses in `WaitingUser` with `title`, `message`, optional `links` & `details`. | `approved`, `rejected` |
| **Human** | `await_input` | Pauses in `WaitingUser` requesting typed form fields (`text`, `number`, `bool`, `select`). | `submitted`, `cancelled` |
| **Human** | `file_upload` | Pauses in `WaitingUser` requesting 1..N file uploads (`accepted_extensions`, `links`); saves files to `workspace/<job_id>/` and outputs file metadata list. | `uploaded`, `cancelled` |
| **IO & External** | `proton_mail_reader` | Calls `caviar-proton-sidecar` `POST /messages/search` (`folder`, `lookback_hours`, `sender_filter`, `subject_contains`, `require_pdf`). Stateless; pair with `deduplicate`. | `ok`, `empty` |
| **IO & External** | `proton_mail_download` | Downloads attachment(s) from sidecar (`folder`, `uid`, `attachment_indices` or `all: true`) into `workspace/<job_id>/`. | `ok` |
| **IO & External** | `pdf_reader` | Runs `pdftotext -layout` (`poppler-utils`) on specified PDF(s) or all `*.pdf` in workspace, writing `<name>.pdf.json` and outputting extracted text/pages. | `ok`, `empty` |
| **IO & External** | `csv_reader` | Parses a workspace CSV file (`file`, `delimiter`, `has_headers`) into an array of row maps (powers Bank CSV import workflows). | `ok`, `empty` |
| **IO & External** | `backup` | Copies workspace file(s) (`files: Vec<String>` or `"all"`) into persistent `CAVIAR_DATA_FOLDER/files/` and creates `stored_files` records, returning `file_ids`. | `ok` |
| **IO & External** | `openrouter` | Calls OpenRouter chat completions (`model?`, `system_prompt`, `prompt`, `expect_json: bool`, `temperature?`). Auto-parses JSON response into `RRValue` when `expect_json = true`. | `ok` |
| **IO & External** | `telegram` | Sends message via Telegram Bot API (`text`, `parse_mode`, `chat_id?`); respects `429 retry_after`. | `ok` |
| **IO & External** | `request` | Generic HTTP client (`method`, `url`, `headers?`, `query?`, `body?`, `timeout_secs?`, `parse_json?`). | `ok`, `http_error` |
| **Finance** | `finance_create_invoice` | Creates an `Invoice` (with optional `file_ids`, `category_id`, `user_id`, `emit_events`). If `category_id` is omitted, auto-resolves via `provider_category_mappings` using `provider`. | `ok` |
| **Finance** | `finance_update_invoice` | Updates fields/status on an existing `Invoice`. | `ok`, `not_found` |
| **Finance** | `finance_find_invoices` | Queries invoices by `status`, `provider`, `user_id`, date/amount range. | `ok`, `empty` |
| **Finance** | `finance_consolidate_invoice` | Marks invoice(s) paid by creating a `LedgerRow` or linking to an existing `ledger_row_id` via `invoice_ledger_links`. | `ok` |
| **Finance** | `finance_create_ledger_row` | Creates a `LedgerRow` (supports `external_fingerprint` idempotent upsert so CSV imports never duplicate). If `category_id` is omitted, auto-resolves via `provider_category_mappings` using `merchant`/`description`. | `created`, `duplicate` |
| **Finance** | `finance_find_ledger_rows` | Queries ledger entries by account, category, date range, user, kind. | `ok`, `empty` |
| **Finance** | `finance_lookup_category` | Looks up a provider/merchant string in `provider_category_mappings` (lets workflows skip an `openrouter` classification call when a known provider is already mapped). | `matched`, `unmatched` |
| **Finance** | `finance_budget_status` | Computes current-period spend, remaining amount, and `%` used for one or all budgets (used to drive Telegram budget-alert workflows). | `ok` |
| **Packages** | `package_create` | Creates a `Package` (optionally linked to `invoice_id` & `user_id`). | `ok` |
| **Packages** | `package_update` | Updates package `status`, `tracking_id`, `url`, `expected_delivery`, `delivered_at`. | `ok`, `not_found` |
| **Packages** | `package_find` | Queries packages by `status`, `tracking_id`, `provider`, `invoice_id`. | `ok`, `empty` |

*(Any node may also wire an optional **`on_error`** branch to handle permanent failures inside the workflow instead of moving the job to `Failed`.)*

---

## 8. Domain Architecture: Personal Finance & Package Tracking

### 8.1 Core Domain Conventions
- **Money**: All amounts are non-negative `i64` minor units (`amount_cents`, e.g., `1245` = `12.45 EUR`). Every financial table stores an ISO 4217 `currency` string (defaulting to `general.default_currency`, e.g., `"EUR"`). v1.0 aggregates single-currency reports/budgets.
- **Users as Profiles**: `users` represents household members/personas (e.g., *"David"*, *"Partner"*) used purely for filtering, budgets, and workflow logic—not login credentials. `user_id` is nullable (`Option<Uuid>`) across Accounts, Credit Cards, Budgets, Invoices, Ledger Rows, and Packages, where `NULL` means **Shared / Household**.
- **Bank CSV Imports**: Handled purely via workflows! Users start a workflow manually with an uploaded CSV file (`POST /api/v1/workflows/{id}/run` multipart), parsed by `csv_reader`, deduplicated via `external_fingerprint` (or `deduplicate`), optionally classified by `openrouter`, and stored with `finance_create_ledger_row`.

### 8.2 Entity Relationship Diagram

```mermaid
erDiagram
    users ||--o{ accounts : "owns (nullable=shared)"
    users ||--o{ credit_cards : "owns (nullable=shared)"
    users ||--o{ budgets : "scoped to (nullable=shared)"
    users ||--o{ invoices : "assigned to (nullable=shared)"
    users ||--o{ ledger_rows : "assigned to (nullable=shared)"
    users ||--o{ packages : "recipient (nullable=shared)"

    accounts ||--o{ credit_cards : "settles"
    accounts ||--o{ ledger_rows : "account"
    credit_cards ||--o{ ledger_rows : "paid with (optional)"

    categories ||--o{ budget_categories : "grouped in"
    budgets ||--o{ budget_categories : "tracks"
    categories ||--o{ provider_category_mappings : "default for provider"
    categories ||--o{ invoices : "classifies"
    categories ||--o{ ledger_rows : "classifies"

    invoices ||--o{ invoice_ledger_links : "consolidated by"
    ledger_rows ||--o{ invoice_ledger_links : "pays"
    invoices ||--o{ invoice_files : "attaches"
    stored_files ||--o{ invoice_files : "file"
    invoices ||--o{ packages : "ships"
```

### 8.3 Invoice Consolidation Semantics
- **Invoices** track obligations (`Unpaid`, `PartiallyPaid`, `Paid`, `Overdue`, `Cancelled`), independent of bank account postings.
- **Consolidation** uses `invoice_ledger_links(invoice_id, ledger_row_id, allocated_cents)` supporting:
  - **1:1** — Pay an invoice directly (either creating a new `LedgerRow` or matching an imported bank row).
  - **N:1** — Link multiple unpaid invoices (e.g., individual monthly charges) to a single consolidated bank debit without double-counting.
  - **1:N** — Allocate multiple partial/installment `LedgerRow`s to one invoice; the invoice stays `PartiallyPaid` until `SUM(allocated_cents) >= invoice.amount_cents`, at which point it transitions to `Paid` (setting `paid_at` and emitting `finance.invoice.paid`).
- **Budget Calculation**: Sums `ledger_rows.amount_cents` where `kind = 'expense'` and `excluded_from_budget = 0`, filtered by the budget's `categories`, `user_id` (if set), and active `frequency` window (`Daily`, `Weekly`, `Monthly`, `Yearly`). Alerts/notifications are never hardcoded—they are driven by workflows calling `finance_budget_status` + `switch` + `telegram`.
- **Provider → Category Auto-Mapping**: A lightweight `provider_category_mappings` lookup maps normalized provider/merchant strings (case-insensitive exact match first, with optional `contains` match for messy bank CSV merchant descriptions like `"PINGO DOCE LISBOA 123"`) to a `category_id` (FK to `categories`, so renaming a category never breaks mappings). Whenever a new `Invoice` (via `provider`) or `LedgerRow` (via `merchant` or `description`) is created with `category_id = None`—from either the UI or a workflow—the Finance service automatically resolves and assigns the mapped category. Workflows can also call `finance_lookup_category` upfront to skip an `openrouter` classification call for known providers.

---

## 9. SQLite Database Schema (`caviar-storage`)

SQLite runs in **WAL mode** (`PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;`), using **UUID v7** strings for time-sortable primary keys and ISO-8601 UTC timestamps (`TEXT`).

### 9.1 Auth, Files & Workflow Tables

| Table | Key Columns | Purpose |
| :--- | :--- | :--- |
| `sessions` | `id` (PK), `token_hash` (UNIQUE), `expires_at`, `last_used_at`, `user_agent`, `created_at` | Persistent web UI login sessions |
| `api_tokens` | `id` (PK), `name`, `scope` (`read_only`\|`trigger`\|`full`), `token_prefix`, `token_hash` (UNIQUE), `expires_at?`, `revoked_at?`, `last_used_at?`, `created_at` | Scoped Bearer tokens for companion apps & triggers |
| `stored_files` | `id` (PK), `rel_path` (UNIQUE), `original_filename`, `mime_type`, `size_bytes`, `sha256`, `created_at` | Persistent files under `CAVIAR_DATA_FOLDER/files/` |
| `workflows` | `id` (PK), `name`, `description`, `status` (`active`\|`inactive`\|`invalid`), `validation_errors_json?`, `cron?`, `subscribed_events_json`, `definition_json`, `created_at`, `updated_at` | Visual workflow definitions |
| `jobs` | `id` (PK, UUIDv7), `workflow_id` (FK), `workflow_name`, `workflow_snapshot_json`, `trigger_kind` (`manual`\|`cron`\|`event`), `trigger_source`, `correlation_id`, `event_depth`, `status` (`ready`\|`running`\|`waiting_user`\|`waiting_retry`\|`waiting_time`\|`failed`), `current_node_id`, `attempt`, `next_run_at?`, `input_json`, `results_json`, `trace_json`, `waiting_prompt_json?`, `resume_payload_json?`, `last_error?`, `created_at`, `updated_at` | Active, paused, retrying & DLQ-failed jobs |
| `job_history` | `id` (PK, UUIDv7), `workflow_id`, `workflow_name`, `trigger_kind`, `trigger_source`, `correlation_id`, `status` (`completed`\|`failed`\|`cancelled`), `input_json`, `output_json`, `trace_json`, `last_error?`, `started_at`, `finished_at` | Archived terminal job audit log |
| `dedup_keys` | `scope`, `key` (Composite PK), `metadata_json?`, `created_at`, `expires_at?` | Reusable deduplication state for `Deduplicate` node |

### 9.2 Finance & Package Tables

| Table | Key Columns | Purpose |
| :--- | :--- | :--- |
| `users` | `id` (PK), `name` (UNIQUE), `created_at`, `updated_at` | Household profiles for filtering/budgets |
| `categories` | `id` (PK), `name` (UNIQUE), `color?`, `icon?`, `created_at` | Expense & income classification |
| `provider_category_mappings` | `id` (PK), `provider_pattern` (UNIQUE, lowercased/trimmed), `match_mode` (`exact`\|`contains`), `category_id` (FK `categories`, ON DELETE CASCADE), `created_at`, `updated_at` | Automatic provider/merchant → category lookup when creating invoices or ledger rows |
| `budgets` | `id` (PK), `name`, `amount_cents`, `currency`, `frequency` (`daily`\|`weekly`\|`monthly`\|`yearly`), `user_id?` (FK `users`), `created_at`, `updated_at` | Periodic spending targets |
| `budget_categories` | `budget_id` (FK), `category_id` (FK) (Composite PK) | M2M link between budgets and categories |
| `accounts` | `id` (PK), `name`, `user_id?` (FK `users`), `bank`, `currency`, `iban?`, `bic?`, `swift?`, `account_number?`, `last_sync?`, `created_at`, `updated_at` | Bank / cash / savings accounts |
| `credit_cards` | `id` (PK), `name`, `user_id?` (FK `users`), `account_id?` (FK `accounts`), `provider`, `last4?`, `valid_until?`, `physical` (BOOL), `created_at`, `updated_at` | Physical & virtual credit cards |
| `invoices` | `id` (PK), `provider`, `reference?`, `description?`, `amount_cents`, `currency`, `invoice_date`, `due_date`, `paid_at?`, `status` (`unpaid`\|`partially_paid`\|`paid`\|`overdue`\|`cancelled`), `category_id?` (FK), `user_id?` (FK), `created_at`, `updated_at` | Upcoming & historical bills/invoices |
| `invoice_files` | `invoice_id` (FK `invoices`), `file_id` (FK `stored_files`) (Composite PK) | Persistent PDF/image attachments per invoice |
| `ledger_rows` | `id` (PK), `kind` (`expense`\|`income`), `amount_cents`, `currency`, `date`, `description`, `merchant?`, `notes?`, `account_id` (FK `accounts`), `credit_card_id?` (FK `credit_cards`), `category_id?` (FK), `user_id?` (FK), `external_fingerprint?` (UNIQUE per `account_id`), `excluded_from_budget` (BOOL), `created_at`, `updated_at` | Canonical posted financial transactions |
| `invoice_ledger_links` | `invoice_id` (FK `invoices`), `ledger_row_id` (FK `ledger_rows`), `allocated_cents`, `created_at` (Composite PK on `invoice_id, ledger_row_id`) | 1:1, N:1, and 1:N invoice reconciliation |
| `packages` | `id` (PK), `description`, `provider`, `tracking_id?`, `url?`, `status` (`ordered`\|`shipped`\|`in_transit`\|`out_for_delivery`\|`delivered`\|`cancelled`), `invoice_id?` (FK `invoices`), `user_id?` (FK `users`), `expected_delivery?`, `delivered_at?`, `notes?`, `created_at`, `updated_at` | Online-shopping delivery tracking |

---

## 10. REST API, SSE Stream & OpenAPI Contract (`/api/v1`)

All endpoints return JSON (except raw file download and SSE stream) with a consistent error envelope `{ "error": "...", "code": "...", "details"?: ... }`. DTOs in `caviar-protocol` derive `utoipa::ToSchema`, generating `/api/v1/openapi.json` (and checked into/verified against `web/src/api/schema.d.ts` in CI).

| Group | Endpoints | Auth Scope |
| :--- | :--- | :--- |
| **Health & Spec** | `GET /healthz` *(public)*, `GET /api/v1/openapi.json` | Public / Auth |
| **Auth** | `POST /api/v1/auth/login`, `POST /api/v1/auth/logout`, `GET /api/v1/auth/me` | Public / Session |
| **API Tokens** | `GET /api/v1/tokens`, `POST /api/v1/tokens`, `DELETE /api/v1/tokens/{id}` | Session only |
| **Config** | `GET /api/v1/config`, `PUT /api/v1/config` | Session only |
| **Proton Bridge** | `GET /api/v1/integrations/proton/status`, `POST .../auth`, `POST .../logout` | Session only |
| **Catalogs** | `GET /api/v1/nodes/catalog`, `GET /api/v1/events/catalog` | `read_only`+ |
| **Workflows** | `GET/POST /api/v1/workflows`, `GET/PUT/DELETE /api/v1/workflows/{id}`, `POST /api/v1/workflows/{id}/validate`, `POST /api/v1/workflows/{id}/run` *(JSON or multipart w/ files)* | `read_only` (GET), `trigger` (run), `full` (write) |
| **Events** | `POST /api/v1/events/emit` *(manually emit a custom event)* | `trigger`+ |
| **Jobs & History** | `GET /api/v1/jobs`, `GET /api/v1/jobs/{id}`, `GET /api/v1/jobs/{id}/workspace`, `GET /api/v1/jobs/{id}/workspace/{file}`, `POST /api/v1/jobs/{id}/resume` *(JSON or multipart)*, `POST /api/v1/jobs/{id}/retry` (`mode: "step" \| "latest"`), `POST /api/v1/jobs/{id}/cancel`, `POST /api/v1/jobs/{id}/dismiss`, `GET /api/v1/history`, `GET /api/v1/history/{id}` | `read_only` (GET), `full` (actions) |
| **Deduplication** | `GET /api/v1/dedup`, `DELETE /api/v1/dedup/{scope}/{key}` | `read_only` / `full` |
| **Live Stream (SSE)** | `GET /api/v1/stream` — pushes `job.updated`, `job.step`, `job.waiting_user`, `job.archived`, `domain.changed` | `read_only`+ |
| **Files** | `POST /api/v1/files`, `GET /api/v1/files/{id}`, `DELETE /api/v1/files/{id}` | `read_only` (GET), `full` (write) |
| **Finance** | Full CRUD under `/api/v1/finance/{users,categories,provider-mappings,accounts,credit-cards,budgets,invoices,ledger}`, plus `GET /api/v1/finance/summary` (budget progress, due invoices, monthly totals), `POST /api/v1/finance/invoices/{id}/pay`, `POST /api/v1/finance/invoices/reconcile`, `DELETE /api/v1/finance/reconciliations/{invoice_id}/{ledger_row_id}` | `read_only` (GET), `full` (write) |
| **Packages** | `GET/POST /api/v1/packages`, `GET/PUT/DELETE /api/v1/packages/{id}`, `POST /api/v1/packages/{id}/status` | `read_only` (GET), `full` (write) |

---

## 11. WebApp UI & UX Architecture (`web/`)

### 11.1 Stack & Conventions
- **Framework**: React 19 + TypeScript + Vite.
- **Workflow Canvas**: `@xyflow/react` (React Flow) in horizontal left-to-right orientation.
- **Data & Routing**: `@tanstack/react-query` (invalidated/updated live via SSE) + React Router.
- **Styling & Theming**: Tailwind CSS powered by semantic CSS custom properties (`--bg-canvas`, `--bg-surface`, `--bg-elevated`, `--border-subtle`, `--text-primary`, `--accent-blue`, etc.).
  - **Default Theme**: **Zed OneDark** (`#282c34` primary surface, `#21252b` chrome/sidebar, `#2c313c` elevated cards, `#61afef` accent blue, `#98c379` green, `#e5c07b` amber, `#e06c75` red, `#c678dd` purple, crisp 1px borders, monospace accents for IDs/paths/amounts).
  - **Theme Switcher**: Persisted in `localStorage`, shipping with Zed OneDark (default) and OneLight, with architecture to drop in additional palettes cleanly.

### 11.2 Viewport & Layout Strategy
- **Desktop & Ultra-Wide First**:
  - **Ultra-wide (2560×1440 / 3440×1440)**: Full 3-pane workspace on the Workflow Editor (Palette + Wide Horizontal Canvas + Rich Inspector/Trace Drawer) and side-by-side detail drawers on Finance/Jobs without modal clutter.
  - **Standard Desktop (1920×1080)**: Balanced 2–3 pane layout with collapsible panels.
  - **Minimum Target (768×700)**: Collapsible icon-only sidebar, overlay inspector drawers, horizontally scrollable dense tables—everything remains visible and functional.
- **Collapsible Lateral Navigation**:
  1. **Dashboard / Overview** (due invoices, active packages, running/failed jobs, budget gauges)
  2. **Action Needed** *(live SSE badge count for `WaitingUser` jobs)*
  3. **Workflows** (list + Visual Studio canvas)
  4. **Jobs & History** (Active/DLQ queue, workspace file viewer, archived run traces)
  5. **Finance** (sub-tabs: Overview & Budgets, Invoices & Consolidation, Ledger, Accounts & Cards, Categories & Provider Mappings, Users)
  6. **Packages** (active deliveries, quick status updates, linked invoices)
  7. **Settings** *(schema-driven tabs: General, Engine, OpenRouter, Telegram, Proton Bridge, API Tokens, Deduplication Keys)*

### 11.3 Visual Workflow Studio UX
- **Single-Line Branch Connections**: Each node shows one input handle on the left and labeled branch handles on the right (plus an optional `on_error` handle). Each branch connects with a single clean bezier edge to one downstream node.
- **Dynamic Inspector & Variable Picker**:
  - Selecting a node opens the right Inspector panel rendering typed controls from `GET /api/v1/nodes/catalog`.
  - Input fields include a **"Insert Variable"** popover automatically populated from upstream nodes' declared `NodeBranch.output` fields (`{{$field}}`, `{{prev_node.field}}`) and the workflow's subscribed event payload schema (`{{$input.field}}` from `GET /api/v1/events/catalog`).
  - `Switch` nodes render an interactive case list (add/reorder/remove cases with expression input + live handle preview on the canvas).
- **Live & Historical Execution Overlay**: Opening a running or completed job overlays node status badges (running spinner, green checkmark, amber pause, red error) and lets you click any node to inspect its resolved input, output `RRValue`, duration, and emitted events.

---

## 12. Docker, CI/CD & VPS Deployment

### 12.1 Multi-Stage `deploy/Dockerfile`
1. **Stage 1 (`web-builder`, `node:22-slim`)**: `npm ci && npm run build` → produces `web/dist/`.
2. **Stage 2 (`rust-planner` & `rust-builder`, `cargo-chef` + Rust stable)**: Caches workspace crates and builds `caviar-server` in release mode.
3. **Stage 3 (`runtime`, `debian:bookworm-slim`)**: Installs only `ca-certificates` and `poppler-utils` (`pdftotext`), creates non-root user `caviar:caviar`, copies `caviar-server` binary and `web/dist/`, exposes port `8080`, runs with `CAVIAR_DATA_FOLDER=/data`.

### 12.2 Docker Compose (`deploy/docker-compose.yml`)
- **`caviar`**: `ghcr.io/<owner>/caviar:latest`, mounts `./data:/data`, reads `CAVIAR_PASSWORD` from `.env`, attached to internal network + reverse proxy network.
- **`protonmail-bridge`**: `ghcr.io/<owner>/caviar-proton-bridge:latest` (from existing `crates/caviar-proton-sidecar`), attached **only** to the internal Docker network, memory-capped (`mem_limit`), persists vault in `bridge-data` volume.
- **VPS Resource Budget**: Designed to run comfortably alongside Proton Bridge within **1–2 GB RAM** (`engine.max_concurrent_jobs = 2`, SQLite WAL mode, zero Node.js runtime).

### 12.3 GitHub Actions CI/CD
- **`.github/workflows/ci.yml`** (on push & PR):
  - `cargo fmt --all --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - Verify OpenAPI schema matches committed/generated `web/src/api/schema.d.ts`
  - `cd web && npm ci && npm run lint && npm run typecheck && npm run build`
- **`.github/workflows/release.yml`** (on push to `main` or `v*` tags):
  - Builds & pushes `ghcr.io/<owner>/caviar` (`latest`, `sha-<short>`, semver tags) and triggers VPS pull/restart.
- **`.github/workflows/release-proton-bridge.yml`**: Unchanged and independent.

---

## 13. Phased Implementation Roadmap

| Milestone | Scope & Deliverables | Exit Criteria |
| :--- | :--- | :--- |
| **M0: Workspace Skeleton, Config & CI** | Scaffold `caviar-protocol`, `caviar-storage`, `caviar-core`, `caviar-nodes`, `caviar-server`, and `web/` (Vite + React + TS + Tailwind + Zed OneDark tokens); remove `crates/trials`; implement schema-driven `InMemConfig` (`RRValue` + `"**HIDDEN**"` redaction + atomic `0600` writes) and CI pipeline (`ci.yml`). | All Rust CI checks (`fmt`, `clippy -D warnings`, `test`) and `web/` build/lint/typecheck pass; server boots, loads/saves `config.json`, serves `/healthz` and React shell. |
| **M1: Storage, Auth & Core Workflow Engine** | SQLite WAL migrations (all tables); Argon2id single-password sessions + scoped Bearer tokens + Proton Bridge proxy; `WorkspaceManager`; `Node` trait, `RRValue` interpolation + `Switch` expression evaluator, DAG validator, workflow snapshotting, Tokio worker + cron + transactional event bus + loop guard + SSE hub. | Integration tests pass for multi-step DAGs, `Switch` dynamic branches, `EmitEvent` fan-out, `Deduplicate`, `WaitingRetry` backoff, `on_error` routing, `WaitingUser` pause/resume, `WaitingTime`, and simulated crash recovery. |
| **M2: Starter Nodes & Domain Services** | Implement all v1.0 domain services (Finance CRUD, `i64` cents, budgets, `invoice_ledger_links` consolidation, `stored_files`, Packages) and the complete Starter Node Catalog (`Flow`, `Human`, `IO & External`, `Finance`, `Packages`) + `/api/v1/*` routes + `utoipa` OpenAPI export & TS codegen. | End-to-end Rust tests run: (1) Proton sidecar mock → `Deduplicate` → `EmitEvent` → `ProtonMailDownload` → `PDFReader` → `OpenRouter` mock → `FinanceCreateInvoice` + `Backup` + `Telegram` mock; (2) Bank CSV upload → `CsvReader` → `FinanceCreateLedgerRow` → `FinanceConsolidateInvoice` → `FinanceBudgetStatus`. |
| **M3: React Studio & Operational Views** | Build Auth screen, collapsible sidebar + theme switcher (Zed OneDark / Light), `@xyflow/react` horizontal Workflow Studio (palette, single-line branch edges, dynamic Inspector, variable picker, validation overlay), Live Jobs/DLQ/History/Workspace viewer, Action Needed (`AwaitValidation`/`AwaitInput`/`FileUpload`), and tabbed Settings (Schema Config, API Tokens, Proton Bridge, Dedup). | Can design, validate, activate, manually trigger (with file upload), pause/resume, and debug multi-workflow pipelines entirely from the browser with live SSE updates. |
| **M4: Finance & Package UI** | Build Personal Finance UI (Overview & Budget progress, Invoices + Pay/Reconcile consolidation drawer + attached PDF viewer, Ledger with filters & exclusions, Accounts/Cards, Categories/Users) and Package Tracking UI (active/delivered list, status controls, invoice links). | Full manual + automated finance and package workflows operate end-to-end across desktop (1920×1080), ultra-wide, and 768×700 viewports. |
| **M5: Docker, Production Wipe & Launch** | Multi-stage `deploy/Dockerfile`, `deploy/docker-compose.yml`, `release.yml`, wipe old MVP volume data, deploy to VPS alongside `caviar-proton-sidecar`, configure Proton Bridge + real workflows (email invoice triage, bank CSV import, budget alerts, package tracking). | Automated deploy to VPS succeeds; live ProtonMail invoice and bank CSV workflows run end-to-end within VPS RAM budget. |
