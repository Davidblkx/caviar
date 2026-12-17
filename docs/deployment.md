# Deploying Caviar v1.0 on a VPS

Caviar v1.0 ships as a single lean Docker image (`ghcr.io/davidblkx/caviar:latest`) containing the Axum Rust server, the compiled React SPA bundle, and `poppler-utils` (`pdftotext`)—with no JavaScript runtime in production. It runs alongside the independent `caviar-proton-sidecar` image (`ghcr.io/davidblkx/caviar/protonmail-bridge:latest`) on a low-RAM Linux VPS (1–2 GB RAM + 1 GB swap recommended).

---

## 1. Prerequisites

- Linux VPS with Docker Engine + Docker Compose v2 plugin (`docker compose version`)
- Domain name pointing to your VPS (for HTTPS via Caddy, Traefik, or Nginx)
- Optional: swap enabled if your VPS has 1 GB RAM (Proton Mail Bridge uses ~150–300 MB RAM)

---

## 2. Clean-Wipe Migration from MVP v0.x → v1.0

Caviar v1.0 is a ground-up rewrite with **no backward compatibility** with MVP v0.x (`caviar.db` or `config.toml`). Before deploying v1.0 on an existing VPS:

```bash
cd /opt/caviar

# 1. Stop old v0.x containers
docker compose down

# 2. Wipe old Caviar data (SQLite DB, workspaces, old config.toml).
#    Keep the `bridge_data` volume if you want to retain your existing Proton Bridge login!
rm -rf ./data ./config.toml
docker volume rm caviar_caviar_data 2>/dev/null || true

# 3. Create the new host data directory owned by the non-root `caviar` user (uid:gid 10001)
mkdir -p ./data
sudo chown -R 10001:10001 ./data
chmod 700 ./data
```

> [!WARNING]
> Only delete `bridge_data` (`docker volume rm caviar_bridge_data`) if you intentionally want to sign into Proton Mail Bridge again from scratch.

---

## 3. Configure `.env` & Compose Files

Copy [`deploy/docker-compose.yml`](../deploy/docker-compose.yml) to `/opt/caviar/docker-compose.yml`, then create `/opt/caviar/.env` with `chmod 600`:

```bash
cat <<'EOF' > /opt/caviar/.env
# Single login password for Caviar (hashed once in memory with Argon2id on boot).
# To change the password later, edit this variable and restart the `caviar` container.
CAVIAR_PASSWORD=replace-with-a-strong-passphrase

# Shared internal secret between Caviar and caviar-proton-sidecar (leave empty only if disabled).
# Generate one with: openssl rand -hex 32
CAVIAR_SIDECAR_TOKEN=replace-with-random-hex-token

# Set to true when serving over HTTPS (default). Only set false for plain-HTTP local testing.
CAVIAR_SECURE_COOKIES=true

# Optional: only needed if using the built-in Caddy profile
CAVIAR_DOMAIN=caviar.example.com
EOF

chmod 600 /opt/caviar/.env
```

All other settings (timezone, currency, concurrency, OpenRouter API key, Telegram bot token, Proton sidecar URL & token) are stored in `/data/config.json` (mode `0600`) and managed directly from Caviar's tabbed **Settings** screen—no container restart required when editing them.

### Optional HTTPS Reverse Proxy (Caddy)

If you use the optional `caddy` profile in `docker-compose.yml`, create `/opt/caviar/Caddyfile`:

```caddyfile
{$CAVIAR_DOMAIN} {
    encode zstd gzip
    reverse_proxy caviar:8080 {
        # Flush Server-Sent Events (/api/v1/stream) immediately
        flush_interval -1
    }
}
```

> [!TIP]
> If you use Nginx or Traefik instead of Caddy, make sure buffering is disabled for `/api/v1/stream` (e.g., `proxy_buffering off;` and `proxy_read_timeout 3600s;` in Nginx) so live SSE updates stream without delay.

---

## 4. Start the Stack

```bash
cd /opt/caviar

# Pull images from GHCR
docker compose pull

# Start Caviar + Proton Bridge (add `--profile caddy` if using the built-in Caddy service)
docker compose up -d
# Or with Caddy:
# docker compose --profile caddy up -d

# Verify both containers are healthy
docker compose ps
curl -fsS http://127.0.0.1:8080/healthz
```

Expected health response:
```json
{"status":"ok","version":"1.0.0"}
```

---

## 5. First-Time Setup in the WebApp

1. Open your Caviar URL in a desktop browser and sign in with `CAVIAR_PASSWORD`.
2. Go to **Settings**:
   - **General**: Set your `Default currency` (e.g., `EUR`), `Timezone` (e.g., `Europe/Lisbon`), and `Base URL` (e.g., `https://caviar.example.com`).
   - **Engine**: Keep `Max concurrent jobs` at `2` on a 1–2 GB RAM VPS and `Workspace retention` at `delete_on_success` (switch temporarily to `keep_24h` when debugging a workflow).
   - **Proton Bridge**:
     - Confirm `Sidecar URL` is `http://protonmail-bridge:8090`.
     - Paste your `CAVIAR_SIDECAR_TOKEN` into `Sidecar token` and click **Save Changes**.
     - Sign into your Proton account in the ephemeral **Proton Bridge** panel (credentials are forwarded in memory to the sidecar and never saved in Caviar).
   - **OpenRouter**: Paste your OpenRouter API key and choose your default model.
   - **Telegram**: Paste your BotFather bot token and default chat ID.
3. Go to **Finance** and create your initial Household Users (optional), Categories, Provider → Category Mappings, Bank Accounts, Credit Cards, and Budgets.
4. Go to **Workflows** and set up your starter automations (see [`docs/workflows/README.md`](workflows/README.md)).

---

## 6. Automated Updates (GitHub Actions)

`.github/workflows/release.yml` builds and publishes `ghcr.io/<owner>/caviar:latest` on every push to `main` (and semver tags `v*`), skipping changes isolated to `crates/caviar-proton-sidecar/**` (which has its own `release-proton-bridge.yml`).

To enable automatic SSH deploys on push to `main`, configure these repository settings in GitHub:

- **Repository Variable**:
  - `VPS_DEPLOY_ENABLED` = `true`
  - `VPS_DEPLOY_DIR` = `/opt/caviar` *(optional; defaults to `/opt/caviar`)*
- **Repository Secrets**:
  - `VPS_HOST` — VPS hostname or IP
  - `VPS_USER` — SSH deploy user (member of the `docker` group)
  - `VPS_SSH_KEY` — Scoped private SSH key
  - `VPS_PORT` — SSH port *(optional; defaults to `22`)*

---

## 7. Backups & Security Notes

- **What to back up**: `/opt/caviar/data/` contains `caviar.db` (SQLite), `config.json` (contains OpenRouter/Telegram/sidecar secrets in plaintext, mode `0600`), and `files/` (archived invoice PDFs).
- **Safe SQLite backup**: Prefer `sqlite3 /opt/caviar/data/caviar.db ".backup '/backups/caviar.db'"` over raw `cp` while the container is running so WAL frames are included cleanly.
- **Treat backups as sensitive**: Encrypt off-host backups (e.g., Restic / Borg) since `config.json` stores API keys and `files/` contains personal invoices.
- **Companion apps & webhooks**: Generate scoped Bearer tokens in **Settings → API Tokens** (`read_only` for mobile readers, `trigger` for external webhooks/shortcuts).
