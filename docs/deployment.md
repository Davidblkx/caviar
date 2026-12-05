# VPS Deployment Guide

This guide covers deploying **Caviar** alongside our own auditable **Proton Mail Bridge HTTP Sidecar** (`ghcr.io/davidblkx/caviar/protonmail-bridge`) and automatic HTTPS (via Caddy or your existing reverse proxy) on a small Linux VPS.

## Prerequisites

- **VPS sizing**: At least **1 GB RAM (+ 1 GB swap)** (Proton Mail Bridge uses ~150–250 MB RAM; Caviar uses <50 MB).
- **Docker** + **Docker Compose v2** installed on the VPS.
- A paid **Proton Mail** account (required by Proton Mail Bridge).
- A **Telegram Bot** created via `@BotFather` and your target `chat_id`.
- A domain pointing to your VPS (if using Caddy for automatic Let's Encrypt HTTPS).

## 1. Prepare Deployment Directory

On your VPS (e.g. `/opt/caviar`):

```bash
sudo mkdir -p /opt/caviar && sudo chown "$USER:$USER" /opt/caviar
cd /opt/caviar
```

Copy these files from the repository's `deploy/` folder into `/opt/caviar`:
- `docker-compose.yml`
- `Caddyfile` (if using the built-in Caddy profile)
- `config.example.toml` -> rename to `config.toml`
- `.env.example` -> rename to `.env` (`chmod 600 .env`)

## 2. Configure `config.toml` and `.env`

### `config.toml`
Edit `/opt/caviar/config.toml`:
- Keep `[server] cookie_secure = true` when serving behind HTTPS.
- Under `[triggers.protonmail_imap]`:
  - `enabled = true` (enables hourly polling)
  - `sender_filter` and `subject_contains` for your EV charging provider.
  - `require_pdf = false` if your provider puts session totals in the email body (or `true` for PDF-only workflows).
  - *(Note: `docker-compose.yml` sets `CAVIAR_TRIGGERS__PROTONMAIL_IMAP__SIDECAR_URL=http://protonmail-bridge:8090` automatically, so no IMAP host/port/credentials are needed in Caviar.)*
- Tune `[nodes.ev_invoice_extractor]` regexes if needed.

### `.env`
Fill in `/opt/caviar/.env` (`chmod 600 .env`):

```bash
CAVIAR_DOMAIN=caviar.example.com
CAVIAR_PASSWORD=a-strong-random-password
CAVIAR_SIDECAR_TOKEN=a-random-internal-shared-token
CAVIAR_TELEGRAM_BOT_TOKEN=123456789:ABC...
CAVIAR_TELEGRAM_CHAT_ID=123456789
```

Notice there are **no Proton Mail or IMAP credentials** stored in `.env` or `config.toml`.

> **Tip**: To find your `CAVIAR_TELEGRAM_CHAT_ID`, send `/start` to your bot in Telegram, then call `curl -s "https://api.telegram.org/bot<TOKEN>/getUpdates"` and copy `chat.id`.

## 3. Start the Stack

### Option A: With built-in Caddy HTTPS reverse proxy

```bash
docker compose --profile caddy up -d
```

### Option B: Behind an existing reverse proxy / Cloudflare Tunnel / Tailscale

```bash
docker compose up -d
```

Caviar binds only to `127.0.0.1:8080` on the host, and `protonmail-bridge` exposes **no host ports at all**—it is reachable only by `caviar` over the private `caviar_internal` Docker network.

Verify health and logs:

```bash
curl -s http://127.0.0.1:8080/api/v1/healthz
docker compose logs -f caviar protonmail-bridge
```

## 4. Authenticate Proton Mail Bridge from the Dashboard (No SSH Required)

1. Open your Caviar dashboard in a browser and sign in with `CAVIAR_PASSWORD`.
2. Navigate to the **Triggers** tab.
3. In the **Proton Mail Bridge** card, click **Test Connection**—on first boot it will show `not authenticated` and display an inline login form.
4. Enter your Proton email, password, and 2FA code (plus mailbox password if using two-password mode), then click **Authenticate Bridge**.
   - Credentials are forwarded directly to your co-located `caviar-proton-sidecar` in memory to complete the `proton-bridge` login handshake and are **never stored by Caviar**.
   - Proton Bridge persists its own encrypted session inside the `bridge_data` volume so it survives container restarts without re-entering 2FA.
5. Click **Run Now** on `protonmail_imap` to verify end-to-end pickup immediately.

## 5. Automated Independent Docker Releases (GHCR -> VPS)

The repository publishes two independent images using path-filtered GitHub Actions workflows:

- **`ghcr.io/davidblkx/caviar`** ([.github/workflows/release.yml](../.github/workflows/release.yml)): Rebuilds only when main Caviar crates or `deploy/Dockerfile` change (or on `v*` tags / manual dispatch).
- **`ghcr.io/davidblkx/caviar/protonmail-bridge`** ([.github/workflows/release-proton-bridge.yml](../.github/workflows/release-proton-bridge.yml)): Compiles directly from Proton's official `github.com/ProtonMail/proton-bridge` repository at a pinned release tag plus `crates/caviar-proton-sidecar`. Rebuilds **only** when `crates/caviar-proton-sidecar/**` or `deploy/protonmail-bridge/**` change (or on `proton-bridge-v*` tags / manual dispatch)—everyday Caviar releases do not trigger new Bridge images.

### Automated VPS Updates (GitHub Actions SSH Deploy)

In your GitHub repository **Settings -> Secrets and variables -> Actions**:
1. Add **Repository Variables**:
   - `VPS_DEPLOY_ENABLED` = `true`
   - `VPS_DEPLOY_DIR` = `/opt/caviar` (optional, defaults to `/opt/caviar`)
2. Add **Repository Secrets**:
   - `VPS_HOST` (VPS IP or hostname)
   - `VPS_USER` (deploy user with Docker permissions)
   - `VPS_SSH_KEY` (dedicated ED25519 private key authorized on the VPS)
   - `VPS_PORT` (optional, defaults to `22`)

*(Alternative: run Watchtower with `--label-enable` watching only the `caviar` container if you prefer pull-based updates without storing an SSH key in GitHub Secrets.)*

## 6. Operational Notes & Troubleshooting

- **Updating your dashboard password**: Edit `CAVIAR_PASSWORD` in `.env` and run `docker compose up -d caviar`. Caviar hashes the password in memory with Argon2id on startup.
- **Bridge session expiration**: If Proton Mail ever expires the Bridge session, open **Triggers -> Proton Mail Bridge**, click **Test Connection** (or **Disconnect**), and re-authenticate right from the browser.
- **Inspecting failed extractions**: Jobs that fail permanently move to `dead_letter` with their workspace intact. Open **Queue -> Files** to inspect `email.json` or `*.pdf.json`, adjust your regex in `config.toml`, restart Caviar, and click **Retry**.
- **Backups**: Back up the `caviar_data` Docker volume (`/data/caviar.db`) and `/opt/caviar/config.toml`.
