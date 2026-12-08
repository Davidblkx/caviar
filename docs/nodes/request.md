# HTTP request (`request`)

Calls any `http://` or `https://` endpoint with custom method, headers, query parameters, and body. Routes `2xx` responses to `ok` and non-`2xx` HTTP statuses to `http_error` (network/timeout errors are retried automatically).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `method` | `string` | No | `"GET"` | HTTP verb (`"GET"`, `"POST"`, `"PUT"`, `"PATCH"`, `"DELETE"`, …). |
| `url` | `string` | Yes | — | Full `http://` or `https://` URL. |
| `headers` | `map` | No | `{}` | Key-value request headers (`null` values are omitted). |
| `query` | `map` | No | `{}` | URL query parameters (`null` values are omitted). |
| `body` | `any` | No | None | Maps and arrays are serialized as `application/json`; strings/primitives are sent as raw body text. |
| `timeout_secs` | `int` | No | `30` | Request timeout in seconds (`1`–`600`). |
| `parse_json` | `bool` | No | `true` | Attempt to parse the response into `body` as JSON (falls back to raw text if not valid JSON). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Success | HTTP status `200`–`299` | `{ "status": 200, "headers": { "content-type": "application/json" }, "body": { ... }, "text": "{...}" }` |
| `http_error` | HTTP error | Any non-`2xx` status (4xx/5xx) | Same shape: `{ "status": 404, "headers": { ... }, "body": ..., "text": "..." }` |

> Response header names are always lowercase.

## Examples

### 1. Poll a carrier tracking API (`GET` + query + headers)

```json
{
  "method": "GET",
  "url": "https://api.carrier.example/v1/shipments",
  "headers": {
    "Authorization": "Bearer my-api-token",
    "Accept": "application/json"
  },
  "query": {
    "tracking_number": "{{$tracking_id}}"
  },
  "timeout_secs": 15
}
```

Then reference `{{$body.status}}` or `{{$body.events.0.location}}` downstream.

### 2. Trigger a webhook (`POST` JSON body)

```json
{
  "method": "POST",
  "url": "https://hooks.example.com/notify",
  "body": {
    "event": "invoice_paid",
    "provider": "{{$provider}}",
    "amount_cents": "{{$amount_cents}}"
  }
}
```

### 3. Fetch a plain-text or HTML page (`parse_json: false`)

```json
{
  "method": "GET",
  "url": "https://status.example.com/health.txt",
  "parse_json": false
}
```

## Tips & Gotchas

- **Non-2xx responses do not fail the job**: they route to `http_error`, letting you inspect `{{$status}}` and `{{$text}}` or notify yourself. Network errors and timeouts use the `default_network` retry policy (3 retries: 30s, 60s, 120s).
- **Discovering response JSON shape**: Set a breakpoint on `request` and run **Debug** to browse `body` in the Output JSON tree and click-to-copy any path.
