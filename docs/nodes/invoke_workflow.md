# Invoke workflow (`invoke_workflow`)

Runs **another workflow once**, as a durable sub-job, waits for it to finish and continues with its output. Use it to share steps between workflows (extract an invoice, ask for an approval, notify someone). To run a workflow once per element of an array, use [For each](for_each.md).

How it runs:

1. The step starts one child job (`trigger_kind: sub_job`) and the parent job waits in **`waiting_children`**. The child runs like any job: it retries, waits for people (Action Needed), sleeps, and survives restarts.
2. When the child completes, the parent continues along `ok` with the child's output.
3. The child shares the parent's `correlation_id`, runs one level deeper (`engine.max_event_depth` in Settings → Engine bounds the nesting, 5 by default), and cannot start a workflow already in its chain: `A → A` and `A → B → A` fail the step instead of looping.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `workflow_id` | `string` | Yes | — | The workflow to run (pick it in the Studio). It may be inactive: sub-workflows usually have no trigger of their own. |
| `input` | `any` | No | `{}` | The sub-workflow's `$input`, passed as is: a map, a list or a single value. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Done | The sub-workflow completed | `{ "output": <its final output>, "job_id": "…" }` |

`output` is the value of the sub-workflow's last node; end it with an [End](end.md) node to choose that value.

If the sub-workflow fails or is cancelled, the step fails with `sub-workflow failed: <error>` (or `sub-workflow cancelled: …`): wire `on_error` to handle it. The failed attempt in the job's trace keeps the child's `job_id`.

## Examples

### 1. Reuse an extraction workflow

Sub-workflow **Extract invoice** (`proton_mail_download` → `pdf_reader` → `gemini` → `end`), called for a message found by the parent:

```json
{
  "workflow_id": "<Extract invoice id>",
  "input": { "uid": "{{$input.uid}}", "from": "{{$input.from}}" }
}
```

Then use `{{extract.output.amount}}`, with `extract` the id of this step.

### 2. Ask for an approval defined once

```json
{
  "workflow_id": "<Approve payment id>",
  "input": { "provider": "{{invoice.provider}}", "amount_cents": "{{invoice.amount_cents}}" }
}
```

## In the Studio and Jobs pages

- **Studio**: `workflow_id` is a dropdown of your workflows (the one being edited is left out), with an *Open sub-workflow* link (a new Studio tab) and the input type the workflow expects, if it has one. Switch to *raw JSON* to use a template.
- **Jobs**: a waiting parent shows **Waiting for sub-jobs**; its page has a **Sub-jobs** tab linking to the child.

## Tips & Gotchas

- **Cancelling** a waiting parent cancels its child.
- **Retrying** a failed `invoke_workflow` step starts a new child job.
- **Workspaces are separate**: files in the parent's job workspace are not visible to the child. Store them with [Backup](backup.md) and pass the file ids.
- **Debug runs**: the child runs as a normal job (it is not paused at breakpoints and its side effects are real).
