# Caviar v1.12 Implementation Plan

This folder contains the self-contained implementation tasks for **v1.12** (Android companion app v1 & push notifications). Follow the rules in [`docs/development-workflow.md`](../../docs/development-workflow.md).

## Architectural Decisions Locked In

1. **Android Stack & F-Droid Readiness**:
   - **Pure Kotlin + Jetpack Compose + Material 3** in `android/` inside this monorepo (no Rust/UniFFI core; iOS is a second thought).
   - **Package & SDK**: `applicationId = "pt.davidpires.caviar"`, `minSdk = 28` (Android 9), `compileSdk = 36`, `targetSdk = 36`, JDK 21.
   - **100% FOSS dependencies**: No Google Play Services or Firebase (CameraX + ZXing for QR scanning & rendering, platform Android Keystore + DataStore for encrypted token storage, platform `PdfRenderer` + `FileProvider` for offline PDF viewing, `org.unifiedpush.android:connector:3.3.6` from Maven Central, OkHttp + Retrofit + `kotlinx.serialization`, Room, WorkManager, Koin, Coil 3).
   - **F-Droid-friendly Gradle config from day 1**: `dependenciesInfo { includeInApk = false; includeInBundle = false }`, deterministic builds (no timestamps in `BuildConfig`), independent `android-vX.Y.Z` GitHub Releases with signed APKs (Obtainium-compatible; F-Droid / IzzyOnDroid submission deferred until after v1).
   - **API Models**: Hand-maintained `kotlinx.serialization` DTOs (`ignoreUnknownKeys = true`) matching Caviar's `/api/v1/*` OpenAPI contract.

2. **Push Notifications & `notify` Workflow Node**:
   - **Triggers**: Only the new built-in `notify` workflow node creates mobile notifications in v1 (no automatic notifications on unrelated job transitions).
   - **Inputs & defaults**: `title` (required), `body` (required), optional `severity` (`info` default | `warning` | `error` | `action`), optional `link_type` (`job` | `invoice` | `package` | `event`) and `link_id` (UUID; when `link_type == "job"` and `link_id` is omitted, defaults to the running `ctx.job_id`).
   - **Persistence & Security**: Persisted in SQLite (`notifications` + `push_devices`); `push_devices` is added to `HIDDEN_TABLES` in `readonly.rs` so `sql_query` cannot leak UnifiedPush capability URLs; `GET /api/v1/devices/push` returns only `endpoint_host`; revoking an API token deletes its registered `push_devices`.
   - **Privacy-preserving UnifiedPush wake-up pings**: `notify` always saves to the inbox and broadcasts SSE `domain.changed` (`domain: "notifications"`), then sends best-effort HTTP POST wake-up pings (`{"type":"wake","notification_id":"..."}`, zero sensitive text) to active UnifiedPush endpoints. `notify` never fails a workflow when no devices are registered or push endpoints fail; `404`/`410` endpoints are pruned automatically.
   - **Background delivery on Android**: Instant wake-up via UnifiedPush when a distributor (`Sunup`, `ntfy`) is installed—works even when Caviar is completely closed—with automatic 15-minute WorkManager polling fallback when no distributor is installed. Setup is documented in `docs/android.md` (`deploy/docker-compose.yml` stays unchanged).

3. **Auth & Web Settings QR Pairing**:
   - Uses existing `full`-scoped Bearer API tokens (`Authorization: Bearer ...`), stored encrypted via Android Keystore.
   - Web Settings' existing one-time "Token created" modal (`CopyOnceModal`) displays a pairing QR code (reusing `QrCodeSvg`) encoding `caviar://pair?url=<encoded>&token=<encoded>`, with server URL pre-filled from `window.location.origin` and editable before scanning.

