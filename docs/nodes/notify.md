# Notify (`notify`)

Saves a notification in Caviar's inbox and wakes up the phones paired with the [Android app](../android.md), which then fetch and show it.

There is nothing to configure in **Settings**: phones register themselves when they are paired.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `title` | `string` | Yes | — | Notification title, up to 200 characters (supports `{{ ... }}` templates). |
| `body` | `string` | Yes | — | Message text, up to 4000 characters. |
| `severity` | `string` | No | `"info"` | `"info"`, `"warning"`, `"error"` or `"action"` (someone has to do something). |
| `link_type` | `string` | No | — | What tapping the notification opens: `"job"`, `"invoice"`, `"package"` or `"event"`. |
| `link_id` | `string` | No | The running job, when `link_type` is `"job"` | UUID of the record to open. Required for the other link types. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Sent | The notification was saved, whether or not a phone could be reached | `{ "notification_id": "0193…", "delivered_count": 1, "failed_count": 0 }` |

`delivered_count` and `failed_count` count the push endpoints that accepted or refused the wake-up ping.

## Examples

### 1. Ask for approval on the phone

Put `notify` right before an [`await_validation`](await_validation.md) node. Tapping the notification opens the approval prompt of this job:

```json
{
  "title": "Approve {{$provider}} invoice",
  "body": "Due {{$due_date}}",
  "severity": "action",
  "link_type": "job"
}
```

### 2. Announce a recorded invoice

After `finance_create_invoice`:

```json
{
  "title": "New invoice from {{$provider}}",
  "body": "Due {{$due_date}}",
  "link_type": "invoice",
  "link_id": "{{$id}}"
}
```

## Tips & Gotchas

- **Privacy**: Push servers are often run by third parties, so the ping only says `{"type":"wake","notification_id":"…"}`. The title and text stay on your server until the app fetches them with its API token. The ping is also encrypted for devices that registered encryption keys, as the Android app does.
- **It never fails because of a phone**: With no registered phone, or when pushing fails, the notification is still in the inbox and the workflow continues. Only invalid inputs fail the step.
- **Dead endpoints clean themselves up**: A device whose push server answers `404` or `410` is forgotten. The app registers again the next time it opens.
- **No retries by default**: Running the node again saves a second notification.
