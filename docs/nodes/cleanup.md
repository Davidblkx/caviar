# Node: `cleanup`

Terminal workflow node that collects summary fields from workspace outputs, deletes the job's workspace directory idempotently, and returns `NodeOutcome::Complete { summary }` so the engine atomically records `job_history` and deletes the `queue_jobs` row.

## Inputs (Optional)

- `message.json`: Merges `summary` object fields (e.g. `amount`, `currency`, `kwh`, `invoice_date`).
- `telegram_result.json`: Merges `telegram_message_id`.

## Side Effects

- Recursively removes `<data_dir>/workspace/<job_id>/`.
- Returns `NodeOutcome::Complete { summary }`, triggering the engine to insert a `completed` record in `job_history` and delete the active row from `queue_jobs` in one SQLite transaction.

## Configuration

No configuration keys required.

## Failure & Retry Semantics

- Workspace deletion is idempotent (`NotFound` succeeds cleanly on retry).
- Unexpected filesystem removal errors return `NodeOutcome::Retry` (5s delay).
