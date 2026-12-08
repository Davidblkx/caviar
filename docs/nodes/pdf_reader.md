# PDF reader (`pdf_reader`)

Extracts layout-preserved UTF-8 text from PDFs in the job workspace using `pdftotext -layout`. For each PDF it also writes a `<file>.pdf.json` sibling file containing per-page text, and outputs the concatenated `full_text` ready to send to `openrouter`.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `files` | `array` (or `string`) | No | Every `*.pdf` in workspace | Specific workspace relative path(s) to read (e.g. `["fatura.pdf"]` or `"uploads/bill.pdf"`). If omitted or empty, reads all `.pdf` files in the workspace. |
| `fail_if_empty` | `bool` | No | `false` | When `true`, fails the step if no PDF exists instead of taking the `empty` branch. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Read | At least one PDF was extracted | `{ "files": [{ "source_file": "fatura.pdf", "json_file": "fatura.pdf.json", "page_count": 2 }], "full_text": "...", "count": 1 }` |
| `empty` | No PDF | Workspace had no PDF (and `fail_if_empty: false`) | `{ "files": [], "full_text": "", "count": 0 }` |

## Examples

### 1. Read all PDFs downloaded by `proton_mail_download`

Leave inputs empty—`pdf_reader` automatically discovers every `.pdf` in the workspace:

```json
{}
```

Wire `ok` → `openrouter` and reference `{{$full_text}}` in the LLM prompt.

### 2. Read a specific uploaded PDF and fail if missing

After a manual run or `file_upload` node:

```json
{
  "files": ["{{$files.0.rel_path}}"],
  "fail_if_empty": true
}
```

## Tips & Gotchas

- **Scanned image PDFs**: `pdftotext` extracts embedded text layers; image-only scans without OCR will yield empty `full_text`.
- **Backup skips derived JSON**: The `<name>.pdf.json` files created by `pdf_reader` are automatically excluded when [`backup`](backup.md) runs with `files: "all"`.
- **Large multi-page PDFs**: Pair with `max_input_chars` on [`openrouter`](openrouter.md) if you want to cap token usage on long documents.
