# Caviar v1.0 — Implementation Work Tracker

Master plan & task checklist for implementing [project_v1.md](../project_v1.md).
Tasks are designed to be executed **in order**, one file at a time, by an implementation agent.

---

## Global Rules for Implementing Agents

Read [AGENTS.md](../AGENTS.md) and [project_v1.md](../project_v1.md) before starting any task. Follow these rules on **every** task without exception:

1. **Do NOT touch `crates/caviar-proton-sidecar`** or `.github/workflows/release-proton-bridge.yml` (unless explicitly instructed, which no v1.0 task requires).
2. **Rust Edition 2024 + `unsafe_code = "forbid"`**:
   - Never write `unsafe` blocks.
   - Never call `std::env::set_var` or `std::env::remove_var` in tests or runtime code. Always pass env pairs / structs explicitly (e.g., `AppEnv::from_pairs(...)`).
3. **Keep dependencies honest**: Only add a dependency to `Cargo.toml` / `[workspace.dependencies]` in the task that actually uses it. Unused dependency warnings fail CI under `-D warnings`.
4. **Money is always `i64` minor units (`amount_cents >= 0`)**: Never use `f64` for financial amounts.
5. **All API endpoints live under `/api/v1/*`** using DTOs in `caviar-protocol` annotated with `utoipa::ToSchema` (except `GET /healthz`).
6. **Security**: Never commit `.env`, `config.json`, SQLite DBs, real tokens, or real personal invoices/PDFs. Use anonymized synthetic fixtures for tests.
7. **Verification before checking off a task**:
   - Run every command listed in the task's **Verification** section (at minimum for Rust tasks: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; for Web tasks: `cd web && npm run lint && npm run typecheck && npm run build`).
   - Only mark a task `[x]` in this `work/index.md` after **all** checks pass with zero warnings or failures.

---

## Milestone Progress Checklist

### M0 — Workspace Skeleton, Config & CI
- [ ] [M0.1 — Rust Workspace Skeleton & Crate Boundaries](m0/01-rust-workspace-skeleton.md)
- [ ] [M0.2 — Schema-Driven InMemConfig (`RRValue`) & AppEnv](m0/02-inmem-config.md)
- [ ] [M0.3 — React + TypeScript Frontend Skeleton & Zed OneDark Theme](m0/03-web-skeleton-and-theme.md)
- [ ] [M0.4 — Axum Server Bootstrap, Static SPA Serving & CI Workflow](m0/04-server-bootstrap-and-ci.md)

### M1 — Storage, Auth & Core Workflow Engine
- [ ] [M1.1 — SQLite WAL Pool & Complete v1.0 Schema Migrations](m1/01-sqlite-migrations-and-pool.md)
- [ ] [M1.2 — Auth (Argon2id Sessions, Scoped API Tokens), Config API & Proton Proxy](m1/02-auth-sessions-tokens-proton-proxy.md)
- [ ] [M1.3 — Safe WorkspaceManager & Stored Files Service](m1/03-workspace-and-stored-files.md)
- [ ] [M1.4 — Node Trait, Registry, `RRValue` Interpolation & Expression Engine](m1/04-node-traits-interpolation-expressions.md)
- [ ] [M1.5 — DAG Workflow Validator, Repository & Node/Event Catalogs](m1/05-dag-validator-and-workflow-repo.md)
- [ ] [M1.6 — Durable Job Runner, Cron Scheduler, Transactional Event Bus & SSE Hub](m1/06-job-engine-scheduler-eventbus-sse.md)

### M2 — Domain Services, Starter Nodes & Complete REST/OpenAPI
- [ ] [M2.1 — Personal Finance Domain, Provider Auto-Mapping, Consolidation & API](m2/01-finance-domain-and-api.md)
- [ ] [M2.2 — Package Tracking Domain, Events & API](m2/02-packages-domain-and-api.md)
- [ ] [M2.3 — Built-in Flow & Human-in-the-Loop Nodes](m2/03-flow-and-human-nodes.md)
- [ ] [M2.4 — Built-in IO & External Integration Nodes](m2/04-io-external-nodes.md)
- [ ] [M2.5 — Built-in Finance & Package Nodes + End-to-End Pipeline Tests](m2/05-finance-and-package-nodes.md)
- [ ] [M2.6 — Workflows/Jobs/History/Dedup REST Routes & OpenAPI → TS Codegen](m2/06-workflows-jobs-api-and-openapi-codegen.md)

### M3 — React Studio & Operational Views
- [ ] [M3.1 — Typed API Client, Auth Guard, SSE Live Updates & Dashboard](m3/01-web-api-auth-sse-dashboard.md)
- [ ] [M3.2 — Horizontal Visual Workflow Studio (`@xyflow/react`)](m3/02-workflow-studio-canvas.md)
- [ ] [M3.3 — Action Needed Queue, Jobs/DLQ, Workspace Inspector & Run Trace](m3/03-jobs-history-action-needed.md)
- [ ] [M3.4 — Tabbed Settings (Schema Config, Proton Bridge, API Tokens, Dedup)](m3/04-settings-tabs.md)

### M4 — Personal Finance & Package Tracking UI
- [ ] [M4.1 — Finance Overview, Budgets, Accounts, Cards, Categories & Mappings UI](m4/01-finance-overview-budgets-accounts.md)
- [ ] [M4.2 — Invoices, Consolidation Drawer, File Preview & Ledger UI](m4/02-finance-invoices-consolidation-ledger.md)
- [ ] [M4.3 — Package Tracking UI & Multi-Viewport / Theme Polish](m4/03-packages-ui-and-responsive-polish.md)

### M5 — Docker, CI/CD & Production Launch
- [ ] [M5.1 — Multi-Stage Dockerfile, Docker Compose, Release CI & Deployment Docs](m5/01-docker-compose-and-release-ci.md)

---

## Dependency Overview

```text
M0.1 ──► M0.2 ──► M0.4 ──► M1.1 ──► M1.2 ──► M1.3 ──► M1.4 ──► M1.5 ──► M1.6
  │                 ▲                                                     │
  └──► M0.3 ────────┘                                                     ▼
                                                  ┌── M2.1 ──┐         (Engine Ready)
                                                  ├── M2.2 ──┤            │
                                                  ├── M2.3 ──┼──► M2.5 ──► M2.6
                                                  └── M2.4 ──┘            │
                                                                          ▼
                                                  M3.1 ──► M3.2 ──► M3.3 ──► M3.4
                                                    │
                                                    ▼
                                                  M4.1 ──► M4.2 ──► M4.3 ──► M5.1
```
