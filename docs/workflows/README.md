# Caviar v1.0 — Starter Workflows

These ready-to-use v1.0 workflows match the exact `POST /api/v1/workflows` (`WorkflowInput`) JSON schema and are continuously verified against Caviar's DAG validator in CI.

You can import any workflow directly via the REST API (using a browser session cookie or a `full`-scope Bearer token) and then inspect/customize it visually in the **Workflow Studio**:

```bash
curl -fsS -X POST https://caviar.example.com/api/v1/workflows \
  -H "Authorization: Bearer cvr_your_full_token" \
  -H "Content-Type: application/json" \
  -d @workflow.json
```

> [!NOTE]
> All examples start with `"status": "inactive"` so you can plug in your real `account_id` / prompt tweaks in the Studio before toggling them **Active**.

---

## 1. System Alerts (`Action Needed` & `Failed Job` → Telegram)

Subscribes to built-in `system.job.waiting_user`, `system.job.failed`, and `system.proton.auth_error` events and sends a Telegram alert whenever a workflow needs your input, hits the dead-letter queue, or Proton Bridge loses authentication.

```json
{
  "name": "System Alerts (Telegram)",
  "description": "Notifies Telegram whenever any job pauses for user action, fails permanently, or Proton Bridge needs re-authentication.",
  "status": "inactive",
  "cron": null,
  "subscribed_events": [
    "system.job.waiting_user",
    "system.job.failed",
    "system.proton.auth_error"
  ],
  "definition": {
    "entry_node_id": "start",
    "nodes": {
      "start": {
        "id": "start",
        "label": "System Event",
        "node_key": "start",
        "input": {},
        "branches": { "ok": "route" },
        "ui": { "x": 80, "y": 160 }
      },
      "route": {
        "id": "route",
        "label": "Pick Message Format",
        "node_key": "switch",
        "input": {
          "cases": [
            {
              "key": "waiting",
              "label": "Waiting for user",
              "expr": "exists($input.title)"
            },
            {
              "key": "error",
              "label": "Failure / Auth error",
              "expr": "exists($input.error)"
            }
          ]
        },
        "branches": {
          "waiting": "notify_waiting",
          "error": "notify_error"
        },
        "ui": { "x": 340, "y": 160 }
      },
      "notify_waiting": {
        "id": "notify_waiting",
        "label": "Alert: Action Needed",
        "node_key": "telegram",
        "input": {
          "parse_mode": "HTML",
          "text": "⏸️ <b>Action Needed</b>\nWorkflow: <b>{{$input.workflow_name}}</b>\n{{$input.title}}\n{{$input.message}}"
        },
        "branches": {},
        "ui": { "x": 640, "y": 80 }
      },
      "notify_error": {
        "id": "notify_error",
        "label": "Alert: Error",
        "node_key": "telegram",
        "input": {
          "parse_mode": "HTML",
          "text": "🚨 <b>Caviar Alert</b>\nWorkflow: <b>{{$input.workflow_name ?? \"Proton Bridge\"}}</b>\nNode: <code>{{$input.node_id ?? \"proton\"}}</code>\nError: {{$input.error}}"
        },
        "branches": {},
        "ui": { "x": 640, "y": 240 }
      }
    }
  }
}
```

---

## 2. ProtonMail Poller + Invoice Triage (2 Chained Workflows)

Splitting polling and per-email processing into two workflows keeps every workflow a pure DAG and ensures that if **Email #2** pauses on `file_upload` (waiting for you to download a PDF from a portal), **Email #3** still finishes immediately in its own independent job and workspace.

### 2a. ProtonMail Inbox Poller (Cron → Deduplicate → Fan-Out)

Runs every 30 minutes, reads recent emails from `INBOX`, filters out already-seen `message_id`s using `deduplicate`, and emits one `custom.email_received` event per new message.

