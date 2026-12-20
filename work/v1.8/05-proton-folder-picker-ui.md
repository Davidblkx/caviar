# Task 05: Proton Mail Folder Preset Picker in NodeInspector (#3)

## Dependencies
- None (frontend-only; pairs nicely with Task 03's echoed `folder` output on `proton_mail_reader`).

## Goal
Make selecting common Proton Mail Bridge folders (especially `All Mail`) a one-click dropdown in Studio's `NodeInspector` for both `proton_mail_reader` and `proton_mail_download`, while still supporting custom folders/labels (`Folders/...`, `Labels/...`) and template expressions (`{{reader.folder}}`).

## Implementation Details

### `web/src/features/workflows/components/NodeInspector.tsx`
1. Define the standard Proton Mail Bridge IMAP folder presets:
   ```ts
   const PROTON_FOLDERS = [
     { value: "INBOX", label: "INBOX (default)" },
     { value: "All Mail", label: "All Mail" },
     { value: "Archive", label: "Archive" },
     { value: "Sent", label: "Sent" },
     { value: "Starred", label: "Starred" },
     { value: "Drafts", label: "Drafts" },
     { value: "Spam", label: "Spam" },
     { value: "Trash", label: "Trash" },
   ] as const;
   const PROTON_FOLDER_SET = new Set<string>(PROTON_FOLDERS.map((f) => f.value));
   ```
2. In `NodeInspector`'s `entry.inputs.map((field) => ...)`, add a branch for `(entry.key === "proton_mail_reader" || entry.key === "proton_mail_download") && field.name === "folder"`:
   - Wrap in `<StructuredOrRaw key={`${node.id}:folder`} field={field} value={node.data.input.folder} onChange={(v) => setInput("folder", v)} scope={scope} hint="Proton Bridge IMAP folder">`.
   - Render a small `<ProtonFolderPicker value={...} onChange={...} scope={scope} />` helper component:
     - Let `raw = typeof value === "string" ? value : ""`.
     - If `raw === ""` → select value is `"INBOX"` (selecting `"INBOX"` clears the override with `undefined`, matching the backend default `"INBOX"`).
     - If `PROTON_FOLDER_SET.has(raw)` → select value is `raw`.
     - Otherwise (any custom folder like `Folders/Work`, `Labels/Receipts`, or a `{{...}}` template) → select value is `"__custom__"`, and render an `<ExpressionInput />` (or `inputClass` + variable picker) right below the `<select>` so the user can type a custom folder/label or pick `{{reader.folder}}`!
     - Selecting `"__custom__"` from the dropdown focuses/reveals the custom input (preserving existing custom value or starting blank with placeholder `"Folders/Work, Labels/Receipts, or {{reader.folder}}"`).
     - Selecting a preset (e.g. `"All Mail"`) immediately commits `"All Mail"` (or `undefined` for `"INBOX"`).

### Docs
- Update `docs/nodes/proton_mail_download.md` (and `docs/nodes/proton_mail_reader.md` if needed) to note that `proton_mail_reader` outputs `folder` so `proton_mail_download` can pass `"folder": "{{reader.folder}}"`.

---

## Verification

```bash
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / browser verification:
1. Select a `proton_mail_reader` node → `folder` shows a dropdown defaulting to `INBOX (default)` with `All Mail` right below it.
2. Pick `All Mail` → saves `"All Mail"` in `node.data.input.folder`.
3. Pick `Custom folder / label…` → reveals input; typing `Folders/Invoices` or picking `{{reader.folder}}` works and persists.
4. Select a `proton_mail_download` node → same `folder` picker appears and works identically.
5. Switch to `raw JSON` via `StructuredOrRaw` toggle → raw string/template editor works as before.
