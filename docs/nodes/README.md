# Built-in Workflow Nodes

Reference documentation and practical examples for every built-in node in Caviar.

See also: [Templates & Expressions](../templates-and-expressions.md) for `{{ ... }}` placeholders, path syntax, and helper functions (`to_cents`, `regex_extract`, `contains`, array helpers such as `filter` / `map` / `sum`, etc.).

## Flow

| Node | Key | Summary |
|---|---|---|
| [Start](start.md) | `start` | Entry point of a workflow; passes `$input` (or a custom value) forward |
| [End](end.md) | `end` | Finishes the job with an explicit output and optional custom events |
| [Switch](switch.md) | `switch` | Evaluates ordered boolean expressions and routes to the first match |
| [Emit event](emit_event.md) | `emit_event` | Emits `custom.*` events (with optional array fan-out) to trigger other workflows |
| [Deduplicate](deduplicate.md) | `deduplicate` | Filters out already-processed keys (single item or array) using persistent `dedup_keys` |
| [Delay](delay.md) | `delay` | Pauses a job for a duration or until an RFC 3339 timestamp (survives restarts) |
| [Transform](transform.md) | `transform` | Builds a map from templates or expressions, optionally on top of a `base` map |
| [Merge](merge.md) | `merge` | Brings converging branches together under one node ID, passing a value through |
| [For each](for_each.md) | `for_each` | Runs a sub-workflow per array element as child jobs and collects the outputs |
| [Invoke workflow](invoke_workflow.md) | `invoke_workflow` | Runs another workflow once as a child job and returns its output |

## Human-in-the-Loop

| Node | Key | Summary |
|---|---|---|
| [Await validation](await_validation.md) | `await_validation` | Pauses for an Approve / Reject decision with optional note |
| [Await input](await_input.md) | `await_input` | Pauses for a person to fill out a typed form (text, number, bool, select, date, datetime) |
| [File upload](file_upload.md) | `file_upload` | Pauses for a person to upload one or more files into the job workspace |

## IO & External

| Node | Key | Summary |
|---|---|---|
| [Proton Mail reader](proton_mail_reader.md) | `proton_mail_reader` | Searches recent messages in a Proton Mail folder via the Bridge sidecar |
| [Proton Mail download](proton_mail_download.md) | `proton_mail_download` | Downloads attachments from a Proton Mail message into the job workspace |
| [PDF reader](pdf_reader.md) | `pdf_reader` | Extracts layout-preserved text from workspace PDFs via `pdftotext` |
| [CSV reader](csv_reader.md) | `csv_reader` | Parses a workspace CSV (UTF-8 / BOM / Latin-1) into row maps |
| [Backup](backup.md) | `backup` | Copies workspace files into permanent storage (`file_ids`) |
| [SQL query](sql_query.md) | `sql_query` | Runs a read-only `SELECT` against Caviar's database |
| [OpenRouter LLM](openrouter.md) | `openrouter` | Sends prompts to any OpenRouter model, with optional JSON parsing |
| [Gemini LLM](gemini.md) | `gemini` | Calls Google Gemini, with structured JSON output enforced by a Complex Type |
| [Gemini Decision](gemini_decision.md) | `gemini_decision` | Classifies and scores content with typed questions, returning probabilities |
| [Telegram](telegram.md) | `telegram` | Sends a formatted notification through your configured Telegram bot |
| [Notify](notify.md) | `notify` | Saves an inbox notification and wakes up the Android app through UnifiedPush |
| [HTTP request](request.md) | `request` | Calls any HTTP(S) endpoint with custom method, headers, query, and body |

## Finance

| Node | Key | Summary |
|---|---|---|
| [Create invoice](finance_create_invoice.md) | `finance_create_invoice` | Records an invoice with automatic category lookup and file attachments |
| [Update invoice](finance_update_invoice.md) | `finance_update_invoice` | Updates fields or cancels/reopens an existing invoice |
| [Find invoices](finance_find_invoices.md) | `finance_find_invoices` | Queries invoices by status, provider, reference, invoice or due date, amounts, user, or category |
| [Consolidate invoice](finance_consolidate_invoice.md) | `finance_consolidate_invoice` | Pays an invoice (creating a ledger row) or matches an existing bank row to invoices |
| [Create ledger row](finance_create_ledger_row.md) | `finance_create_ledger_row` | Records an expense, income or transfer row with fingerprint deduplication |
| [Find ledger rows](finance_find_ledger_rows.md) | `finance_find_ledger_rows` | Queries ledger rows and computes their `total_cents` |
| [Lookup category](finance_lookup_category.md) | `finance_lookup_category` | Matches a provider/merchant against your provider category mappings |
| [List categories](finance_list_categories.md) | `finance_list_categories` | Lists categories with the lookup maps classification nodes need |
| [Budget status](finance_budget_status.md) | `finance_budget_status` | Computes current-period budget spending and flags over-threshold alerts |

## Packages

| Node | Key | Summary |
|---|---|---|
| [Create package](package_create.md) | `package_create` | Starts tracking a shipment, optionally linked to an invoice and user |
| [Update package](package_update.md) | `package_update` | Updates package fields/status (emits `packages.package.delivered` on delivery) |
| [Find packages](package_find.md) | `package_find` | Queries packages by status, `active_only`, tracking number, provider, or invoice |

## Events & Tickets

| Node | Key | Summary |
|---|---|---|
| [Create event](tickets_create_event.md) | `tickets_create_event` | Adds a concert, trip or other event, optionally with its tickets |
| [Update event](tickets_update_event.md) | `tickets_update_event` | Updates fields/status of an event, keeping the rest and its tickets |
| [Add ticket to event](tickets_add_ticket.md) | `tickets_add_ticket` | Attaches a stored file, QR code or link to an existing event |
| [Find events](tickets_find_events.md) | `tickets_find_events` | Queries events by text, status, category, dates, user or invoice |
