# Node: `ev_invoice_extractor`

Parses `*.pdf.json` outputs produced by `pdf_parser` using configurable regular expressions to extract EV charging invoice totals (plus optional energy in kWh and date) and writes `message.json`.

## Inputs

- All `*.pdf.json` files in `<data_dir>/workspace/<job_id>/` (scanned in lexicographical order until `amount_regex` matches).

## Outputs

Writes `message.json` atomically:

```json
{
  "format": "html",
  "text": "⚡ <b>EV Charging Invoice</b>\nAmount: <b>14.75 EUR</b>\nEnergy: 32.50 kWh\nDate: 2026-12-05",
  "summary": {
    "source_file": "charge_invoice.pdf",
    "amount": "14.75",
    "currency": "EUR",
    "kwh": "32.50",
    "invoice_date": "2026-12-05"
  }
}
```

European comma decimals (e.g. `14,75`) are normalized to dot notation (`14.75`), and dynamic text is HTML-escaped.

## Configuration (`[nodes.ev_invoice_extractor]`)

| Key | Default | Description |
| :--- | :--- | :--- |
| `amount_regex` | `(?i)total[^\d]*(\d+[.,]\d{2})` | Required regex; capture group `1` extracts the total amount |
| `kwh_regex` | `(?i)(\d+[.,]\d{1,3})\s*kWh` | Optional regex; capture group `1` extracts charged kWh |
| `date_regex` | `(\d{4}-\d{2}-\d{2}\|\d{2}[/-]\d{2}[/-]\d{4})` | Optional regex; capture group `1` extracts invoice date |
| `currency` | `"EUR"` | Currency code appended to the formatted amount |

## Failure & Retry Semantics

- Missing `*.pdf.json` files or no match for `amount_regex` return `NodeOutcome::FailPermanent`.
- The job transitions to `dead_letter` and its workspace (including `<name>.pdf.json`) is preserved so you can inspect the extracted text, adjust the regex, and click **Retry**.
