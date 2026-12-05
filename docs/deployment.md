# VPS Deployment Guide

This guide covers deploying **Caviar** with a **Proton Mail Bridge** Docker sidecar and automatic HTTPS (via Caddy or your existing reverse proxy) on a small Linux VPS.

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

## 2. Initialize Proton Mail Bridge (One-Time Interactive Setup)

Proton Mail Bridge stores encrypted credentials in the persistent `bridge_data` Docker volume. Run the interactive initialization once:

```bash
docker compose run --rm protonmail-bridge init
```

Inside the interactive Bridge CLI:
1. Run `login` and enter your Proton Mail credentials + 2FA code.
2. Run `info` to display your generated **IMAP username** and **Bridge IMAP password** (do **not** use your main Proton password in Caviar).
3. Run `exit` to finish initialization.

## 3. Configure `config.toml` and `.env`

### `config.toml`
Edit `/opt/caviar/config.toml`:
- Keep `[server] cookie_secure = true` when serving behind HTTPS.
- Under `[triggers.protonmail_imap]`:
  - `enabled = true` (enables hourly polling)
  - `host = "protonmail-bridge"`
  - `port = 1143`
  - `tls_mode = "starttls"`
  - `accept_invalid_certs = true` (Bridge uses a local self-signed certificate on the private Docker network)
  - Set `sender_filter` and `subject_contains` for your EV charging provider.
  - Set `require_pdf = false` if your provider puts session totals in the email body (or `true` for PDF-only workflows).
- Tune `[nodes.ev_invoice_extractor]` regexes if needed.

### `.env`
Fill in `/opt/caviar/.env` (`chmod 600 .env`):

```bash
CAVIAR_DOMAIN=caviar.example.com
CAVIAR_PASSWORD=a-strong-random-password
CAVIAR_IMAP_USERNAME=you@proton.me
CAVIAR_IMAP_PASSWORD=your-bridge-generated-password
CAVIAR_TELEGRAM_BOT_TOKEN=123456789:ABC...
CAVIAR_TELEGRAM_CHAT_ID=123456789
```

> **Tip**: To find your `CAVIAR_TELEGRAM_CHAT_ID`, send `/start` to your bot in Telegram, then call `curl -s "https://api.telegram.org/bot<TOKEN>/getUpdates"` and copy `chat.id`.

## 4. Start the Stack

### Option A: With built-in Caddy HTTPS reverse proxy

```bash
docker compose --profile caddy up -d
```

### Option B: Behind an existing reverse proxy / Cloudflare Tunnel / Tailscale

```bash
docker compose up -d
```

Caviar binds only to `127.0.0.1:8080` on the host so you can proxy it securely from Nginx, Traefik, Cloudflare Tunnel, or Tailscale Serve without exposing plaintext HTTP publicly.

Verify health and logs:

```bash
curl -s http://127.0.0.1:8080/api/v1/healthz
docker compose logs -f caviar
```

## 5. Automated Updates (CI/CD -> GHCR -> VPS)

Every push to `main` (or `v*` tag) triggers [.github/workflows/release.yml](../.github/workflows/release.yml) to build and publish `ghcr.io/davidblkx/caviar`.

### Option A (Recommended): GitHub Actions SSH Auto-Deploy

In your GitHub repository **Settings -> Secrets and variables -> Actions**:
1. Add **Repository Variable**:
   - `VPS_DEPLOY_ENABLED` = `true`
   - `VPS_DEPLOY_DIR` = `/opt/caviar` (optional, defaults to `/opt/caviar`)
2. Add **Repository Secrets**:
   - `VPS_HOST` (VPS IP or hostname)
   - `VPS_USER` (deploy user with Docker permissions)
   - `VPS_SSH_KEY` (dedicated ED25519 private key authorized on the VPS)
   - `VPS_PORT` (optional, defaults to `22`)

After each successful GHCR image publish, the workflow SSHes into your VPS and runs `docker compose pull caviar && docker compose up -d --no-deps caviar`.

### Option B: Watchtower (No SSH Key in GitHub)

If you prefer pull-based updates on the VPS, run Watchtower watching only the `caviar` container with `--label-enable` and add label `com.centurylinklabs.watchtower.enable=true` to the `caviar` service.

## 6. Operational Notes & Troubleshooting

- **Updating your login password**: Edit `CAVIAR_PASSWORD` in `.env` and run `docker compose up -d caviar`. Caviar hashes the password in memory with Argon2id on startup.
- **Bridge session expiration**: If Proton Mail ever invalidates the Bridge session, `protonmail_imap` surfaces the IMAP auth error in the **Triggers** tab. Re-run `docker compose run --rm protonmail-bridge init` to re-authenticate.
- **Inspecting failed extractions**: Jobs that fail permanently move to `dead_letter` with their workspace intact. Open the **Queue** tab, click **Files** to inspect `email.json` or `*.pdf.json`, update your regex in `config.toml`, restart Caviar, and click **Retry**.
- **Backups**: Back up the `caviar_data` Docker volume (`/data/caviar.db`) and your `/opt/caviar/config.toml`.
