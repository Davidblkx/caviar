# Caviar v1.4 Implementation Plan

This folder contains the self-contained implementation tasks for **v1.4: Studio Ergonomics, Null-Safe Expressions, Run Exports & GitHub Issue Reporting**. Each task file is designed to be handed directly to an implementation agent with exact file paths, DTO shapes, architectural decisions, and verification steps.

## Workflow & Branch Rules

- **Work directly from `main`** (one commit per task or logical milestone, matching v1.3).
- Mark each task checkbox (`☐` → `☑`) in the table below as it completes.
- **Keep Implementation Notes up to date**: If during implementation you intentionally deviate from a task spec (e.g., cleaner helper signature, minor UI polish, extra edge case handled, or test adjustment), record a brief bullet in the **Implementation Notes** section below so everything can be reviewed after all tasks are complete.

## Architectural Decisions Locked In

1. **ISO Dates Everywhere**:
   - `formatDate()` renders `YYYY-MM-DD` (plain calendar date strings stay unshifted; full ISO timestamps render in browser local timezone).
   - `formatDateTime()` renders `YYYY-MM-DD HH:mm` (24-hour, browser local timezone).
   - `relativeTime()` (`3m ago`) and native `<input type="date">` inputs remain unchanged.
2. **Mascot Branding**:
   - `assets/favicon.ico` and `assets/caviar-256.png` are copied into `web/public/` (since `deploy/Dockerfile` only copies `web/` into the frontend build stage; `assets/` remains the source master folder).
   - Used as favicon / apple-touch-icon in `web/index.html` and replaces the `Briefcase` SVG icon in both `AppShell.tsx` (`size-6 rounded`) and `LoginPage.tsx` (`size-7 rounded`).
3. **Missing References Default to `null`**:
   - Missing properties, out-of-bounds array indices, unexecuted node references, and missing previous output all resolve to `RRValue::None` (`null`) instead of throwing `MissingReference`.
   - Mixed text templates render `null` as `""` (consistent with existing explicit-null behavior).
   - Operators and built-in functions remain strictly typed on `null` (`==`, `!=`, `??`, `exists()`, `is_empty()` accept `null`), **except `switch` cases**, which stay null-safe (evaluating to `null` or encountering a null-operand type error treats the case as `false`, while genuine non-null type errors still fail).
   - Required node fields without defaults fail cleanly at runtime if their resolved value is `null` or missing.
4. **CodeMirror 6 Modal Editor**:
   - Backend single source of truth: `GET /api/v1/expressions/functions` exposes all 21 built-in `Func` definitions from `expr.rs`; `POST /api/v1/expressions/validate` validates bare expressions, `{{ }}` templates, and JSON templates using Rust's exact parser.
   - Frontend uses **CodeMirror 6** themed with Caviar's CSS variables (`tokens.css`), supporting `expression`, `template`, and `json` modes (with JSON Format/Prettify button).
   - An Expand button sits next to the existing `{} Var` button across Studio's `TextEditor`, `JsonEditor`, `ExpressionInput` (`TransformFieldsEditor`, `AwaitInputFieldsEditor`), and `SwitchCaseEditor`.
   - Variable & function insertion is cursor- and context-aware (bare inside `{{ ... }}` or expression mode, wrapped in `{{ ... }}` outside braces in template mode, `"{{ ... }}"` in JSON mode; functions place the cursor inside `(...)`).
   - Save is allowed with a warning banner for expression/template syntax errors (matching Studio draft editing), but blocked on invalid JSON.
5. **Downloadable Run Export**:
   - Single backend endpoint `GET /api/v1/jobs/{id}/export` works for live jobs, debug runs, and archived history entries, returning `export_version`, `exported_at`, `caviar_version`, job metadata, `workflow_snapshot`, `input`, `output`, `trace`, `results`, and `children` summaries.
   - Automatically recursively redacts secret-like keys (`authorization`, `token`, `password`, `api_key`, `secret`, etc.) before download.
   - Exposed via an **Export JSON** button in both `JobDetailPage` and Studio's `DebugPanel`.
6. **GitHub Issue Reporting**:
   - New `"GitHub"` configuration section in `ConfigStore` (`integrations.github.token` secret PAT, `integrations.github.repo` defaulting to `https://github.com/Davidblkx/caviar` and accepting either full GitHub URL or `owner/repo`, `integrations.github.attachments_branch`, `integrations.github.default_labels`).
   - Sidebar footer gets a permanent **"Report"** button next to the theme toggle; if GitHub isn't configured yet, the modal shows setup instructions + a direct link to `/settings?tab=github`.
   - Modal auto-fills context (route/screen, Caviar version, viewport/UA), supports Title, Kind (`none` / `bug` / `enhancement`), Description, text/JSON attachments (embedded as collapsible `<details>` code blocks, overflowing automatically to follow-up issue comments if >60 KB), optional 1-click **"Attach current run JSON"** when on a Job/History page, and screenshots (file picker, `Ctrl+V` clipboard paste, and browser `getDisplayMedia` capture when available) uploaded to an orphan branch (default `caviar-attachments`) in the target repo via the GitHub Contents/Git Data API.

## SQLite Migration Allocation

