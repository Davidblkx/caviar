# Next release (v1.12.0)

High-level view of the next release. See [`docs/development-workflow.md`](../docs/development-workflow.md) for how it is used.

## Theme: Android companion app (v1) & push notifications

**Problem.** Caviar is currently web-only: checking budgets, packages, tickets, job errors, or approving human-in-the-loop prompts on a phone requires opening the browser, there is no offline access to event tickets at venues with poor signal, and workflows rely on Telegram instead of native phone notifications.

**How it should work**

- A native Kotlin Android companion app lives in `android/` in this monorepo, designed for both normal phone screens and the Galaxy Z Fold 7 (cover screen and unfolded inner display).
- Workflows can send push notifications directly to the phone via a new `notify` node, arriving even when the app is closed—without Firebase or leaking private payload data to third parties.
- The app pairs quickly with a Caviar server using an API token (manually or via QR code from Web Settings) and caches data locally so screens and event tickets remain readable offline.

# Features

1. **Persisted notification inbox & `notify` workflow node (Backend)**:
   - Persist notifications in SQLite and expose `/api/v1/notifications` endpoints (list, unread count, mark read / dismiss) plus device push registration (`/api/v1/devices/push`).
   - Add a `notify` workflow node so workflows can push notifications directly to registered mobile devices (with optional deep-link metadata to open the relevant job, event, package, or invoice).
   - Deliver instant push alerts using UnifiedPush **wake-up pings**: `caviar-server` POSTs a minimal wake-up signal (no sensitive notification text) to the registered UnifiedPush endpoint, and the app wakes up to fetch the real notification directly from Caviar over HTTPS.

2. **QR code pairing in Web Settings (Web)**:
   - When creating an API token in Settings, offer a pairing QR code encoding the server URL and one-time token so the Android app can connect in a single scan without typing a long secret.

3. **Android companion app in `android/` (Android)**:
   - **Connection & Auth**: Connect with a server URL and `full`-scoped Bearer API token (QR code scan or manual entry), stored securely via Android Keystore.
   - **Adaptive layout & Galaxy Z Fold 7 support**: Material 3 Adaptive navigation switching automatically between a Bottom Bar (cover / compact screen) and a Navigation Rail (unfolded inner screen), side-by-side list + detail panes when unfolded, hinge-aware layouts so controls and QR codes never straddle the crease, and full state preservation across fold/unfold transitions.
   - **Five top-level sections** (Settings in the top bar):
     - **Inbox**: Persisted notifications (from `notify` nodes) and Action Needed human-in-the-loop waits (`await_validation`, `await_input`, `file_upload`).
     - **Finance**: Read views and quick actions for invoices, ledger entries, and budgets.
     - **Packages**: View tracked shipments and perform quick actions (e.g., mark delivered).
     - **Events**: View events and display tickets (rendered QR codes, links, and downloaded ticket PDFs/files).
     - **Jobs**: View active/waiting jobs, job history, and errors.
   - **Background notifications**: Receive instant notifications when the app is closed via UnifiedPush (wake-up ping → HTTPS fetch → Android notification with deep link), with automatic periodic WorkManager polling fallback when no UnifiedPush distributor is installed. Use SSE for live updates while the app is open.
   - **Offline read cache**: Cache all screens locally (Room) plus downloaded ticket PDFs and QR payloads so data—especially event tickets—remains readable without signal.

4. **Android CI & GitHub Releases workflow**:
   - Add a path-filtered GitHub Actions CI job for `android/` (lint, JVM unit tests, build) so Rust/Web-only pushes stay fast and Android-only pushes do not trigger server Docker builds.
   - Add an independent release workflow on `android-vX.Y.Z` tags (same pattern as `proton-bridge-v*`) that builds and attaches a signed release APK to GitHub Releases using F-Droid-friendly Gradle settings (disabled encrypted dependency block, deterministic builds), and document it in `docs/create-release.md`.

# Decisions

- **Android stack**: Pure Kotlin + Jetpack Compose + Material 3 (no Rust/UniFFI core; iOS is a second thought).
- **100% FOSS / F-Droid-ready from day 1**: No Google Play Services or Firebase SDKs; disable `dependenciesInfo` and keep builds deterministic so submitting to F-Droid or IzzyOnDroid later requires no refactoring.
- **Distribution & CI**: Monorepo under `android/`, built on GitHub Actions Free and published as signed APKs on GitHub Releases (`android-vX.Y.Z`, compatible with Obtainium).
- **Notification triggers**: Only the new `notify` workflow node creates mobile notifications in v1 (not auto-generated on every job state change).
- **Notification delivery**: UnifiedPush wake-up pings (no private data sent to third-party distributors) with WorkManager polling fallback when no distributor is installed.
- **Auth**: Existing `full`-scoped Bearer API token, configured via QR scan from Web Settings or manual entry.
- **Mobile scope**: Read views + quick actions for Finance, Packages, and Events; interactive responses for Action Needed waits; job history & errors only (no workflow viewer/editor).
- **Offline support**: Full offline read cache across all screens (Room) plus cached ticket PDFs/QRs.
- **Navigation**: 5 top-level tabs — Inbox (Notifications + Action Needed), Finance, Packages, Events, Jobs — with Settings in the top bar.
- **Foldables**: First-class Galaxy Z Fold 7 support via Material 3 Adaptive (`NavigationSuiteScaffold`, `ListDetailPaneScaffold`) and Jetpack WindowManager fold awareness.
- **`notify` node inputs & delivery**: Required `title` and `body`, optional `severity` (`info` | `warning` | `error` | `action`) and `link_type` / `link_id` (`job` defaults `link_id` to the current job); always persists to inbox and delivers UnifiedPush wake-up pings best-effort (never failing the workflow when no device is registered or push fails; prunes `404`/`410` endpoints).
- **Quick actions in v1**: Finance (open invoice PDF, mark paid / pay from account), Packages (mark delivered, open tracking link), Events (show QR/PDF/link tickets, mark attended), Jobs (retry/cancel/dismiss live jobs, jump to Inbox for waiting jobs).
- **Android project conventions**: `applicationId = "pt.davidpires.caviar"`, `minSdk = 28`, `compileSdk = 36`, `targetSdk = 36`, hand-maintained `kotlinx.serialization` DTOs.
- **Web Settings QR pairing**: Shown inside the existing one-time "Token created" modal with the server URL pre-filled from `window.location.origin` and editable before scanning.
- **UnifiedPush distributor setup**: Document `Sunup` and `ntfy` setup in `docs/android.md` (leave `deploy/docker-compose.yml` unchanged).

# Not in this release

- iOS app.
- Workflow viewer or visual DAG editor on mobile.
- Full create/edit/delete forms for Finance, Packages, or Events (beyond quick actions).
- Offline mutation queue (offline mode is read-only; actions require server connectivity).
- Automatic notifications outside the `notify` workflow node.
- F-Droid or Google Play Store submission (GitHub Releases APK only for now, while keeping the app F-Droid-ready).
