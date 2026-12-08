# Telegram (`telegram`)

Sends a message through your configured Telegram bot to a chat or channel.

Configure your bot token and default chat ID in **Settings → Telegram** (`nodes.telegram.bot_token`, `nodes.telegram.default_chat_id`).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `text` | `string` | Yes | — | Message body (supports `{{ ... }}` templates). |
| `chat_id` | `string` | No | `nodes.telegram.default_chat_id` | Target Telegram chat ID (string or integer). |
| `parse_mode` | `string` | No | `"HTML"` | `"HTML"`, `"MarkdownV2"`, or `"none"` (plain text, no escaping needed). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Sent | Telegram accepted the message | `{ "message_id": 1042 }` |

## Examples

### 1. Notify when a workflow needs human action (`system.job.waiting_user`)

Create a workflow subscribed to `system.job.waiting_user`:

```json
{
  "text": "<b>Action needed</b>\nWorkflow: {{$input.workflow_name}}\n<b>{{$input.title}}</b>\n{{$input.message}}",
  "parse_mode": "HTML"
}
```

### 2. Alert when any workflow job fails (`system.job.failed`)

Subscribed to `system.job.failed`:

```json
{
  "text": "Job failed in {{$input.workflow_name}} (node {{$input.node_id}}):\n{{$input.error}}",
  "parse_mode": "none"
}
```

### 3. Send a new invoice notification to a separate chat

```json
{
  "chat_id": "-1001234567890",
  "text": "<b>New invoice recorded</b>\nProvider: {{$provider}}\nDue: {{$due_date}}\nAmount (cents): {{$amount_cents}}"
}
```

## Tips & Gotchas

- **Unescaped characters in `HTML` mode**: If dynamic text (like an error message or email subject) can contain `<` or `>`, set `parse_mode: "none"` so Telegram doesn't reject the message with `400 Bad Request`.
- **Rate limits (`429`)**: Caviar automatically respects Telegram's `retry_after` header and retries after the requested delay.
- **Bot token safety**: The bot token is never included in error messages or logs.