None — v1.4 requires no database schema migrations. (GitHub integration settings live in `ConfigStore`'s `<data_folder>/config.json`.)

## Task Execution Order & Dependencies

| # | Task File | Depends On | Area | Done |
|---|---|---|---|---|
| 01 | [01-display-dates.md](./01-display-dates.md) | — | Frontend `formatDate` (`YYYY-MM-DD`) & `formatDateTime` (`YYYY-MM-DD HH:mm`) + layout audit | ☑ |
| 02 | [02-mascot-branding.md](./02-mascot-branding.md) | — | Copy mascot assets to `web/public/`, wire favicon in `index.html`, replace icon in `AppShell` & `LoginPage` | ☑ |
| 03 | [03-missing-values-null-default.md](./03-missing-values-null-default.md) | — | Backend missing references → `null`, null-safe `switch` cases, runtime required-field check | ☑ |
| 04 | [04-expressions-catalog-and-validate-api.md](./04-expressions-catalog-and-validate-api.md) | — | Backend `GET /api/v1/expressions/functions` & `POST /api/v1/expressions/validate` + OpenAPI & hook | ☑ |
| 05 | [05-modal-expression-json-editor.md](./05-modal-expression-json-editor.md) | 04 | Frontend CodeMirror 6 `ExpressionEditorModal` (expression/template/JSON) + Studio Expand buttons | ☑ |
| 06 | [06-download-run-export.md](./06-download-run-export.md) | — | Backend `GET /api/v1/jobs/{id}/export` with secret redaction + Export buttons in `JobDetailPage` & `DebugPanel` | ☑ |
| 07 | [07-github-report-backend.md](./07-github-report-backend.md) | 06 | Backend GitHub config schema, `/api/v1/integrations/github/status` & `/issues` (orphan branch images + text/run attachments) | ☑ |
| 08 | [08-github-report-modal-ui.md](./08-github-report-modal-ui.md) | 07 | Frontend sidebar "Report" button & `ReportIssueModal` (context, file/paste/screen-capture attachments, run JSON attach) | ☑ |

## Implementation Notes (deviations from the task files)

*Implementation agents: add a bullet here whenever you adjust a spec detail, add a helper, or discover an edge case during execution so it can be reviewed once v1.4 is complete.*

- **03**: `InterpolationScope::resolve` now returns `RRValue` directly, as it can no longer fail. Both `MissingReference` variants and the unused `Reference.source` are gone. Type errors in expressions say `null` instead of `none`.
- **03**: In a `switch`, `$missing != "x"` is now `true` (it used to be false because the reference was missing). `docs/nodes/switch.md` mentions it.
- **04**: `Func::parse` looks names up in the catalog table, so an undocumented function cannot be called at all.
- **04**: The parser now rejects expressions nested deeper than 64 levels or longer than 10,000 tokens. Before this, a huge input could overflow the stack and abort the server, and the live validation endpoint makes that easier to reach.
- **04**: `pos` counts Unicode characters. Errors inside `{{ }}` have no `pos`, as specified.
- **05**: A shared `ExpandEditorButton` opens the modal. It loads CodeMirror (about 340 KB of JS) only on first use, and renders in `<body>` because the inspector can be a floating pane.
- **05**: Inside a JSON string, variables follow the template rule too (bare inside `{{ }}`), and quotes in references such as `node."odd key"` are escaped. Wrapping a selected `{{$x}}` in a function drops the inner braces.
- **05**: Ctrl+S in the editor saves the field like Ctrl+Enter does. Otherwise the Studio would have saved the workflow without the edit.
- **05**: Opening a switch case written as `{{ expr }}` shows the bare expression, as the engine ignores those braces.
- **06**: `RunExportMetaDto.status` is a string, not `JobStatus`, because archived runs can be `completed` or `cancelled`. `output` is only present for archived runs.
- **06**: The code lives in the new `run_export.rs` instead of the already long `jobs_api.rs`.
- **06**: Redaction goes further than the spec, since these files end up in GitHub issues. It also covers `last_error`, JSON inside strings (the raw `text` of HTTP responses), secrets in URL queries, `user:password@` URLs and Telegram bot tokens. Node ids that look like secrets (`get_token`) are kept. It is still pattern-based, so a secret in an ordinary field is not caught.
- **07**: The response has an extra optional `warning`, set when the issue was created but an overflow comment failed. Returning an error there would invite a retry and a duplicate issue.
- **07**: Refusals by GitHub become `422` (`github_rejected`), never `401`, so the UI does not sign the user out. Network problems and GitHub `5xx` are `502`. A successful report returns `201`.
- **07**: Text over 58,000 characters is cut and always goes to a comment, so it does not bury the report. The description is limited to 50,000 characters.
- **07**: With base64 overhead, the 20 MB request limit allows about 14 MB of images in total, less than 5 images of 5 MB.
- **08**: The modal limits images to 13 MB in total because of the request limit above. Closing it with unsent text or files asks for confirmation, and it hides itself while the screen is captured.
- **08**: A paste that holds both plain text and an image (as some office apps produce) pastes the text. Only a paste without plain text is attached as an image.
- **08**: The form says that a report to a public repository is public, and that only run fields named like secrets are redacted.

## Standard Verification Checklist (Every Task)

Every task must pass before being considered complete:

```bash
# Backend checks (Rust Edition 2024, unsafe_code = "forbid")
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Whenever API DTOs or routes change:
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api

# Frontend checks (whenever web/ files change):
cd web && npm run typecheck && npm run lint && npm run build
```
