# M2.4 — Built-in IO & External Integration Nodes

## Goal
Implement the 8 **IO & External** nodes (`proton_mail_reader`, `proton_mail_download`, `pdf_reader`, `csv_reader`, `backup`, `openrouter`, `telegram`, `request`) in `caviar-nodes` with proper hot-reloadable config reads, retry semantics, and `wiremock` / fixture tests.

## Prerequisites
- M1.6 (and M2.3 for `caviar-nodes` layout)

## Files to Create / Modify
- **Modify**: `Cargo.toml` (add `csv = "1"` if needed for `csv_reader`), `crates/caviar-nodes/Cargo.toml`, `crates/caviar-nodes/src/lib.rs`
- **Create**:
  - `crates/caviar-nodes/src/proton.rs` (`proton_mail_reader`, `proton_mail_download`)
  - `crates/caviar-nodes/src/files.rs` (`pdf_reader`, `csv_reader`, `backup`)
  - `crates/caviar-nodes/src/external.rs` (`openrouter`, `telegram`, `request`)
  - `crates/caviar-nodes/tests/io_external_nodes.rs`

## Detailed Specification

1. **Proton Mail Nodes (`crates/caviar-nodes/src/proton.rs`)**:
   Read live `nodes.proton.sidecar_url` and `nodes.proton.sidecar_token` from `ctx.config`. Attach `x-sidecar-token` header when non-empty. Default retry policy: `RetryPolicy::default_network()`.
   - **`proton_mail_reader`**:
     - Inputs: `folder` (`String`, default `"INBOX"`), `lookback_hours` (`Int`, default `24`), `sender_filter` (`String`, default `""`), `subject_contains` (`String`, default `""`), `require_pdf` (`Bool`, default `false`).
     - Calls `POST <sidecar_url>/messages/search`.
     - Error handling:
       - `401 Unauthorized` → emit `system.proton.auth_error` event + return `NodeOutcome::Fail` (don't retry auth errors!).
       - Network / `5xx` → `NodeOutcome::Retry`.
     - Branches: `ok` (`{ uid_validity, messages: Array, count: Int }`), `empty` (`{ uid_validity, messages: [], count: 0 }`).
   - **`proton_mail_download`**:
     - Inputs: `folder` (`String`, default `"INBOX"`), `uid` (`Int`, required), `attachment_indices` (`Array<Int>`, optional), `all` (`Bool`, default `true`), `extensions` (`Array<String>`, optional filter like `[".pdf"]`, applied when metadata or filename is available).
     - Calls `GET <sidecar_url>/messages/{uid}/attachments/{index}?folder={folder}` for each requested index (when `all == true` and `attachment_indices` omitted, accepts optional `attachments` metadata array from `proton_mail_reader` to know indices + filenames!).
     - Saves each file atomically into `ctx.workspace` (sanitized filename, disambiguating duplicates).
     - Branches: `ok` (`{ files: Array<{ filename, rel_path, content_type, size_bytes }>, count: Int }`).

2. **Workspace File Nodes (`crates/caviar-nodes/src/files.rs`)**:
   - **`pdf_reader`**:
     - Inputs: `files` (`Array<String>`, optional — if omitted or empty, scans all `*.pdf` in `ctx.workspace`), `fail_if_empty` (`Bool`, default `false`).
     - Executes `pdftotext -layout <abs_pdf_path> -` via `tokio::process::Command` behind an internal `PdfTextExtractor` trait (so unit tests can inject a mock extractor AND test the real `pdftotext` binary when present).
     - Splits pages on form-feed `\x0c`, writes `<name>.pdf.json` into `ctx.workspace` with `{ source_file, page_count, full_text, pages: [{ page, text }] }`.
     - Branches: `ok` (`{ files: Array, full_text: String (concatenated), count: Int }`), `empty`.
   - **`csv_reader`**:
     - Inputs: `file` (`String`, optional — if omitted, picks first `*.csv` in `ctx.workspace`), `delimiter` (`String`, default `","`, supports `";"` / `"\t"`), `has_headers` (`Bool`, default `true`), `skip_rows` (`Int`, default `0`).
     - Parses CSV using the `csv` crate (handles quoted fields, escaped quotes, UTF-8 BOM stripping!).
     - Branches: `ok` (`{ headers: Array<String>, rows: Array<Map>, count: Int }`), `empty`.
   - **`backup`**:
     - Inputs: `files` (`Any`, optional — `"all"`, a single filename string, or `Array<String>`; defaults to `"all"` excluding `*.pdf.json` / `*.tmp*` unless explicitly listed).
     - Uses `StoredFileService::copy_from_workspace` for each file.
     - Branches: `ok` (`{ file_ids: Array<String>, files: Array<{ id, filename, size_bytes, sha256 }> }`).

3. **External Nodes (`crates/caviar-nodes/src/external.rs`)**:
   Default retry policy: `RetryPolicy::default_network()`.
   - **`openrouter`**:
     - Reads live `nodes.openrouter.api_key`, `nodes.openrouter.base_url`, `nodes.openrouter.default_model`. Fails permanently if `api_key` is empty.
     - Inputs: `prompt` (`String`, required), `system_prompt` (`String`, optional), `model` (`String`, optional — falls back to config default), `expect_json` (`Bool`, default `false`), `temperature` (`Float`, optional), `max_input_chars` (`Int`, optional truncation safeguard).
     - Calls `POST <base_url>/chat/completions`. When `expect_json == true`, strips markdown code fences (` ```json ... ``` `) if present and parses JSON into `RRValue` under `parsed` (returning `Retry` or `Fail` on invalid JSON).
     - HTTP `429` / `5xx` / timeout → `Retry`; `400` / `401` / `402` / `403` → `Fail`.
     - Branches: `ok` (`{ text: String, parsed?: Any, model: String, usage?: Map }`).
   - **`telegram`**:
     - Reads live `nodes.telegram.bot_token`, `nodes.telegram.default_chat_id`.
     - Inputs: `text` (`String`, required), `chat_id` (`String`, optional — falls back to config default), `parse_mode` (`String`, default `"HTML"`).
     - Calls `POST https://api.telegram.org/bot<token>/sendMessage` (allow overriding Telegram API base URL in tests via struct field).
     - HTTP `429` → parses `parameters.retry_after` and returns `NodeOutcome::Retry { after: Some(Duration::from_secs(retry_after)), .. }`.
     - `5xx` / network → `Retry`; `400`/`401`/`403` → `Fail`.
     - Branches: `ok` (`{ message_id: Int }`).
   - **`request`**:
     - Inputs: `method` (`String`, default `"GET"`), `url` (`String`, required), `headers` (`Map`, optional), `query` (`Map`, optional), `body` (`Any`, optional), `timeout_secs` (`Int`, default `30`), `parse_json` (`Bool`, default `true`).
     - Network/timeout errors → `Retry`.
     - HTTP `2xx` → branch `ok` (`{ status: Int, headers: Map, body: Any, text: String }`).
     - Non-`2xx` → branch `http_error` (`{ status: Int, headers: Map, body: Any, text: String }`).

## Edge Cases & Gotchas
- Strip UTF-8 BOM (`\u{feff}`) at the start of bank CSV files — European banks frequently emit BOM-prefixed semicolon CSVs!
- Never log `bot_token` or `api_key` in error strings (sanitize URLs before formatting Telegram errors!).
- Keep `poppler-utils` optional in CI unit tests by mocking `PdfTextExtractor` for unit tests and gating any real `pdftotext` test if binary is absent (or verifying it's available).

## Tests Required
- `io_external_nodes.rs`:
  1. `proton_mail_reader` (mock sidecar via `wiremock`): returns `ok` with messages, `empty` when 0, emits `system.proton.auth_error` on `401`, retries on `503`.
  2. `proton_mail_download`: downloads multiple attachments into workspace, verifies exact bytes.
  3. `pdf_reader`: writes `<name>.pdf.json` with per-page & full text using mock extractor.
  4. `csv_reader`: parses BOM-prefixed `;`-delimited bank CSV with quoted fields into row maps.
  5. `backup`: copies workspace file into `stored_files` and returns `file_ids`.
  6. `openrouter` (`wiremock`): parses fenced JSON when `expect_json = true`, retries on `429`/`500`, fails permanently on `401`.
  7. `telegram` (`wiremock`): sends message, respects `429 parameters.retry_after`, fails permanently on `400`.
  8. `request` (`wiremock`): handles `200` (`ok`), `404` (`http_error`), and custom headers/JSON body.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M2.4** in `work/index.md`.
