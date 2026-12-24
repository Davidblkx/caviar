# Task 08: Android Events & Tickets (Offline QR/PDF) + Jobs History & Errors Tabs

## Dependencies
- [Task 05](./05-android-pairing-and-adaptive-shell.md) (Adaptive shell, `CaviarListDetailScaffold`, `DeepLinkBus`, Room cache, `OfflineFileCache`).

## Goal
Implement the **Events & Tickets** tab (with local ZXing QR code rendering, hinge-safe Z Fold 7 layout, offline-cached ticket PDF/image viewing, and quick action to mark attended) and the **Jobs** tab (active/waiting jobs, job history, step traces, and errors—without any workflow editor).

---

## Detailed Changes

### 1. Local QR Renderer & Built-In Offline PDF/File Viewer (`ui/common/`)

1. `QrCodeCard.kt`:
   - Generates crisp QR bitmaps locally using `com.google.zxing.qrcode.QRCodeWriter` (`BarcodeFormat.QR_CODE`, `ErrorCorrectionLevel.M`, quiet zone) rendered black-on-white inside a white rounded card so it scans reliably in dark mode and completely offline.
   - Supports an optional **"Full screen / Max brightness"** modal button that temporarily raises window brightness (`WindowManager.LayoutParams.screenBrightness = 1.0f`, restored on dispose!) for scanning at venue gates.
   - **Galaxy Z Fold 7 safety**: when rendered in the unfolded detail pane, the QR card stays strictly inside the detail pane (never centered across the fold crease); in full-screen mode on a folded/unfolded foldable, constrains max width (`320.dp`) and aligns away from any vertical separating `FoldingFeature` hinge.
2. `PdfViewerScreen.kt` (also reusable by Task 07's invoice PDFs):
   - Renders local PDF files completely offline using Android's built-in `android.graphics.pdf.PdfRenderer` inside a zoomable/scrollable `LazyColumn` of rendered page bitmaps (properly closing `PdfRenderer.Page` and `ParcelFileDescriptor` on dispose).
   - Displays image tickets (`image/*`) via Coil from the local cached `File`.
   - Includes a top-bar **"Open externally"** button using `FileProvider.getUriForFile(...)` + `Intent.ACTION_VIEW` with `FLAG_GRANT_READ_URI_PERMISSION`.

### 2. Events & Tickets Tab (`ui/events/`)

Implement `EventsScreen.kt` + `EventsViewModel.kt` using `CaviarListDetailScaffold`:
- **List pane**:
  - Filter chips: **Upcoming** (default) and **All**, category filter menu (`Concert`, `Festival`, `Cinema`, `Theater`, `Sports`, `Travel`, `Conference`, `Other`), search input, and pull-to-refresh (`SyncRepository.refreshEvents()`).
  - Event cards showing title, date/time range (`event_date`, `start_time`, optional `end_date`/`end_time`), location, category badge, status chip, ticket count, and an **offline-ready checkmark** icon when all `file` tickets for that event are cached locally on disk.
- **Detail pane**:
  - Event header: title, category & status chips, formatted date/time, clickable location (opens `geo:0,0?q=...` maps intent), optional event URL button, notes, and linked invoice button (`DeepLinkTarget.Invoice(invoiceId)`).
  - **Quick Action**: **"Mark attended"** button (when online and `status == upcoming`) → calls `POST /api/v1/tickets/events/{id}/status` with `{"status": "attended"}` and updates Room cache.
  - **Tickets list**: renders every attached `EventTicketDto` ordered by `position`:
    - **`qr` ticket**: displays label, seat, and inline `<QrCodeCard>` (100% offline from Room's `qr_content`) + full-screen bright mode button.
    - **`file` ticket**: displays label, seat, filename, and offline cache status (`Cached offline` vs `Tap to download`). Tapping opens the cached local file directly in `PdfViewerScreen` (or downloads it into `OfflineFileCache` first if not yet cached).
    - **`link` ticket**: displays label, seat, and **"Open ticket link"** button launching browser intent.
- **Deep-link handling**: `DeepLinkTarget.Event(id)` switches filter to **All** if needed and selects the event in the detail pane.

### 3. Jobs Tab — Live Status, History & Errors (`ui/jobs/`)

Implement `JobsScreen.kt` + `JobsViewModel.kt` using `CaviarListDetailScaffold` (strictly list + run details/errors, **no workflow viewer or DAG editor**):
- **List pane**:
  - Filter chips: **All**, **Errors** (failed live jobs + failed history entries), **Active / Waiting**, **Completed**, plus pull-to-refresh (`SyncRepository.refreshJobs()`).
  - Unified list showing live jobs (from `GET /api/v1/jobs`, newest first) followed by archived history entries (from `GET /api/v1/history`, newest first):
    - Workflow name, status chip (`running`, `waiting_user`, `waiting_retry`, `waiting_time`, `failed`, `completed`, `cancelled`), trigger kind (`manual` / `cron` / `event` / `sub_job`), timestamp, and a prominent red single-line preview of `last_error` whenever present.
- **Detail pane** (loads `GET /api/v1/jobs/{id}` for live jobs or `GET /api/v1/history/{id}` for archived jobs, with offline cached summary/detail fallback):
  - Header: workflow name, status badge, trigger kind & source, job ID (copyable), started/updated/finished timestamps, attempt count, and `current_node_id`.
  - **Error card** (prominent red Material 3 `errorContainer` card whenever `last_error != null`): full selectable error message + copy button.
  - **Quick Actions for live jobs** (when online):
    - If `waiting_user`: **"Respond in Inbox"** button navigating to Inbox with that job selected.
    - If `failed`: **"Retry step"** (`POST /api/v1/jobs/{id}/retry` with `mode = "step"`), **"Retry latest"** (`mode = "latest"`), and **"Dismiss"** (`POST /api/v1/jobs/{id}/dismiss`).
    - If `ready` / `running` / `waiting_*`: **"Cancel"** (`POST /api/v1/jobs/{id}/cancel` with confirmation dialog).
  - **Step Trace timeline**: clean vertical chronological list parsed from `trace` JSON array showing each executed step's node ID, outcome (`next`, `complete`, `wait_user`, `retry`, `fail`), branch, duration/timestamp, and expandable step error/output JSON snippet (plain monospace card, no graph canvas).
- **Deep-link handling**: `DeepLinkTarget.Job(id)` opens the Jobs tab and loads that job (trying live `/jobs/{id}` and falling back to `/history/{id}` if it has already archived—or routing directly to Inbox if it is `waiting_user`!).

### 4. Unit Tests (`android/app/src/test/`)
1. `QrCodeGeneratorTest.kt`: verifies ZXing QR matrix generation for valid payloads and graceful error handling for empty strings.
2. `JobsTraceParserTest.kt`: verifies parsing Caviar's `trace` JSON array (normal steps, failed steps, empty/malformed traces) and error-filter selection.
3. `EventsViewModelTest.kt`: verifies upcoming vs all filtering, category filtering, and offline cache readiness flag calculation.

---

## Verification

```bash
(cd android && ./gradlew testDebugUnitTest lintDebug assembleDebug)
```
