# Task 05: Android Pairing Flow, Settings & Galaxy Z Fold 7 Adaptive App Shell

## Dependencies
- [Task 03](./03-web-qr-token-pairing.md) (Web QR pairing URI format `caviar://pair?url=...&token=...`).
- [Task 04](./04-android-scaffold-and-networking.md) (`SessionStore`, `CaviarApi`, `SyncRepository`, Koin setup).

## Goal
Build the app theme, connection/pairing onboarding flow (CameraX + ZXing QR scanner and manual Server URL + API token entry), Settings screen, and the Galaxy Z Fold 7-ready Material 3 Adaptive application shell with 5 top-level tabs, deep-link routing, and reusable hinge-aware `ListDetailPaneScaffold` infrastructure.

---

## Detailed Changes

### 1. Theme & Adaptive Layout Primitives (`ui/theme/`, `ui/adaptive/`)

1. Create Material 3 theme (`ui/theme/Theme.kt`, `Color.kt`, `Type.kt`):
   - Dynamic color support on Android 12+ (`dynamicDarkColorScheme` / `dynamicLightColorScheme`) with a polished Caviar fallback dark/light palette matching the web UI's high-contrast dark theme.
   - Support system / light / dark preference stored in DataStore.
2. Create `ui/adaptive/FoldableLayout.kt`:
   - Wrap Material 3 Adaptive's `currentWindowAdaptiveInfo()` and `calculatePaneScaffoldDirective(adaptiveInfo)` so all tabs share consistent **Galaxy Z Fold 7** behavior:
     - Cover screen (`WindowWidthSizeClass.COMPACT`): single-pane list → detail navigation, Bottom Navigation Bar.
     - Unfolded inner display (`MEDIUM`/`EXPANDED` or vertical separating `FoldingFeature`): **Navigation Rail** on the left + **side-by-side 2-pane `ListDetailPaneScaffold`** respecting the fold hinge bounds so no button, text, or QR code ever straddles the crease.
   - Provide a reusable `CaviarListDetailScaffold` composable wrapping `NavigableListDetailPaneScaffold` / `ListDetailPaneScaffold` with:
     - `BackHandler` support when detail pane is open in single-pane mode.
     - Clean empty-detail placeholder on unfolded screens when no item is selected yet.
     - State preservation across fold/unfold transitions (selected item key saved via `rememberSaveable`).
   - Provide a small `OfflineBanner` composable shown unobtrusively when `ConnectivityMonitor` detects offline state or a refresh failed while showing cached data.

### 2. Pairing & Onboarding Screen (`ui/pairing/`)

1. `PairingScreen.kt` + `PairingViewModel.kt`:
   - Shown automatically when `SessionStore.sessionFlow` has no saved credentials.
   - Two clear entry modes on one clean adaptive screen (side-by-side cards on unfolded Z Fold 7, stacked on cover screen):
     - **"Scan QR Code"** button: launches `QrScannerScreen.kt` (FOSS CameraX `PreviewView` + `ImageAnalysis` using `com.google.zxing.MultiFormatReader` with `QR_CODE` format hint, runtime `CAMERA` permission request, viewfinder overlay, torch toggle, and automatic parse via `PairingUriParser`).
     - **Manual entry form**: `Server URL` field (e.g. `https://caviar.example.com`) + `API Token` field (masked toggle) + **"Connect"** button.
   - On scan or submit:
     - Calls `GET /api/v1/auth/me` with the candidate URL and token.
     - Handles clear inline error states: unreachable host / TLS error, `401 Invalid token`, or non-`full` scope warning (if `scope != full`, explain that read-only/trigger tokens cannot approve prompts or register push notifications, with an option to go back or proceed read-only).
     - Saves credentials via `SessionStore.saveSession(url, token)`, triggers initial `SyncRepository.refreshAll()`, and transitions into the main shell.

### 3. Main Adaptive Shell & Navigation (`ui/navigation/`, `MainActivity.kt`)

1. Define the 5 top-level destinations (`CaviarTab` enum):
   - `Inbox` (Notifications + Action Needed, shows unread/waiting badge count)
   - `Finance`
   - `Packages`
   - `Events`
   - `Jobs`
2. Implement `CaviarAppShell.kt` using `NavigationSuiteScaffold`:
   - Automatically renders a **Bottom Navigation Bar** on compact widths (Z Fold 7 cover screen, regular phones) and a **Navigation Rail** on medium/expanded widths (Z Fold 7 unfolded inner display, tablets, landscape).
   - Shared top bar with screen title, sync indicator / manual refresh action, and a **Settings** icon button (or Navigation Rail footer action).
   - Placeholder screens for the 5 tabs initially (filled in by Tasks 06–08) so Task 05 compiles and runs end-to-end immediately!
3. Deep-link router (`DeepLinkTarget` sealed interface: `Notification(id)`, `Job(id)`, `Invoice(id)`, `Package(id)`, `Event(id)`, `Inbox`):
   - `MainActivity` enables edge-to-edge (`enableEdgeToEdge()`), handles incoming notification `Intent` extras in both `onCreate` and `onNewIntent`, and forwards them to `DeepLinkBus` (`MutableSharedFlow<DeepLinkTarget>` with replay 1) so tapping any notification switches to the right tab and selects the exact detail item (whether in single-pane or 2-pane Z Fold 7 mode!).
4. Lifecycle-aware foreground SSE:
   - While the app is in `STARTED` state and connected, start `SseClient` and map `domain.changed` (`notifications`, `finance`, `packages`, `tickets`) and `job.*` / `resync` events to debounced `SyncRepository` refreshes.

### 4. Settings Screen (`ui/settings/`)

1. `SettingsScreen.kt` + `SettingsViewModel.kt`:
   - **Connection card**: Server URL, token scope badge, last sync timestamp, **"Test connection"** button, **"Disconnect"** button (with confirmation dialog that unregisters the UnifiedPush device on the server if online, clears `SessionStore`, and wipes Room + cached files).
   - **Notifications card**: Shows Android notification permission status (button to request/open system settings), UnifiedPush status (active distributor name or `"Using 15-min background polling fallback"`), distributor selection / re-register action (wired in Task 06), and link to UnifiedPush help text.
   - **Offline Cache card**: Shows cached ticket count & disk size, **"Sync all now"** button, and **"Clear offline cache"** button.
   - **Appearance card**: Theme selector (`System` / `Light` / `Dark`) + app version (`BuildConfig.VERSION_NAME`).

### 5. Unit Tests (`android/app/src/test/`)
1. `PairingViewModelTest.kt`: tests valid connect, `401` invalid token error, network error, and QR scan pre-fill/connect.
2. `DeepLinkParserTest.kt`: tests mapping `link_type` + `link_id` extras into `DeepLinkTarget` and fallback to `Inbox`.

---

## Verification

```bash
(cd android && ./gradlew testDebugUnitTest lintDebug assembleDebug)
```
