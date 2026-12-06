# Personal Finance & Expense Tracking

Caviar includes a SQLite-backed EUR personal expense ledger with:

- **Canonical ledger (`finance_ledger_entries`)** storing exact integer EUR cents (`amount_cents`) with `essential`, `non_essential`, and `excluded` buckets.
- **Bank CSV imports** with AI column-profile auto-detection and deterministic SHA-256 deduplication fingerprints (preserving legitimate same-day identical charges while skipping re-uploaded rows).
- **Symmetric invoice ↔ bank reconciliation** (supporting both 1-to-1 immediate invoices and many-to-1 consolidated monthly bills without double-counting).
- **3-tier classification waterfall**: Deterministic Rules → Confirmed Merchant Memory → OpenRouter AI.
- **Monthly EUR budgets & Telegram alerts** (emitted once per threshold per month).
- **Human Intervention (`human_input`)**: Pauses workflows in the **Action Needed** tab whenever an email contains a portal link instead of a PDF attachment, then resumes automatically as soon as you upload the PDF.

## OpenRouter Setup

Add your OpenRouter API key to your `.env` file on the server (and restart `caviar`):

```bash
CAVIAR_AI_API_KEY=sk-or-v1-...
# Optional overrides:
# CAVIAR_AI_BASE_URL=https://openrouter.ai/api/v1
# CAVIAR_AI_DEFAULT_MODEL=google/gemini-3.1-flash-lite
```

Every `ai_prompt` and `ledger_classify` step can override `model` individually (e.g., `google/gemini-2.5-flash-lite` for cheap inbox triage, `google/gemini-3.1-flash-lite` or `anthropic/claude-haiku-4.5` for extraction & classification).

## Universal Invoice Triage Workflow (JSON)

In the **Workflows** tab, click **+ New Workflow** → **Raw JSON**, paste the JSON below, and click **Save Workflow**:

```json
{
  "id": "universal_invoice_tracker",
  "name": "Universal Invoice & Expense Tracker",
  "enabled": true,
  "trigger": {
    "trigger_type": "protonmail_imap",
    "schedule_secs": 1800,
    "config": {
      "folder": "INBOX",
      "lookback_hours": 24,
      "sender_filter": "",
      "subject_contains": "",
      "require_pdf": false
    }
  },
  "steps": [
    {
      "id": "triage",
      "node_type": "ai_prompt",
      "name": "Triage Email (Cheap Model)",
      "config": {
        "model": "google/gemini-2.5-flash-lite",
        "system_prompt": "You triage personal emails in Portuguese or English to decide if they are a bill, invoice, or payment receipt. Ignore newsletters, 2FA codes, shipping updates, and BMW Public Charging individual session emails (which are billed monthly separately). Return ONLY valid JSON with keys: is_invoice (bool), action (\"parse_pdf\" | \"manual_upload\" | \"extract_body\" | \"ignore\"), portal_url (string or empty), vendor (string), reason (string).",
        "prompt": "From: {{ trigger.from }}\nSubject: {{ trigger.subject }}\nAttachments: {{ trigger.attachments }}\nBody:\n{{ trigger.body_text }}",
        "expect_json": true,
        "max_input_chars": 2500
      }
    },
    {
      "id": "upload_pdf",
      "node_type": "human_input",
      "name": "Download & Upload Invoice PDF",
      "when": "{{ steps.triage.action }} == \"manual_upload\"",
      "config": {
        "title": "Upload Invoice PDF — {{ steps.triage.vendor }}",
        "message": "{{ trigger.subject }} — open the portal link, download the PDF invoice, and upload it here.",
        "links": [
          { "label": "Open Invoice Portal", "url": "{{ steps.triage.portal_url | default(\"\") }}" }
        ],
        "accept_file": true,
        "accepted_extensions": [".pdf"],
        "notify_telegram": true
      }
    },
    {
      "id": "parse_pdf",
      "node_type": "pdf_parser",
      "name": "Parse Invoice PDF",
      "when": "{{ steps.triage.action }} == \"parse_pdf\" || {{ steps.triage.action }} == \"manual_upload\"",
      "config": {
        "fail_if_empty": false
      }
    },
    {
      "id": "extract",
      "node_type": "ai_prompt",
      "name": "Extract Invoice Fields",
      "when": "{{ steps.triage.is_invoice }} == true",
      "config": {
        "model": "google/gemini-3.1-flash-lite",
        "system_prompt": "Extract invoice details in EUR. Return ONLY valid JSON with keys: vendor (string), invoice_date (YYYY-MM-DD), amount_eur (positive decimal string like \"42.50\"), category_id (one of: housing_utilities, groceries, ev_transport, health, insurance_taxes, phone_internet, dining_out, shopping, entertainment, subscriptions, travel, other_non_essential), essentiality (\"essential\" or \"non_essential\").",
        "prompt": "Subject: {{ trigger.subject }}\nFrom: {{ trigger.from }}\nPDF Text:\n{{ steps.parse_pdf.full_text | default(\"\") }}\nEmail Body:\n{{ trigger.body_text }}",
        "expect_json": true,
        "max_input_chars": 10000
      }
    },
    {
      "id": "record",
      "node_type": "ledger_record_document",
      "name": "Record in Expense Ledger",
      "when": "{{ steps.triage.is_invoice }} == true",
      "config": {
        "vendor": "{{ steps.extract.vendor }}",
        "invoice_date": "{{ steps.extract.invoice_date | default(\"\") }}",
        "amount_eur": "{{ steps.extract.amount_eur }}",
        "external_id": "{{ trigger.message_id }}",
        "create_provisional": true,
        "category_id": "{{ steps.extract.category_id | default(\"\") }}",
        "essentiality": "{{ steps.extract.essentiality | default(\"\") }}",
        "archive_pdf": true
      }
    },
    {
      "id": "budget",
      "node_type": "budget_check",
      "name": "Check Monthly Budgets",
      "when": "{{ steps.triage.is_invoice }} == true",
      "config": {
        "year_month": "{{ steps.record.year_month | default(\"\") }}"
      }
    },
    {
      "id": "notify",
      "node_type": "telegram_sender",
      "name": "Send Budget Alert",
      "when": "{{ steps.budget.has_alerts }} == true",
      "config": {
        "format": "html",
        "text": "{{ steps.budget.message_html }}"
      }
    },
    {
      "id": "cleanup",
      "node_type": "cleanup",
      "name": "Cleanup Workspace",
      "config": {}
    }
  ]
}
```
