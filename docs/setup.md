# Local Development Setup

## Prerequisites

- **Rust** (stable toolchain, Edition 2024) with `rustfmt` and `clippy`
- **WASM target** for building the Dioxus frontend:
  ```bash
  rustup target add wasm32-unknown-unknown
  ```
- **Dioxus CLI (`dx` 0.7.x)** (optional for serving/bundling the web UI locally):
  ```bash
  cargo install dioxus-cli --version 0.7.10
  ```
- **`poppler-utils`** (required starting in Milestone 2 for `pdftotext` PDF extraction):
  ```bash
  # Debian/Ubuntu
  sudo apt-get install poppler-utils
  ```

## Running Locally

### Server

```bash
# Optionally point to a local config file (defaults are used if omitted)
cp deploy/config.example.toml config.toml
CAVIAR_CONFIG=./config.toml cargo run -p caviar-server
```

Check the health endpoint:

```bash
curl http://127.0.0.1:8080/api/v1/healthz
```

### Web UI (`caviar-ui`)

Build the static WASM bundle so `caviar-server` can serve the dashboard directly:

```bash
dx bundle --package caviar-ui --platform web
```

This writes static assets to `target/dx/caviar-ui/debug/web/public` (or `target/dx/caviar-ui/release/web/public` with `--release`). Point `caviar-server` at that directory for local HTTP testing:

```bash
CAVIAR_PASSWORD=dev \
CAVIAR_SERVER__COOKIE_SECURE=false \
CAVIAR_SERVER__UI_DIR=./target/dx/caviar-ui/debug/web/public \
cargo run -p caviar-server
```

Then open `http://127.0.0.1:8080`.

To verify the WASM build directly with Cargo:

```bash
cargo check -p caviar-ui --target wasm32-unknown-unknown
```

## Validation Commands

Run the same checks enforced by GitHub Actions PR CI:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p caviar-ui --target wasm32-unknown-unknown
```
