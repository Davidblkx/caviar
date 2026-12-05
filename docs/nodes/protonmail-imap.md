# Trigger: `protonmail_imap`

Polls an IMAP mailbox (designed for a local **Proton Mail Bridge** Docker sidecar) for matching emails with PDF attachments and enqueues `0..N` durable workflow jobs per run.

## Behavior

1. Connects to the configured IMAP server using `starttls` (default for Proton Mail Bridge), `tls`, or `plain`.
2. Runs `UID SEARCH` using a rolling lookback window (`SINCE <now - lookback_hours>`) plus optional `FROM` and `SUBJECT` clauses.
3. Parses each RFC 822 message with `mail-parser`, re-checks sender/subject filters client-side, and deduplicates against `processed_events` using the email's `Message-ID` (falling back to `uid:<uid_validity>:<uid>`).
4. When `require_pdf = true`, skips emails without any PDF attachments (`application/pdf` or `.pdf` filename). When `false` (default), enqueues matching emails with `email.json` plus any PDF attachments present.
5. For each new matching email, allocates a UUID v7 workspace, writes `email.json` and sanitized `*.pdf` files atomically, and commits the `queue_jobs` + `processed_events` rows in one SQLite transaction.
6. Persists `{ "uid_validity": ..., "last_uid": ... }` in `trigger_state`.

## Workspace Outputs

- `email.json`:
  ```json
  {
    "message_id": "ev-inv-123@billing.example",
    "uid": 102,
    "from": "billing@evcharge.example",
    "subject": "EV Charging Invoice",
    "date": "2026-12-05T19:00:00Z",
    "body_text": "Your EV charging invoice is attached.",
    "attachments": ["charge_invoice.pdf"]
  }
  ```
- `<attachment>.pdf`: One file per PDF attachment (filenames are sanitized to safe basenames and deduplicated).

## Configuration (`[triggers.protonmail_imap]`)

| Key | Default | Description |
| :--- | :--- | :--- |
| `enabled` | `false` | Enables periodic polling (`false` registers as manual-only) |
| `host` | `"protonmail-bridge"` | IMAP hostname |
| `port` | `1143` | IMAP port |
| `tls_mode` | `"starttls"` | `"starttls"`, `"tls"`, or `"plain"` |
| `accept_invalid_certs` | `true` | Allows local Bridge self-signed TLS certs; set `false` for public IMAP servers |
| `folder` | `"INBOX"` | Mailbox folder to search |
| `poll_interval_secs` | `3600` | Polling interval in seconds (minimum `60`) |
| `lookback_hours` | `24` | Safety lookback window combined with `processed_events` deduplication |
| `sender_filter` | `""` | Optional case-insensitive substring filter on sender address |
| `subject_contains` | `""` | Optional case-insensitive substring filter on subject |
| `require_pdf` | `false` | When `true`, skips matching emails that have no PDF attachments |
| `topic` | `"ev_charging_invoice"` | Target workflow topic for emitted jobs |

### Secrets (Environment Variables)

- `CAVIAR_IMAP_USERNAME`: Bridge-generated IMAP username
- `CAVIAR_IMAP_PASSWORD`: Bridge-generated IMAP password (not your main Proton account password)

## Failure & Retry Semantics

- Connection, TLS, or IMAP auth errors return `TriggerError::Execution` and record `last_status = "error"` + `last_error` in `trigger_state` so they surface on the operational dashboard.
- Uncommitted workspace drafts are deleted automatically on drop if database insertion fails or an event is deduplicated.
