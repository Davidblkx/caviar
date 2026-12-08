# File upload (`file_upload`)

Pauses the job and asks a person in **Action Needed** to upload one or more files (such as a bank statement CSV or PDF invoice) directly into the job workspace. Emits `system.job.waiting_user`.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `title` | `string` | Yes | — | Prompt title on the Action Needed card. |
| `message` | `string` | Yes | — | What file(s) the person should upload. |
| `links` | `array` | No | `[]` | Helpful links (e.g. direct link to your bank's export page): `[{ "label": "...", "url": "https://..." }]`. |
| `accepted_extensions` | `array` | No | `[]` (any) | Allowed file extensions, e.g. `[".csv"]` or `[".pdf", ".png"]`. Leading dots are optional (`"pdf"` is treated as `".pdf"`). |
| `allow_multiple` | `bool` | No | `false` | Set `true` to allow uploading more than one file. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `uploaded` | Uploaded | Valid file(s) uploaded into workspace | `{ "files": [{ "filename": "statement.csv", "rel_path": "uploads/statement.csv", "size_bytes": 12480 }] }` |
| `cancelled` | Cancelled | Person cancelled the prompt | `{}` |

## Examples

### 1. Monthly bank CSV import prompt (triggered by cron)

Run on the 1st of every month to remind you to export your bank statement and feed it straight into `csv_reader`:

```json
{
  "title": "Upload monthly bank CSV",
  "message": "Export last month's transactions as CSV and drop the file here.",
  "links": [
    {
      "label": "Open online banking",
      "url": "https://bank.example.com"
    }
  ],
  "accepted_extensions": [".csv"],
  "allow_multiple": false
}
```

Wire `uploaded` → `csv_reader` with `file: "{{$files.0.rel_path}}"` (or leave `file` blank—`csv_reader` automatically picks the first `.csv` in the workspace).

### 2. Multi-PDF invoice drop

```json
{
  "title": "Upload receipts to archive",
  "message": "Drop one or more PDF invoices.",
  "accepted_extensions": [".pdf"],
  "allow_multiple": true
}
```

Wire `uploaded` → `pdf_reader` (leave `files` blank to read all workspace PDFs) → `backup` (`files: "all"`).

## Tips

- You can also upload files right when starting a **Manual Run** or **Debug Run**—those arrive in `$input.files` without needing a `file_upload` pause step.
- In Studio **Debug** runs, the file dropzone renders inline inside the Debug panel.
