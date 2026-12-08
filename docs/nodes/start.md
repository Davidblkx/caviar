# Start (`start`)

Explicit entry point of a workflow. It outputs the job's trigger input (`$input`) unchanged—or a custom `passthrough` value—so downstream nodes can reference it via `$` or `start.*`.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `passthrough` | `any` | No | `$input` | Optional value to output instead of the trigger payload. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Next | Always | Either `passthrough` (if configured) or the job's `$input`. |

## Examples

### 1. Standard entry point for an event-triggered workflow

A workflow subscribed to `custom.email_received` receives `{ item, index, total, context }` as `$input`. Leave `start` empty and wire `ok` to the first processing node:

```json
{}
```

Downstream nodes can then read `{{$item.subject}}` (or `{{$input.item.subject}}`).

### 2. Cron workflow with static defaults via `passthrough`

A scheduled workflow only receives `{ "scheduled_at": "2026-05-01T08:00:00+01:00" }` in `$input`. You can use `passthrough` to pass structured defaults down the graph:

```json
{
  "passthrough": {
    "folder": "All Mail",
    "lookback_hours": 48,
    "triggered_at": "{{$input.scheduled_at}}"
  }
}
```

## Tips

- Every workflow needs a single entry point. Including a `start` node makes the entry explicit and gives you a convenient place to inspect `$input` during a **Debug** run.
- Unlike other nodes, `start` has no incoming handle on the canvas.