4. **Mobile Feature Scope, Offline Cache & Galaxy Z Fold 7**:
   - **5 top-level tabs**: **Inbox** (Notifications + Action Needed waits: `await_validation`, `await_input`, `file_upload`), **Finance** (Invoices, Ledger, Budgets), **Packages**, **Events** (Events & Tickets), **Jobs** (Live status, History & Errors—no workflow viewer/editor), with **Settings** in the top bar.
   - **Quick actions in v1**: Finance (view invoice PDF, mark invoice paid / pay from account), Packages (mark delivered, open tracking link), Events (show QR/PDF/link tickets, mark attended), Jobs (retry/cancel/dismiss live jobs, jump to Inbox for waiting jobs).
   - **Full offline read cache**: Room caches all 5 tabs plus downloaded ticket PDFs/images and QR payloads so screens and event tickets work with zero signal (offline mode is read-only; mutations require connectivity).
   - **Galaxy Z Fold 7 first-class support**: Material 3 Adaptive `NavigationSuiteScaffold` (Bottom Bar on cover screen ↔ Navigation Rail when unfolded), `ListDetailPaneScaffold` (single pane on cover screen ↔ side-by-side 2-pane when unfolded), Jetpack WindowManager hinge awareness (QR codes and controls never straddle the fold crease), and state preservation across fold/unfold transitions.

## Task Execution Order & Dependencies

| # | Task File | Depends On | Issue | Area | Done |
|---|---|---|---|---|---|
| 01 | [01-notifications-storage-and-api.md](./01-notifications-storage-and-api.md) | — | — | Backend: `0014_notifications.sql`, `notifications` & `push_devices` storage/service, `/api/v1/notifications` & `/api/v1/devices/push`, token-revoke cleanup, `HIDDEN_TABLES`, OpenAPI/TS regen | ☑ |
| 02 | [02-notify-workflow-node.md](./02-notify-workflow-node.md) | 01 | — | Backend: `notify` workflow node with best-effort UnifiedPush wake-up pings, `404`/`410` pruning, `wiremock` integration tests, `docs/nodes/notify.md` | ☑ |
| 03 | [03-web-qr-token-pairing.md](./03-web-qr-token-pairing.md) | — | — | Web: promote `QrCodeSvg` and add editable-URL mobile pairing QR code to `CopyOnceModal` in `ApiTokensTab.tsx` | ☑ |
| 04 | [04-android-scaffold-and-networking.md](./04-android-scaffold-and-networking.md) | 01 | — | Android: Gradle project scaffold (`pt.davidpires.caviar`, F-Droid-ready), Keystore auth store, Retrofit/OkHttp API + DTOs, SSE client, Room offline cache & ticket file cache, Koin DI | ☑ |
| 05 | [05-android-pairing-and-adaptive-shell.md](./05-android-pairing-and-adaptive-shell.md) | 03, 04 | — | Android: CameraX+ZXing QR & manual pairing flow, Settings screen, Galaxy Z Fold 7 Material 3 Adaptive 5-tab shell (`NavigationSuiteScaffold` + `ListDetailPaneScaffold` + deep-link bus) | ☑ |
| 06 | [06-android-inbox-and-push-notifications.md](./06-android-inbox-and-push-notifications.md) | 02, 05 | — | Android: Inbox tab (Notifications + `await_validation` / `await_input` / `file_upload` interactive prompts), UnifiedPush wake-up receiver, WorkManager 15-min polling fallback | ☑ |
| 07 | [07-android-finance-and-packages.md](./07-android-finance-and-packages.md) | 05 | — | Android: Finance tab (Invoices + PDF viewer + mark paid/pay, Ledger, Budgets) and Packages tab (active/all, mark delivered, open tracking URL) | ☑ |
| 08 | [08-android-events-tickets-and-jobs.md](./08-android-events-tickets-and-jobs.md) | 05 | — | Android: Events & Tickets tab (hinge-safe local ZXing QR viewer, offline `PdfRenderer` ticket viewer, mark attended) and Jobs tab (live/history/errors, step trace, retry/cancel/dismiss) | ☑ |
| 09 | [09-android-ci-release-and-docs.md](./09-android-ci-release-and-docs.md) | 08 | — | CI/Release/Docs: path-filtered `android-ci.yml`, `release-android.yml` (`android-v*` signed APKs), `docs/create-release.md`, `docs/android.md`, `README.md`, `AGENTS.md` | ☑ |

## Implementation Notes (deviations from the task files)

*Implementation agents: add a bullet here whenever you adjust a spec detail, add a helper, or discover an edge case during execution so it can be reviewed once v1.12 is complete.*

