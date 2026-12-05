# Trigger: `protonmail_imap`

Polls Proton Mail for matching emails and enqueues `0..N` durable workflow jobs per run. Supports two transport modes:

1. **HTTP Sidecar Mode (Recommended for Docker / VPS)** — Set `sidecar_url` (e.g. `http://protonmail-bridge:8090`). Caviar talks plain internal HTTP to `caviar-proton-sidecar`, requires **zero** IMAP credentials in `.env`/`config.toml`, and lets you authenticate Proton Mail Bridge ephemerally right from the Caviar dashboard.
2. **Direct IMAP Mode (Local Dev / Desktop Bridge)** — Leave `sidecar_url = ""`. Caviar connects directly to a local Proton Mail Bridge (or standard IMAP server) via `async-imap` + `tokio-rustls`.

## Behavior

### HTTP Sidecar Mode (`sidecar_url` set)
1. Calls `POST {sidecar_url}/messages/search` to fetch lightweight JSON metadata (`uid`, `message_id`, headers, plain-text body, and attachment descriptors — no binary blobs).
2. Deduplicates each message against `processed_events` using `message_id` **before downloading any attachments**.
3. For each new matching email, allocates a UUID v7 workspace, downloads each attachment as raw binary via `GET {sidecar_url}/messages/{uid}/attachments/{index}?folder={folder}`, writes `email.json` + attachments atomically, and commits `queue_jobs` + `processed_events` in one SQLite transaction.
4. Persists `{ "uid_validity": ..., "last_uid": ... }` in `trigger_state`.

### Direct IMAP Mode (`sidecar_url` empty)
1. Connects via `starttls` (Bridge default), `tls`, or `plain`.
2. Runs `UID SEARCH` using `SINCE <now - lookback_hours>` plus optional `FROM` / `SUBJECT` clauses.
3. Parses RFC 822 messages via `mail-parser`, verifies sender/subject filters, deduplicates via `Message-ID` (falling back to `uid:<uid_validity>:<uid>`), writes `email.json` + sanitized `*.pdf` attachments atomically, and commits the job.

## Workspace Outputs

- `email.json`:
  ```json
  {
    "message_id": "ev-inv-123@billing.example",
    "uid": 102,
    "from": "billing@evcharge.example",
    "subject": "EV Charging Invoice",
    "date": "2026-12-05T19:00:00Z",
    "body_text": "Total Paid: 9.39 EUR",
    "attachments": ["charge_invoice.pdf"]
  }
  ```
- `<attachment>.pdf` (or other downloaded attachment files when present; filenames are sanitized and deduplicated).

## Configuration (`[triggers.protonmail_imap]`)

| Key | Default | Description |
| :--- | :--- | :--- |
| `enabled` | `false` | Enables periodic polling (`false` registers as manual-only) |
| `sidecar_url` | `""` | Base URL of `caviar-proton-sidecar` (e.g. `"http://protonmail-bridge:8090"`). Empty uses direct IMAP |
| `host` | `"protonmail-bridge"` | Direct IMAP hostname (ignored when `sidecar_url` is set) |
| `port` | `1143` | Direct IMAP port (ignored when `sidecar_url` is set) |
| `tls_mode` | `"starttls"` | `"starttls"`, `"tls"`, or `"plain"` (direct IMAP mode only) |
| `accept_invalid_certs` | `true` | Accepts local Bridge self-signed cert (direct IMAP mode only) |
| `folder` | `"INBOX"` | Mailbox folder to search |
| `poll_interval_secs` | `3600` | Polling interval in seconds (minimum `60`) |
| `lookback_hours` | `24` | Safety lookback window combined with `processed_events` deduplication |
| `sender_filter` | `""` | Optional case-insensitive substring filter on sender address |
| `subject_contains` | `""` | Optional case-insensitive substring filter on subject |
| `require_pdf` | `false` | When `true`, skips matching emails that have no PDF attachments |
| `topic` | `"ev_charging_invoice"` | Target workflow topic for emitted jobs |

### Secrets (Environment Variables)

- **Sidecar mode**: Optional `CAVIAR_SIDECAR_TOKEN` (sent as `X-Sidecar-Token` header). No Proton Mail or IMAP credentials are stored in Caviar.
- **Direct IMAP mode**: `CAVIAR_IMAP_USERNAME` and `CAVIAR_IMAP_PASSWORD` (Bridge-generated password).

## Failure & Retry Semantics

- Transport, auth, or sidecar HTTP errors return `TriggerError::Execution` and record `last_status = "error"` + `last_error` in `trigger_state` so they surface in the **Triggers** tab.
- Uncommitted workspace drafts are deleted automatically on drop if database insertion fails or an event is deduplicated.