```json
{
  "name": "ProtonMail Inbox Poller",
  "description": "Polls Proton Mail Bridge every 30 minutes, deduplicates by message_id, and fans out one custom.email_received event per new email.",
  "status": "inactive",
  "cron": "*/30 * * * *",
  "subscribed_events": [],
  "definition": {
    "entry_node_id": "read_mail",
    "nodes": {
      "read_mail": {
        "id": "read_mail",
        "label": "Read INBOX (24h)",
        "node_key": "proton_mail_reader",
        "input": {
          "folder": "INBOX",
          "lookback_hours": 24,
          "require_pdf": false
        },
        "branches": { "ok": "dedup" },
        "ui": { "x": 80, "y": 140 }
      },
      "dedup": {
        "id": "dedup",
        "label": "Skip Seen Emails",
        "node_key": "deduplicate",
        "input": {
          "scope": "protonmail_inbox",
          "items": "{{$messages}}",
          "key_path": "message_id"
        },
        "branches": { "has_new": "fan_out" },
        "ui": { "x": 380, "y": 140 }
      },
      "fan_out": {
        "id": "fan_out",
        "label": "Emit Per Email",
        "node_key": "emit_event",
        "input": {
          "events": "custom.email_received",
          "data": "{{$items}}",
          "split_array": true,
          "context": { "folder": "INBOX" }
        },
        "branches": {},
        "ui": { "x": 680, "y": 140 }
      }
    }
  }
}
```

### 2b. Invoice Triage & Extraction (Event → LLM → PDF/Upload → Archive → Invoice)

Subscribes to `custom.email_received`, uses a cheap model to triage whether the email is an invoice, downloads PDF attachments (or pauses in **Action Needed** via `file_upload` if the invoice lives behind a portal link), extracts structured fields with OpenRouter, converts the amount to integer cents via `transform`, archives the PDF via `backup`, creates the `Invoice` (auto-assigning category via `provider_category_mappings`), and notifies Telegram.

