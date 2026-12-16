# Task 08: GitHub Report Sidebar Button & Modal UI

## Dependencies
- Task 07 (`GET /api/v1/integrations/github/status`, `POST /api/v1/integrations/github/issues`).

## Goal
Add a permanent **"Report"** button to the sidebar footer (next to the theme toggle) that opens a `ReportIssueModal` where users can file GitHub issues directly from anywhere in Caviar—with pre-filled screen/environment context, optional 1-click attachment of the current workflow run JSON when viewing a job, text/JSON file attachments, and screenshots (file picker, `Ctrl+V` clipboard paste, or browser screen capture).

---

## Part 1: Sidebar Footer Button (`web/src/components/AppShell.tsx`)

1. Import `Flag` (or `MessageSquarePlus`) from `lucide-react` and `ReportIssueModal` from `../features/github/ReportIssueModal.tsx`.
2. Add `[reportOpen, setReportOpen] = useState(false)` in `AppShell`.
3. In the sidebar footer (`div.flex.flex-col.gap-0.5.border-t.border-subtle.p-2`, around line 126), place the **"Report"** `SidebarButton` right next to the theme toggle button:
   ```tsx
   <SidebarButton icon={Flag} label="Report" collapsed={collapsed} onClick={() => setReportOpen(true)} />
   <SidebarButton icon={ThemeIcon} label={themeLabel} collapsed={collapsed} onClick={cycleTheme} />
   ```
4. Render `{reportOpen && <ReportIssueModal onClose={() => setReportOpen(false)} />}` inside `AppShell`.

---

## Part 2: `ReportIssueModal.tsx` (`web/src/features/github/ReportIssueModal.tsx`)

Create `web/src/features/github/ReportIssueModal.tsx` using the shared `Modal` (`web/src/components/ui.tsx`, `width="max-w-2xl"`).

### 1. Configuration Check (`GET /api/v1/integrations/github/status`)
- Fetch status via React Query (`queryKey: ["integrations", "github", "status"]`).
- While loading: show `<Spinner />`.
- **If `!status.configured`**:
  - Show a clean setup prompt explaining what's needed:
    - Set **Personal access token** (fine-grained PAT with **Issues: Read & write**; add **Contents: Read & write** for screenshot uploads) in Settings (Repository defaults to `https://github.com/Davidblkx/caviar` and can be changed there too).
  - Provide a primary button **"Open GitHub Settings"** that closes the modal and navigates to `/settings?tab=github`.
- **If `status.configured`**: render the report form (and show the target repo pill, e.g. `owner/repo`, in the header/subtitle).

### 2. Pre-filled Context & Current Run Detection
- Use `useLocation()` from `react-router-dom`:
  - `screen`: `${location.pathname}${location.search}` (e.g. `/jobs/019...`, `/workflows/019...`, `/packages`).
  - Detect current job/history ID from route:
    ```ts
    const jobMatch = /^\/(?:jobs|history)\/([0-9a-f-]{36})$/i.exec(location.pathname);
    const currentJobId = jobMatch?.[1] ?? null;
    ```
  - Capture `viewport`: `${window.innerWidth}x${window.innerHeight}` and `user_agent`: `navigator.userAgent`.
- Display a compact read-only **Context** preview box showing `Screen` (and `Repository`), so the user knows what metadata will be included.
- If `currentJobId` is present, show a convenient checkbox (checked or unchecked by default—unchecked by default so users consciously opt in to sharing run data, or clearly labeled):
  - `"Attach current workflow run JSON (secrets automatically redacted)"` → sends `attach_job_id: currentJobId`.

### 3. Form Fields
- **Title** (`required`, text input, `autoFocus`, placeholder `"Short summary of the bug or feature request"`).
- **Kind** (segmented buttons or `<select>`):
  - `None` (`"none"`, no extra label—just default labels)
  - `Bug` (`"bug"`, adds `bug` label)
  - `Feature request` (`"enhancement"`, adds `enhancement` label)
- **Description** (textarea, 5–6 rows, Markdown supported, placeholder `"Steps to reproduce, expected behavior, or idea details..."`).

### 4. Attachments (Text/JSON Files + Screenshots)
Support three seamless ways to attach files (all feeding into local state lists: `textFiles` and `imageFiles`):

