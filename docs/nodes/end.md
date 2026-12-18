# End (`end`)

Explicitly completes the job with a chosen final output and optionally emits one or more `custom.*` events in the same transaction.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `output` | `any` | No | Previous node's output (`$`) | Final output saved to `job_history.output_json`. |
| `events` | `array` | No | `[]` | Custom events to emit atomically on completion: `[{ "name": "custom.foo", "data": { ... } }]`. |

## Branches & Outputs

`end` is a terminal node and has no outgoing branches.

## Examples

### 1. Save a clean summary as the job's final output

Useful when you want the Jobs & History page to display a concise result instead of the raw output of the last step:

```json
{
  "output": {
    "invoice_id": "{{create_invoice.id}}",
    "provider": "{{create_invoice.provider}}",
    "amount_cents": "{{create_invoice.amount_cents}}"
  }
}
```

### 2. Finish and notify a downstream workflow

```json
{
  "output": {
    "imported": true,
    "ledger_row_id": "{{create_row.id}}"
  },
  "events": [
    {
      "name": "custom.statement_row_ready",
      "data": {
        "row_id": "{{create_row.id}}",
        "amount_cents": "{{create_row.amount_cents}}"
      }
    }
  ]
}
```

## Tips

- You do **not** have to place an `end` node at the end of every branch—any unconnected branch automatically completes the job. Use `end` when you want to shape the final output or emit completion events.
- Event names in `events` must use the `custom.*` prefix (reserved prefixes `system.*`, `finance.*`, `packages.*`, and `tickets.*` are rejected).
- In **Debug** runs, `end` pauses instead of archiving so you can inspect its output and any suppressed events.