```json
{
  "name": "Invoice Email Triage",
  "description": "Triages incoming emails, downloads or requests invoice PDFs, extracts fields via OpenRouter, archives PDFs, and creates Finance invoices.",
  "status": "inactive",
  "cron": null,
  "subscribed_events": ["custom.email_received"],
  "definition": {
    "entry_node_id": "triage",
    "nodes": {
      "triage": {
        "id": "triage",
        "label": "Triage Email",
        "node_key": "openrouter",
        "input": {
          "model": "google/gemini-3.1-flash-lite",
          "expect_json": true,
          "max_input_chars": 3000,
          "system_prompt": "Triage personal emails in Portuguese or English to decide if they are an invoice, utility bill, or payment receipt. Ignore newsletters, 2FA codes, and marketing. Return ONLY JSON: {\"is_invoice\": bool, \"action\": \"parse_pdf\" | \"manual_upload\" | \"extract_body\" | \"ignore\", \"vendor\": string, \"portal_url\": string}.",
          "prompt": "From: {{$input.item.from}}\nSubject: {{$input.item.subject}}\nAttachments: {{$input.item.attachments}}\nBody:\n{{$input.item.body_text}}"
        },
        "branches": { "ok": "route_action" },
        "ui": { "x": 80, "y": 180 }
      },
      "route_action": {
        "id": "route_action",
        "label": "Route Triage",
        "node_key": "switch",
        "input": {
          "cases": [
            {
              "key": "parse_pdf",
              "label": "Has PDF attachment",
              "expr": "$parsed.is_invoice == true && $parsed.action == \"parse_pdf\""
            },
            {
              "key": "manual_upload",
              "label": "Portal link (upload PDF)",
              "expr": "$parsed.is_invoice == true && $parsed.action == \"manual_upload\""
            },
            {
              "key": "extract_body",
              "label": "Extract from body",
              "expr": "$parsed.is_invoice == true && $parsed.action == \"extract_body\""
            }
          ]
        },
        "branches": {
          "parse_pdf": "download_pdf",
          "manual_upload": "request_upload",
          "extract_body": "extract"
        },
        "ui": { "x": 360, "y": 180 }
      },
      "download_pdf": {
        "id": "download_pdf",
        "label": "Download PDF Attachments",
        "node_key": "proton_mail_download",
        "input": {
          "folder": "{{$input.context.folder ?? \"INBOX\"}}",
          "uid": "{{$input.item.uid}}",
          "attachments": "{{$input.item.attachments}}",
          "all": true,
          "extensions": [".pdf"]
        },
        "branches": { "ok": "read_pdf" },
        "ui": { "x": 660, "y": 60 }
      },
      "request_upload": {
        "id": "request_upload",
        "label": "Upload Portal PDF",
        "node_key": "file_upload",
        "input": {
          "title": "Upload Invoice PDF — {{triage.parsed.vendor}}",
          "message": "{{$input.item.subject}} — download the PDF invoice from the portal and upload it here.",
          "accepted_extensions": [".pdf"],
          "links": [
            {
              "label": "Open Invoice Portal",
              "url": "{{triage.parsed.portal_url ?? \"\"}}"
            }
          ]
        },
        "branches": { "uploaded": "read_pdf" },
        "ui": { "x": 660, "y": 200 }
      },
      "read_pdf": {
        "id": "read_pdf",
        "label": "Extract PDF Text",
        "node_key": "pdf_reader",
        "input": {
          "fail_if_empty": false
        },
        "branches": {
          "ok": "extract",
          "empty": "extract"
        },
        "ui": { "x": 940, "y": 130 }
      },
      "extract": {
        "id": "extract",
        "label": "Extract Invoice Fields",
        "node_key": "openrouter",
        "input": {
          "expect_json": true,
          "max_input_chars": 10000,
          "system_prompt": "Extract invoice details. Return ONLY JSON: {\"provider\": string, \"amount\": \"12.45\", \"currency\": \"EUR\", \"invoice_date\": \"YYYY-MM-DD\", \"due_date\": \"YYYY-MM-DD\", \"reference\": string}.",
          "prompt": "Subject: {{$input.item.subject}}\nFrom: {{$input.item.from}}\nPDF Text:\n{{read_pdf.full_text ?? \"\"}}\nEmail Body:\n{{$input.item.body_text}}"
        },
        "branches": { "ok": "normalize" },
        "ui": { "x": 1220, "y": 180 }
      },
      "normalize": {
        "id": "normalize",
        "label": "Convert Amount to Cents",
        "node_key": "transform",
        "input": {
          "eval_expressions": true,
          "fields": {
            "provider": "extract.parsed.provider",
            "amount_cents": "to_cents(extract.parsed.amount)",
            "currency": "extract.parsed.currency ?? \"EUR\"",
            "invoice_date": "extract.parsed.invoice_date",
            "due_date": "extract.parsed.due_date ?? extract.parsed.invoice_date",
            "reference": "extract.parsed.reference ?? \"\""
          }
        },
        "branches": { "ok": "backup_pdfs" },
        "ui": { "x": 1500, "y": 180 }
      },
      "backup_pdfs": {
        "id": "backup_pdfs",
        "label": "Archive Workspace PDFs",
        "node_key": "backup",
        "input": {
          "files": "all"
        },
        "branches": { "ok": "save_invoice" },
        "ui": { "x": 1780, "y": 180 }
      },
      "save_invoice": {
        "id": "save_invoice",
        "label": "Create Finance Invoice",
        "node_key": "finance_create_invoice",
        "input": {
          "provider": "{{normalize.provider}}",
          "amount_cents": "{{normalize.amount_cents}}",
          "currency": "{{normalize.currency}}",
          "invoice_date": "{{normalize.invoice_date}}",
          "due_date": "{{normalize.due_date}}",
          "reference": "{{normalize.reference}}",
          "file_ids": "{{backup_pdfs.file_ids}}"
        },
        "branches": { "ok": "notify" },
        "ui": { "x": 2060, "y": 180 }
      },
      "notify": {
        "id": "notify",
        "label": "Send Telegram Summary",
        "node_key": "telegram",
        "input": {
          "parse_mode": "HTML",
          "text": "🧾 <b>New Invoice Recorded</b>\nProvider: <b>{{$provider}}</b>\nAmount: <b>{{extract.parsed.amount}} {{$currency}}</b>\nDue: {{$due_date}}"
        },
        "branches": {},
        "ui": { "x": 2340, "y": 180 }
      }
    }
  }
}
```

---

## 3. Bank CSV Importer (2 Chained Workflows)

Run **3a** from the **Finance → Ledger → Import CSV** shortcut (or **Workflows → Run Now**) by attaching a bank CSV export. It parses the CSV and emits one `custom.bank_csv_row` event per row; **3b** checks `provider_category_mappings` first (skipping OpenRouter for known merchants), falls back to OpenRouter only for unknown merchants, and idempotently inserts each row via `external_fingerprint`.

The sign of `Amount` decides the `kind`: negative is an `expense`, positive is `income`. Rows whose description says that the money only moved between your own accounts become `transfer_out` or `transfer_in`, which count in no budget and no Overview total. Change the two example texts in `shape_row` (`credit card payment` and `own transfer`) to what your bank prints, in lower case, such as the name of your card issuer.

