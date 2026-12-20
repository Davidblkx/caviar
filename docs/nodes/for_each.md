# For each (`for_each`)

Runs a **sub-workflow once per element** of an array, as durable child jobs, then continues with their outputs collected in order. Use it when each element needs several steps (an LLM call, a person's approval, an invoice to create). For simple list work in one expression, the [array helpers](../templates-and-expressions.md#array-helpers) (`map`, `filter`, `sum`, …) are lighter.

How it runs:

1. The step starts one child job per element (`trigger_kind: sub_job`) and the parent job waits in **`waiting_children`**. Children run like any job: they retry, wait for people (Action Needed), sleep, and survive restarts.
2. When every child has finished (completed, failed or cancelled), the parent continues along `ok` with `results` in element order.
3. Children share the parent's `correlation_id`, run one level deeper (`engine.max_event_depth` bounds the nesting), and cannot start a workflow already in their chain: `A → A` and `A → B → A` fail the step instead of looping.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `items` | `array` | Yes | — | Elements to iterate over, e.g. `{{find.invoices}}`. |
| `workflow_id` | `string` | Yes | — | The sub-workflow run per element (pick it in the Studio). It may be inactive: sub-workflows usually have no trigger of their own. |
| `item_field` | `string` | No | — | Wraps each element as `{ <item_field>: element, index, total, ...context }`. |
| `context` | `map` | No | — | Extra fields merged into every child's `$input` (an element's own keys win). |
| `on_item_error` | `string` | No | `fail_fast` | `fail_fast`: the first failed child cancels the others and fails the step. `collect_all`: wait for all; failed children give `null` results and `errors` entries. |

### The child's `$input`

| Element | Without `item_field` | With `item_field: "invoice"` |
|---|---|---|
| a map `{ "id": 7 }` | `{ "id": 7, ...context }` | `{ "invoice": { "id": 7 }, "index": 0, "total": 3, ...context }` |
| anything else `"a"` | `{ "item": "a", "index": 0, "total": 3, ...context }` | `{ "invoice": "a", "index": 0, "total": 3, ...context }` |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Done | Every child finished (with `fail_fast`: and none failed) | `{ "results": [ ... ], "errors": [ { "index": 1, "job_id": "…", "error": "…" } ], "total": 3, "succeeded": 2, "failed": 1 }` |

Each entry of `results` is the child job's final output (the value of its last node), or `null` for a failed child.

With `fail_fast`, a failure fails the step with `child job #<index> failed: <error>`: wire `on_error` to handle it.

## Examples

### 1. Ask for approval of each overdue invoice

Sub-workflow **Approve invoice** (`await_validation` → `finance_update_invoice`), then in the parent:

```json
{
  "items": "{{find_overdue.invoices}}",
  "workflow_id": "<Approve invoice id>",
  "item_field": "invoice",
  "on_item_error": "collect_all"
}
```

Each child gets `{{$input.invoice.id}}`; the parent continues once every approval was answered, with `{{each.succeeded}}` / `{{each.failed}}` for a summary.

### 2. Extract fields from every attachment with an LLM

```json
{
  "items": "{{download.files}}",
  "workflow_id": "<Extract invoice id>",
  "context": { "provider_hint": "{{$input.from}}" }
}
```

### 3. Pair with Complex Types

Give the sub-workflow an **Input type** (Workflow settings → Input type), e.g. `InvoiceItem` with `label: string*`, `cents: integer*`. Then:

- the Studio's sub-workflow picker shows it as `Process item (InvoiceItem)`;
- inside the sub-workflow, the `{ } Var` picker offers `{{$input.label}}` and `{{$input.cents}}`;
- a manual run of the sub-workflow on its own gets a typed form, handy to test one element.

In the parent, map the elements to that shape first (with `transform` and `map`), or let an LLM node with the same output type produce them:

```json
{
  "items": "{{extract.parsed.items}}",
  "workflow_id": "<Process item id>"
}
```

## In the Studio and Jobs pages

- **Studio**: `workflow_id` is a dropdown of your workflows (the one being edited is left out), with an *Open sub-workflow* link (a new Studio tab); `on_item_error` is a dropdown too. Both have a *raw JSON* switch, e.g. to use a template.
- **Jobs**: a waiting parent shows **Waiting for sub-jobs**; its page has a **Sub-jobs** tab with progress (`3 / 5 completed · 0 failed`) and a row per element linking to each child. Child jobs carry a **Sub-job #n** badge in the lists and link back to their parent.

## Tips & Gotchas

- **Cancelling** a waiting parent cancels its children. A child cancelled by hand counts as failed for the error policy.
- **Retrying**: a failed child in the dead-letter queue can be retried while the parent still waits (`collect_all`). Retrying a failed `for_each` step starts a fresh batch of children.
- **Debug runs**: children run as normal jobs (they are not paused at breakpoints and their side effects are real).
- **Order**: children may run in any order; `results` is always in element order.
