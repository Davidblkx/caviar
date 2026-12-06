# Triggers & Nodes Reference

Caviar workflows are stored in SQLite (`workflows` table) and follow a durable, file-backed pipeline model (see [Dynamic Workflows](../workflows.md)):

1. Each workflow owns a **Trigger** (`trigger_type`, optional `schedule_secs`, and JSON `config`). When triggered, Caviar allocates a UUID v7 workspace directory at `<data_dir>/workspace/<job_id>/`, writes `trigger.json` (plus any downloaded attachments) atomically, and enqueues the job.
2. Each ordered **Step** resolves `{{ ... }}` templates from `trigger.json` and prior `steps/<step_id>.json` files, runs a stateless **Node** handler, writes `steps/<step_id>.json` atomically (`.tmp` + `sync_all` + rename), and returns `Continue` / `ContinueWithOutput`, `Retry`, `FailPermanent`, or `Complete`.

## Built-in Triggers & Nodes

| ID | Kind | Reference | Purpose |
| :--- | :--- | :--- | :--- |
| `protonmail_imap` | Trigger | [protonmail-imap.md](protonmail-imap.md) | Polls Proton Mail Bridge (HTTP sidecar or IMAP), deduplicates emails, saves `trigger.json` + `*.pdf` attachments |
| `pdf_parser` | Node | [pdf-parser.md](pdf-parser.md) | Converts workspace `*.pdf` files via `pdftotext -layout` and outputs `{ files, full_text, page_count }` |
| `regex_extractor` | Node | [regex-extractor.md](regex-extractor.md) | Extracts named fields from templated text via regexes into `steps/<step_id>.json` |
| `ev_invoice_extractor` | Node (legacy) | [ev-invoice-extractor.md](ev-invoice-extractor.md) | Legacy EV charging extractor (superseded by generic `regex_extractor` in DB workflows) |
| `telegram_sender` | Node | [telegram-sender.md](telegram-sender.md) | Sends templated messages to Telegram with exponential backoff and `429` retry handling |
| `cleanup` | Node | [cleanup.md](cleanup.md) | Summarizes execution into `job_history`, deletes `queue_jobs` row, and removes the workspace directory |