> [!IMPORTANT]
> Replace `REPLACE_WITH_ACCOUNT_UUID` and the CSV column names (`Date`, `Description`, `Amount`, `TransactionId`) to match your bank export before activating. `Date` must be `YYYY-MM-DD`.

> [!NOTE]
> **Choosing a fingerprint.** `external_fingerprint` is what stops a second import of the same row, so it must be the same in every export that contains the row. A transaction ID from the bank is best. Do not use the row position (`$input.index`): exports with overlapping dates number the same row differently, so it would be imported twice. If your bank has no ID, use `{{shape_row.date}}|{{shape_row.kind}}|{{shape_row.amount_cents}}|{{shape_row.description}}`. Two identical purchases on the same day then count as one, unless you add a column that tells them apart, such as the balance after the transaction.
>
> Rows without a fingerprint are never recognised as duplicates. If you already imported rows with another fingerprint, start the first export after the change where the last one ended.

### 3a. Bank CSV Reader & Fan-Out (Manual Upload → CSV → Emit)

```json
{
  "name": "Bank CSV Importer",
  "description": "Upload a bank CSV export to parse rows and emit one custom.bank_csv_row event per transaction.",
  "status": "inactive",
  "cron": null,
  "subscribed_events": [],
  "definition": {
    "entry_node_id": "parse_csv",
    "nodes": {
      "parse_csv": {
        "id": "parse_csv",
        "label": "Parse Bank CSV",
        "node_key": "csv_reader",
        "input": {
          "delimiter": ";",
          "has_headers": true,
          "skip_rows": 0
        },
        "branches": { "ok": "fan_out" },
        "ui": { "x": 80, "y": 140 }
      },
      "fan_out": {
        "id": "fan_out",
        "label": "Emit Per CSV Row",
        "node_key": "emit_event",
        "input": {
          "events": "custom.bank_csv_row",
          "data": "{{$rows}}",
          "split_array": true,
          "context": {
            "account_id": "REPLACE_WITH_ACCOUNT_UUID",
            "file": "{{$file}}"
          }
        },
        "branches": {},
        "ui": { "x": 380, "y": 140 }
      }
    }
  }
}
```

### 3b. Bank CSV Row Classifier & Ledger Upsert (Event → Lookup / LLM → Ledger)

```json
{
  "name": "Bank CSV Row Processor",
  "description": "Processes each custom.bank_csv_row event: checks provider_category_mappings first, asks OpenRouter only if unmatched, and inserts idempotently.",
  "status": "inactive",
  "cron": null,
  "subscribed_events": ["custom.bank_csv_row"],
  "definition": {
    "entry_node_id": "shape_row",
    "nodes": {
      "shape_row": {
        "id": "shape_row",
        "label": "Parse Amount & Kind",
        "node_key": "transform",
        "input": {
          "eval_expressions": true,
          "fields": {
            "date": "$input.item.Date",
            "description": "$input.item.Description",
            "amount_cents": "if(to_cents($input.item.Amount) < 0, -to_cents($input.item.Amount), to_cents($input.item.Amount))",
            "kind": "if(contains(lower($input.item.Description), \"credit card payment\") || contains(lower($input.item.Description), \"own transfer\"), if(to_cents($input.item.Amount) < 0, \"transfer_out\", \"transfer_in\"), if(to_cents($input.item.Amount) < 0, \"expense\", \"income\"))"
          }
        },
        "branches": { "ok": "lookup_cat" },
        "ui": { "x": 80, "y": 160 }
      },
      "lookup_cat": {
        "id": "lookup_cat",
        "label": "Check Provider Mapping",
        "node_key": "finance_lookup_category",
        "input": {
          "provider": "{{shape_row.description}}"
        },
        "branches": {
          "matched": "insert_mapped",
          "unmatched": "classify_ai"
        },
        "ui": { "x": 360, "y": 160 }
      },
      "classify_ai": {
        "id": "classify_ai",
        "label": "Classify Unknown Merchant",
        "node_key": "openrouter",
        "input": {
          "model": "google/gemini-3.1-flash-lite",
          "expect_json": true,
          "system_prompt": "Clean up the merchant name from a bank statement description. Return ONLY JSON: {\"merchant\": string}.",
          "prompt": "Bank description: {{shape_row.description}}"
        },
        "branches": { "ok": "insert_unmapped" },
        "ui": { "x": 660, "y": 240 }
      },
      "insert_mapped": {
        "id": "insert_mapped",
        "label": "Insert Mapped Ledger Row",
        "node_key": "finance_create_ledger_row",
        "input": {
          "kind": "{{shape_row.kind}}",
          "amount_cents": "{{shape_row.amount_cents}}",
          "account_id": "{{$input.context.account_id}}",
          "date": "{{shape_row.date}}",
          "description": "{{shape_row.description}}",
          "category_id": "{{lookup_cat.category_id}}",
          "external_fingerprint": "{{$input.item.TransactionId}}"
        },
        "branches": {},
        "ui": { "x": 960, "y": 80 }
      },
      "insert_unmapped": {
        "id": "insert_unmapped",
        "label": "Insert Unmapped Ledger Row",
        "node_key": "finance_create_ledger_row",
        "input": {
          "kind": "{{shape_row.kind}}",
          "amount_cents": "{{shape_row.amount_cents}}",
          "account_id": "{{$input.context.account_id}}",
          "date": "{{shape_row.date}}",
          "description": "{{shape_row.description}}",
          "merchant": "{{classify_ai.parsed.merchant ?? \"\"}}",
          "external_fingerprint": "{{$input.item.TransactionId}}"
        },
        "branches": {},
        "ui": { "x": 960, "y": 240 }
      }
    }
  }
}
```

