# Caviar

Self-hosted personal assistant and durable workflow runner written in Rust (Tokio, Axum, Dioxus, SQLite), designed to run on a small VPS with Docker.

> See [project.md](project.md) for the full MVP project plan and roadmap.

## Workspace Crates

| Crate | Purpose |
| :--- | :--- |
| `crates/caviar-protocol` | Shared DTOs, UUID v7 `JobId`, and status enums (WASM & mobile-friendly) |
| `crates/caviar-core` | Layered configuration (`bakunin_config`), workflow traits, engine, and workspaces |
| `crates/caviar-storage` | SQLite (`sqlx`) persistence, migrations, and repositories |
| `crates/caviar-nodes` | Built-in triggers and workflow nodes |
| `crates/caviar-server` | Axum REST API (`/api/v1/*`), auth middleware, and runtime host |
| `crates/caviar-ui` | Dioxus Web WASM operational dashboard |
| `crates/caviar-proton-sidecar` | HTTP sidecar wrapping official `proton-bridge` (ephemeral dashboard auth + plain HTTP mail/attachment API) |

## Documentation

- [Dynamic Workflows & Templating](docs/workflows.md)
- [Personal Finance & Expense Tracking](docs/finance.md)
- [Local Development Setup](docs/setup.md)
- [Configuration Guide](docs/configuration.md)
- [VPS & Docker Deployment](docs/deployment.md)
- [Triggers & Nodes Reference](docs/nodes/README.md)

## Quickstart

```bash
# Run tests across the workspace
cargo test --workspace

# Start the server (defaults to 0.0.0.0:8080)
cargo run -p caviar-server

# Verify health endpoint
curl http://127.0.0.1:8080/api/v1/healthz
```

## License

MIT — see [LICENSE](LICENSE).
