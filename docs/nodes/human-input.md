# `human_input` (Node)

Human-in-the-loop pause/resume node. Transitions the active job into `waiting_input` status, displays clickable links and an upload/form card in the dashboard's **Action Needed** tab, and resumes automatically on `POST /api/v1/queue/{id}/submit`.

## Step Config Keys

| Key | Type | Description |
| :--- | :--- | :--- |
| `title` | `string` | Card title shown in Action Needed (supports templates) |
| `message` | `multiline` | Instructions shown to the operator (supports templates) |
| `links` | `json` | Array of `{ "label", "url" }` objects; entries with empty URLs are filtered out |
| `accept_file` | `boolean` | Enables multipart file upload directly into the job workspace |
| `accepted_extensions` | `json` | File picker hint array, e.g. `[".pdf"]` |
| `fields` | `json` | Optional custom form field definitions (`{ key, label, field_type, required, placeholder }`) |
| `notify_telegram` | `boolean` | Sends a best-effort Telegram ping when pausing |

## Outputs

On submission, writes `steps/<step_id>.json` with `{ files, fields, submitted_at_ms }` and saves all uploaded files atomically into `<data_dir>/workspace/<job_id>/`.