- **01**: utoipa uses handler names as `operationId`, and two handlers with the same name and path verb overwrite each other's TypeScript types, so the handlers have unique names (`list_notifications`, …) instead of the usual `list` / `remove`.
- **01**: `PushDeviceRecord` has a hand-written `Debug` without the endpoint, so logging a record cannot leak it.
- **02 (agreed with the maintainer)**: Pings to devices that registered Web Push keys are encrypted (RFC 8291, `crates/caviar-nodes/src/web_push.rs`, using `ring`). Sunup's server (Mozilla autopush) rejects plain bodies. `RegisterPushDeviceRequest` and `push_devices` have optional `p256dh` / `auth` fields; devices without them get the plain JSON of the plan. Every ping has a `TTL` header, which autopush also requires.
- **02**: Devices are pinged concurrently, so one slow endpoint delays the step by 10 s at most.
- **02**: `README.md` said 35 built-in nodes but there were 40; it now says 41.
- **04**: Library versions are the newest that support the locked `compileSdk = 36` (Compose 1.11, Lifecycle 2.10, OkHttp 5.4, …); later ones require 37. Lint's "newer version" warnings are expected until `compileSdk` moves.
- **04**: Navigation Compose, `adaptive-navigation` and `coil-network-okhttp` are not declared because nothing uses them: tabs and panes are plain state, and images are only read from cached files.
- **04**: DTO statuses and kinds are strings, so a value added by a newer server does not break the app. Room rows keep the whole record as JSON next to the columns used for ordering.
- **04**: The push receiver is a `PushService` (`CaviarPushService`), which replaces `MessagingReceiver` in connector 3.x and needs no exported component. The connector also generates the Web Push keys sent on registration.
- **04**: Backups are disabled: the token is encrypted with a key that cannot leave the device. Release builds use R8, and leave out the VCS info so builds are reproducible.
- **05**: `DeepLinkBus` is a `StateFlow` that is cleared once the link was opened, instead of a `SharedFlow` with replay 1, which would open the same link again after every fold or unfold.
- **05**: `CaviarListDetailScaffold` uses `ListDetailPaneScaffold` with the selection owned by the caller, two panes from medium width, and always avoids the hinge: the Z Fold reports a flat hinge as not separating.
- **05**: Theme colours and typography are in one file (`Theme.kt`); the typography is Material's default.
- **06**: One worker (`NotificationSyncWorker`) does both the push-triggered sync and the 15-minute poll. Polling stops only once the *server* has accepted the push endpoint, and resumes if the distributor fails or is uninstalled (noticed when the app opens).
- **06**: The first sync after pairing shows at most the 5 latest unread notifications in the shade, not the whole backlog.
- **06**: With one distributor installed it is used without asking; with several, the person chooses in Settings. `registerAppWithDialog` does not exist in connector 3.x.
- **06**: A link to a job that is waiting for an answer opens in the Inbox, where it can be answered; other jobs open in the Jobs tab.
- **06**: Swiping in the inbox is hand-written: Material's `SwipeToDismissBox` crashes ("Cannot round NaN value") when it first appears inside an animating `ListDetailPaneScaffold`.
- **06**: The optional camera source for `file_upload` is left out; the system file picker also offers photos.
- **06**: Verified end to end on an emulator with the ntfy app and a local ntfy server, with Caviar's process not running. Not tested: Sunup.
- **07**: The file viewer (`ui/common/FileViewer.kt`, PDF and images) that Task 08 describes as `PdfViewerScreen` was built here, because invoices need it first.
- **07**: "Mark as paid" fetches the invoice again before replacing it, so an outdated offline copy cannot overwrite newer fields.
- **07**: Opening a link to an item the current filter hides switches the filter to All; changing an item's status does not.
- **08**: A step's output comes from the job's `results` (one per node), because the trace does not contain outputs; it is shown on the last run of a node.
- **08**: The full-screen QR code uses the half of the screen before the fold. Its brightness belongs to its own window, so it always ends with it.
- **08**: Lists that are at the top stay there when new entries arrive (Compose would keep the old first entry in place and hide the new ones).
- **09**: The release workflow also fails when `versionName` does not match the tag, and builds without the shared Gradle cache.
- **09**: Neither workflow has run on GitHub yet. Before the first `android-v*` release, the maintainer has to create the signing key and add the four secrets (`docs/create-release.md`, section 3).
- **09**: Building the signed release twice from scratch gave byte-identical APKs.
