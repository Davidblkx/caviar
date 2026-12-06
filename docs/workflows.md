# Dynamic Workflows

Caviar stores workflows in SQLite (`workflows` table) so you—or an external AI agent using an API token—can create, edit, enable/disable, and run workflows at any time without recompiling or restarting the server.

## Core Model

Each workflow owns:

1. **A single Trigger** (`trigger_type`, optional `schedule_secs`, and JSON `config`). When triggered, Caviar allocates a UUID v7 `job_id`, creates an isolated directory at `<data_dir>/workspace/<job_id>/`, writes `trigger.json` (plus any downloaded attachments), and enqueues the job.
2. **An ordered list of Steps** (`id`, `node_type`, `name`, JSON `config`, optional `when` condition, optional `retry_policy`).

During execution, each step:
- Evaluates its optional `when` condition against prior outputs (if `false`, the step is recorded as `"skipped"` and execution advances).
- Resolves `{{ ... }}` templates in its JSON `config` using `trigger.json`, previous `steps/<step_id>.json` files, and `job` metadata.
- Runs its stateless `NodeHandler` and atomically writes its JSON output to `<data_dir>/workspace/<job_id>/steps/<step_id>.json`.

If a step fails permanently (for example, a regex mismatch or typo in a template), the job transitions to `dead_letter` while **preserving** the workspace (`trigger.json`, attachments, and completed `steps/*.json`). You can edit the workflow in the dashboard or via the API and click **Retry**—the engine loads the updated definition on the next attempt with zero restart.

## Templating (`{{ ... }}`)

Any string inside a step's `config` (or nested object/array) supports `{{ ... }}` expressions:

| Root | Source | Example |
| :--- | :--- | :--- |
| `trigger.*` | `<workspace>/trigger.json` | `{{ trigger.body_text }}`, `{{ trigger.attachments.0 }}` |
| `steps.<id>.*` | `<workspace>/steps/<id>.json` | `{{ steps.extract.amount }}`, `{{ steps.notify.message_id }}` |
| `job.*` | Runtime job metadata | `{{ job.id }}`, `{{ job.workflow_name }}` |

- **Native JSON type preservation**: A standalone template string like `"{{ steps.notify.message_id }}"` evaluates to its native JSON value (number, boolean, object, array, or null).
- **String interpolation**: Strings with surrounding text like `"Total: {{ steps.extract.amount }} EUR"` interpolate into a string.
- **Fallback defaults**: Use `| default(<json_literal>)` for optional fields, e.g. `{{ steps.extract.kwh | default("N/A") }}` or `{{ steps.extract.date | default(null) }}`.
- **Forward references rejected**: Validation rejects references to steps that do not precede the current step.

## Conditional Execution (`when`)

Steps accept an optional `when` expression:

- Truthy check: `{{ steps.extract.amount }}`
- Equality / inequality: `{{ steps.extract.currency }} == "EUR"`, `{{ trigger.subject }} != ""`
- Case-insensitive substring: `{{ trigger.subject }} contains "carregamento"`

## REST API (Dashboard & AI Agents)

All endpoints accept either a browser session cookie or a `Bearer cvr_...` API token:

| Method & Path | Description |
| :--- | :--- |
| `GET /api/v1/catalog` | Discover all registered `trigger_types` and `node_types` with their config & output schemas |
| `GET /api/v1/workflows` | List all workflows with latest trigger run status and cursor |
| `POST /api/v1/workflows` | Validate and create a workflow (live-syncs the trigger scheduler immediately) |
| `GET /api/v1/workflows/{id}` | Fetch one workflow definition as JSON |
| `PUT /api/v1/workflows/{id}` | Validate and update a workflow (increments `version` and live-syncs scheduler) |
| `DELETE /api/v1/workflows/{id}` | Delete a workflow and stop its schedule |
| `POST /api/v1/workflows/{id}/run` | Run a workflow's trigger immediately |

### Example Workflow JSON

```json
{
  "id": "ev_charging_invoice",
  "name": "EV Charging Invoice Alert",
  "enabled": true,
  "trigger": {
    "trigger_type": "protonmail_imap",
    "schedule_secs": 3600,
    "config": {
      "folder": "INBOX",
      "lookback_hours": 24,
      "sender_filter": "no-reply@bmw-public-charging.com",
      "subject_contains": "carregamento",
      "require_pdf": false
    }
  },
  "steps": [
    {
      "id": "extract",
      "node_type": "regex_extractor",
      "name": "Extract EV Charging Totals",
      "config": {
        "input_text": "{{ trigger.body_text }}",
        "fields": {
          "amount": {
            "regex": "(?i)total[^\\d]*(\\d+[.,]\\d{2})",
            "required": true,
            "normalize_decimal": true
          },
          "kwh": {
            "regex": "(?i)(\\d+[.,]\\d{1,3})\\s*kWh",
            "required": false,
            "normalize_decimal": true
          }
        }
      }
    },
    {
      "id": "notify",
      "node_type": "telegram_sender",
      "name": "Send Telegram Alert",
      "config": {
        "format": "html",
        "text": "<b>EV Charging</b>\nAmount: <b>{{ steps.extract.amount }} EUR</b>\nEnergy: {{ steps.extract.kwh | default(\"N/A\") }} kWh"
      }
    },
    {
      "id": "cleanup",
      "node_type": "cleanup",
      "name": "Cleanup Workspace",
      "config": {
        "summary": {
          "amount": "{{ steps.extract.amount }}",
          "kwh": "{{ steps.extract.kwh | default(null) }}",
          "telegram_message_id": "{{ steps.notify.message_id }}"
        }
      }
    }
  ]
}
```
