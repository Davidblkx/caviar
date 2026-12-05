# Triggers & Nodes Reference

Caviar workflows follow a durable, file-backed pipeline model:

1. A **Trigger** activates (on a schedule or remote event), allocates a UUID v7 workspace directory at `<data_dir>/workspace/<queue_id>/`, writes initial payload files, and enqueues a job tagged with a `topic`.
2. Topics map **1-to-1** to a registered workflow.
3. Each **Node** reads from `<data_dir>/workspace/<queue_id>/`, writes outputs atomically (`.tmp` + rename), and returns one of `Continue`, `Retry`, `FailPermanent`, or `Complete`.

## Built-in Triggers & Nodes (MVP)

Detailed per-node documentation pages will be added alongside their implementations in Milestone 2:

| ID | Kind | Purpose |
| :--- | :--- | :--- |
| `protonmail_imap` | Trigger | Polls Proton Mail Bridge via IMAP, deduplicates emails, saves `email.json` + `*.pdf` attachments |
| `pdf_parser` | Node | Converts workspace `*.pdf` files into `<name>.pdf.json` using `pdftotext -layout` |
| `ev_invoice_extractor` | Node | Extracts EV charging total/metadata via regex and writes `message.json` |
| `telegram_sender` | Node | Sends `message.json` to Telegram with exponential backoff and `429` retry handling |
| `cleanup` | Node | Records execution summary in `job_history`, deletes `queue_jobs` row, and removes the workspace directory |
