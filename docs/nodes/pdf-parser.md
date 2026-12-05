# Node: `pdf_parser`

Generic node that extracts plain text from every `*.pdf` file in the job workspace into structured `<filename>.pdf.json` files using `pdftotext -layout` (from `poppler-utils`).

## Inputs

- All top-level `*.pdf` files in `<data_dir>/workspace/<job_id>/`.

## Outputs

For each `<name>.pdf`, writes `<name>.pdf.json` atomically:

```json
{
  "source_file": "invoice.pdf",
  "page_count": 1,
  "full_text": "EV Charge Network Invoice\nTotal Paid: 12.45 EUR",
  "pages": [
    {
      "page": 1,
      "text": "EV Charge Network Invoice\nTotal Paid: 12.45 EUR"
    }
  ]
}
```

## Configuration (`[nodes.pdf_parser]`)

| Key | Default | Description |
| :--- | :--- | :--- |
| `pdftotext_bin` | `"pdftotext"` | Path or binary name for Poppler's `pdftotext` utility |

## Prerequisites

`poppler-utils` must be installed on the host or Docker image (`apt-get install poppler-utils`).

## Failure & Retry Semantics

- Missing `*.pdf` files, missing `pdftotext` binary, or non-zero exit code from `pdftotext` return `NodeOutcome::FailPermanent`, moving the job to `dead_letter` while preserving the workspace for inspection.
- Idempotent on retry: re-running overwrites `<name>.pdf.json` atomically.
