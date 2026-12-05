# Node: `telegram_sender`

Generic notification node that reads `message.json` from the job workspace and sends it to a Telegram chat via the Telegram Bot API (`sendMessage`).

## Inputs

- `message.json` (`format`, `text`, `summary`) in `<data_dir>/workspace/<job_id>/`.

## Outputs

- `telegram_result.json`:
  ```json
  {
    "message_id": 7701
  }
  ```

## Configuration (`[nodes.telegram_sender]`)

| Key | Default | Description |
| :--- | :--- | :--- |
| `api_base_url` | `"https://api.telegram.org"` | Telegram Bot API base URL (overridable for local testing/mocks) |
| `timeout_secs` | `15` | HTTP request timeout in seconds |

### Secrets (Environment Variables)

- `CAVIAR_TELEGRAM_BOT_TOKEN`: Telegram bot token from `@BotFather`
- `CAVIAR_TELEGRAM_CHAT_ID`: Target chat or user ID

## Failure & Retry Semantics

- **Network / timeout errors** or **HTTP `5xx`**: Returns `NodeOutcome::Retry { after: None }`, using the workflow step's exponential backoff policy (persisted in SQLite across restarts).
- **HTTP `429 Too Many Requests`**: Parses `parameters.retry_after` and returns `NodeOutcome::Retry { after: Some(retry_after) }`.
- **HTTP `4xx` (`400`, `401`, `403`, `404`)** or missing credentials/`message.json`: Returns `NodeOutcome::FailPermanent` and moves the job to `dead_letter`.