---

## 4. Budget Threshold Alert (`finance.ledger.created` → Budget Check → Telegram)

Triggered automatically whenever a new ledger row is recorded (or switch to a daily cron like `"0 20 * * *"`). Checks all budgets against an `80%` threshold and sends a Telegram alert if any budget has crossed it.

```json
{
  "name": "Budget Threshold Alert",
  "description": "Checks current-period budget usage whenever a ledger entry is created and alerts Telegram if any budget reaches 80%.",
  "status": "inactive",
  "cron": null,
  "subscribed_events": ["finance.ledger.created"],
  "definition": {
    "entry_node_id": "check_budgets",
    "nodes": {
      "check_budgets": {
        "id": "check_budgets",
        "label": "Check Budgets (80%)",
        "node_key": "finance_budget_status",
        "input": {
          "threshold_percent": 80
        },
        "branches": { "ok": "has_alerts" },
        "ui": { "x": 80, "y": 140 }
      },
      "has_alerts": {
        "id": "has_alerts",
        "label": "Any Budget >= 80%?",
        "node_key": "switch",
        "input": {
          "cases": [
            {
              "key": "alert",
              "label": "Over threshold",
              "expr": "$has_alerts == true"
            }
          ]
        },
        "branches": { "alert": "notify" },
        "ui": { "x": 380, "y": 140 }
      },
      "notify": {
        "id": "notify",
        "label": "Send Budget Alert",
        "node_key": "telegram",
        "input": {
          "parse_mode": "HTML",
          "text": "⚠️ <b>Budget Alert</b>\nOne or more budgets reached ≥ 80% of their limit:\n<code>{{check_budgets.over_threshold}}</code>"
        },
        "branches": {},
        "ui": { "x": 680, "y": 140 }
      }
    }
  }
}
```

---

## 5. Credit Card Statement Importer (2 Chained Workflows)

Imports the monthly PDF statement of a credit card, so that each purchase counts once, in its own category and month.

### Set up the card

1. In **Finance → Accounts & cards**, add an **account** for the card issuer (e.g. `Visa Card`). The statement is imported into this account, not into the bank account that pays the bill.
2. Record the payment of the bill as a **transfer**. The purchases are already expenses, so counting the bill as well would count the same money twice:

| What happens | Account | `kind` | Counts in budgets and Overview |
|---|---|---|---|
| Groceries, €60 | Card | `expense` | Yes |
| The card bill leaves the bank, €840 | Bank | `transfer_out` | No |
| The payment arrives at the card, €840 | Card | `transfer_in` | No |

The bill can still be an invoice, with a due date and a reminder. Pay it with **Transfer out**, or match it to the `transfer_out` row that the bank import (section 3) created. To correct bills recorded as expenses in the past, select them in **Finance → Ledger** and use **Bulk edit** to change their kind.

### Every month

- **Invoices paid by card**: set the invoice to **Paid** by hand, and **Match** it to the card purchase once the statement is imported. Don't use **Pay**: it creates a ledger row, and the import would add the same purchase again.
- **Budgets**: the statement arrives after the month has ended. Pick that month in **Finance → Overview** to see its monthly and yearly budgets with the purchases included.

### Importing a statement twice

