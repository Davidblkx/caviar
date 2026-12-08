# Delay (`delay`)

Pauses the job for a fixed number of seconds (`duration_secs`) or until a specific RFC 3339 timestamp (`until`), then resumes with the previous node's output unchanged.

Delays are stored in SQLite (`waiting_time`), so they **survive server restarts** without consuming memory or worker slots.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `duration_secs` | `int` | One of `duration_secs` or `until` | — | Non-negative number of seconds to wait (e.g. `300` for 5 minutes, `86400` for 24 hours). |
| `until` | `string` | One of `duration_secs` or `until` | — | RFC 3339 timestamp with timezone (e.g. `"2026-05-10T09:00:00Z"` or `"2026-05-10T09:00:00+01:00"`). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Next | Once the wait time has elapsed | Previous node's output (`$`) unchanged. |

## Examples

### 1. Wait 10 minutes before polling a tracking endpoint again

```json
{
  "duration_secs": 600
}
```

### 2. Follow up after 3 days

```json
{
  "duration_secs": 259200
}
```

### 3. Wait until a scheduled timestamp from trigger input

```json
{
  "until": "{{$input.remind_at}}"
}
```

## Tips & Gotchas

- If both `duration_secs` and `until` are set, `duration_secs` is used.
- If `until` is in the past, the job wakes up on the very next worker tick.
- In Studio **Debug** runs with **step mode** or a **breakpoint** on the `delay` node, Caviar pauses immediately instead of waiting for `duration_secs` so you can step straight through without waiting.
