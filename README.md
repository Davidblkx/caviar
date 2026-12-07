# Caviar

Self-hosted personal assistant and durable workflow runner written in Rust (Tokio, Axum, Dioxus, SQLite), designed to run on a small VPS with Docker.

> See [project.md](project.md) for the full MVP project plan and roadmap.

## Workspace Crates

| Crate | Purpose |
| :--- | :--- |
| `crates/caviar-proton-sidecar` | HTTP sidecar wrapping official `proton-bridge` (ephemeral dashboard auth + plain HTTP mail/attachment API) |

## License

MIT — see [LICENSE](LICENSE).
