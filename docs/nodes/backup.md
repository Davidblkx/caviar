# Backup (`backup`)

Copies files from the job's temporary workspace into Caviar's permanent file storage (`data/files/`) and returns their UUIDs (`file_ids`). Because workspaces are deleted once a job finishes, run `backup` whenever you want to keep PDFs, receipts, or CSVs permanently (and attach them to invoices).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `files` | `string` or `array` | No | `"all"` | `"all"` (every file in workspace except derived `*.pdf.json` and `*.tmp*`), a single workspace path string, or an array of workspace paths. |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Stored | Files copied to permanent storage | `{ "file_ids": ["0196..."], "files": [{ "id": "0196...", "filename": "fatura.pdf", "size_bytes": 84120, "sha256": "..." }] }` |

## Examples

### 1. Archive all downloaded PDFs and attach them to an invoice

Right after `proton_mail_download` (and `pdf_reader`):

```json
{
  "files": "all"
}
```

Then in `finance_create_invoice`, pass:

```json
{
  "file_ids": "{{backup.file_ids}}"
}
```

Because `backup` skips `*.pdf.json` automatically, only the original PDF(s) are archived.

### 2. Archive one specific uploaded file

```json
{
  "files": "{{$input.files.0.rel_path}}"
}
```

### 3. Archive an explicit list of paths

```json
{
  "files": ["fatura.pdf", "receipt.png"]
}
```

## Tips

- Stored files can be previewed and downloaded directly from the Invoice drawer in the Finance UI or via `GET /api/v1/files/{id}`.
- Each stored file computes its `sha256` checksum, returned in `files[].sha256`.