The fingerprint is `statement_month|date|kind|amount_cents|description|occurrence`, so importing the same PDF again adds nothing. `occurrence` numbers identical purchases on the same day (two €1.20 coffees are `1` and `2`), so both are kept.

An LLM reads the statement, so compare the imported rows with the PDF the first few times. If a second import reads a description differently, that row is added again. Statements must contain text: a scanned image gives an empty `full_text`.

> [!IMPORTANT]
> Set the Gemini API key in **Settings → Gemini**, and replace `REPLACE_WITH_CARD_ACCOUNT_UUID` with the card's account before activating. The text of the statement is sent to Gemini.

### 5a. Card Statement PDF Importer (Manual Upload → PDF → LLM → Emit)

Run it with **Workflows → Run Now** and attach the PDF.

```json
{
  "name": "Card Statement Importer",
  "description": "Upload a monthly credit card statement (PDF) to extract its transactions and emit one custom.card_statement_tx event for each.",
  "status": "inactive",
  "cron": null,
  "subscribed_events": [],
  "definition": {
    "entry_node_id": "read_pdf",
    "nodes": {
      "read_pdf": {
        "id": "read_pdf",
        "label": "Read Statement PDF",
        "node_key": "pdf_reader",
        "input": {
          "fail_if_empty": true
        },
        "branches": { "ok": "extract" },
        "ui": { "x": 80, "y": 140 }
      },
      "extract": {
        "id": "extract",
        "label": "Extract Transactions",
        "node_key": "gemini",
        "input": {
          "expect_json": true,
          "temperature": 0,
          "system_prompt": "Extract every transaction of a credit card statement, in the order printed. Return ONLY JSON: {\"statement_month\": \"YYYY-MM\", \"transactions\": [{\"date\": \"YYYY-MM-DD\", \"description\": string, \"merchant\": string, \"amount_cents\": integer, \"kind\": \"expense\" | \"income\" | \"transfer_in\", \"occurrence\": integer}]}. statement_month is the month in which the statement was closed. date is the transaction date; take a missing year from the statement period. description is copied exactly as printed. merchant is the clean name of the shop. amount_cents is always positive: 12,50 is 1250. kind is expense for purchases, fees and interest, transfer_in for payments of the card bill, and income for refunds. occurrence is 1, except for transactions with the same date, description, amount and kind, which are numbered 1, 2, 3. Leave out totals, balances and credit limits.",
          "prompt": "{{read_pdf.full_text}}"
        },
        "branches": { "ok": "fan_out" },
        "ui": { "x": 380, "y": 140 }
      },
      "fan_out": {
        "id": "fan_out",
        "label": "Emit Per Transaction",
        "node_key": "emit_event",
        "input": {
          "events": "custom.card_statement_tx",
          "data": "{{extract.parsed.transactions}}",
          "split_array": true,
          "context": {
            "account_id": "REPLACE_WITH_CARD_ACCOUNT_UUID",
            "statement_month": "{{extract.parsed.statement_month}}"
          }
        },
        "branches": {},
        "ui": { "x": 680, "y": 140 }
      }
    }
  }
}
```

### 5b. Card Statement Transaction Processor (Event → Ledger)

The category comes from your provider rules (**Finance → Categories & rules**): the merchant is tried first, then the description. Rows without a match stay uncategorized.

```json
{
  "name": "Card Statement Transaction Processor",
  "description": "Records each custom.card_statement_tx event in the card's account, once.",
  "status": "inactive",
  "cron": null,
  "subscribed_events": ["custom.card_statement_tx"],
  "definition": {
    "entry_node_id": "insert_tx",
    "nodes": {
      "insert_tx": {
        "id": "insert_tx",
        "label": "Insert Card Transaction",
        "node_key": "finance_create_ledger_row",
        "input": {
          "kind": "{{$input.item.kind}}",
          "amount_cents": "{{$input.item.amount_cents}}",
          "account_id": "{{$input.context.account_id}}",
          "date": "{{$input.item.date}}",
          "description": "{{$input.item.description}}",
          "merchant": "{{$input.item.merchant}}",
          "external_fingerprint": "{{$input.context.statement_month}}|{{$input.item.date}}|{{$input.item.kind}}|{{$input.item.amount_cents}}|{{$input.item.description}}|{{$input.item.occurrence}}"
        },
        "branches": {},
        "ui": { "x": 80, "y": 140 }
      }
    }
  }
}
```