1. **File picker / Drop zone** (`<input type="file" multiple accept=".json,.txt,.log,.md,image/png,image/jpeg,image/webp,image/gif" />` + drag-and-drop highlight):
   - Text/JSON files (`≤ 512 KB`): read with `file.text()` into `{ id, filename, content, size }`.
   - Image files (`image/png`, `image/jpeg`, `image/webp`, `image/gif`, `≤ 5 MB`): read via `FileReader.readAsDataURL` → strip `data:...;base64,` prefix for upload, keep `previewUrl` for thumbnail!
   - Show clear inline error if a file exceeds limits or has an unsupported type (max 5 text files, max 5 images).
2. **Paste from clipboard (`Ctrl+V` / `Cmd+V`)**:
   - Attach an `onPaste` handler on the modal container: inspect `e.clipboardData?.items`; if any item has `type.startsWith("image/")`, grab `item.getAsFile()`, name it `pasted-screenshot-<timestamp>.png`, and add it to `imageFiles` (prevent default only when an image was pasted so normal text pasting into Title/Description still works!).
3. **"Capture screen" button**:
   - Check feature availability: `const canCaptureScreen = typeof navigator !== "undefined" && typeof navigator.mediaDevices?.getDisplayMedia === "function";`
   - When clicked:
     1. Call `navigator.mediaDevices.getDisplayMedia({ video: true })`.
     2. Attach the `MediaStream` to an offscreen `<video>` element, wait for `loadedmetadata` / `play()`, draw one frame onto an offscreen `<canvas>`, export `canvas.toDataURL("image/png")`.
     3. **Always stop all stream tracks immediately** in a `finally` block (`stream.getTracks().forEach((t) => t.stop())`).
     4. Add `screenshot-YYYY-MM-DD-HHmmss.png` to `imageFiles`.
     5. If the user cancels the browser picker (`AbortError` / `NotAllowedError`), fail silently without an alarming error toast.
- Render attached items cleanly:
  - Image thumbnails (with filename, size, and `X` remove button).
  - Text file chips (with filename, size, and `X` remove button).
  - Subtle helper hint: `"Paste an image with Ctrl+V, drop files here, or attach .json / .txt / screenshots."`

### 5. Submit & Success State
- Disable Submit while `busy` or `!title.trim()`.
- Call `POST /api/v1/integrations/github/issues` with `{ title, description, kind, context, text_attachments, image_attachments, attach_job_id }`.
- On error: show `ErrorBanner` inside the modal (preserving all user input and attachments so nothing is lost!).
- On success:
  - Show a toast (`"GitHub issue #<number> created"`).
  - Switch the modal body to a clean success confirmation showing:
    - Issue number & link (`<a href={res.html_url} target="_blank" rel="noopener noreferrer">Open issue #{res.number} on GitHub</a>`)
    - Count of uploaded screenshots / overflow comments if > 0
    - **Close** button (and **Report another** button that resets the form).

---

## Edge Cases to Check
- `AppShell.tsx` invalidates `["integrations"]` when Settings are saved (`SettingsPage.tsx` line 103 already calls `queryClient.invalidateQueries({ queryKey: ["integrations"] })`!), so using `queryKey: ["integrations", "github", "status"]` automatically refreshes right after the user saves their PAT in Settings!
- Make sure `Ctrl+V` pasting plain text into the Title or Description field still pastes text normally and only intercepts image clipboard items.
- Make sure all `MediaStream` tracks are stopped on both success and failure during screen capture so the browser's "Sharing screen" indicator disappears immediately.

---

## Files to Touch
- `web/src/components/AppShell.tsx`
- `web/src/features/github/ReportIssueModal.tsx` (new)

## Verification
```bash
cd web && npm run typecheck && npm run lint && npm run build
```
And verify end-to-end manually (or in headless browser):
1. Click **Report** in sidebar when unconfigured → shows setup guidance + navigates to `/settings?tab=github`.
2. Navigate to `/jobs/:id` → open **Report** → verifies `Screen` is pre-filled and `"Attach current workflow run JSON"` checkbox appears.
3. Verify pasting an image, attaching a `.json` file, removing attachments, and submitting against a configured or mocked backend.
