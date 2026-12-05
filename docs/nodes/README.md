# Triggers & Nodes Reference

Caviar workflows follow a durable, file-backed pipeline model:

1. A **Trigger** activates (on a schedule or manual/remote call), allocates a UUID v7 workspace directory at `<data_dir>/workspace/<queue_id>/`, writes initial payload files atomically, and enqueues a job tagged with a `topic`.
2. Topics map **1-to-1** to a registered workflow.
3. Each **Node** reads from `<data_dir>/workspace/<queue_id>/`, writes outputs atomically (`.tmp` + `sync_all` + rename), and returns `Continue`, `Retry`, `FailPermanent`, or `Complete`.

## Built-in Triggers & Nodes (MVP)

| ID | Kind | Reference | Purpose |
| :--- | :--- | :--- | :--- |
| `protonmail_imap` | Trigger | [protonmail-imap.md](protonmail-imap.md) | Polls Proton Mail Bridge via IMAP, deduplicates emails, saves `email.json` + `*.pdf` attachments |
| `pdf_parser` | Node | [pdf-parser.md](pdf-parser.md) | Converts workspace `*.pdf` files into `<name>.pdf.json` using `pdftotext -layout` |
| `ev_invoice_extractor` | Node | [ev-invoice-extractor.md](ev-invoice-extractor.md) | Extracts EV charging total/metadata via regex and writes `message.json` |
| `telegram_sender` | Node | [telegram-sender.md](telegram-sender.md) | Sends `message.json` to Telegram with exponential backoff and `429` retry handling |
| `cleanup` | Node | [cleanup.md](cleanup.md) | Summarizes execution into `job_history`, deletes `queue_jobs` row, and removes the workspace directory |
