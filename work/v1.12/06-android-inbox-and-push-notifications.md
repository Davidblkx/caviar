# Task 06: Android Inbox (Notifications & Action Needed) + UnifiedPush & WorkManager Push

## Dependencies
- [Task 02](./02-notify-workflow-node.md) (`notify` node & UnifiedPush wake-up ping payload format).
- [Task 05](./05-android-pairing-and-adaptive-shell.md) (Adaptive shell, Settings screen, `DeepLinkBus`, `CaviarListDetailScaffold`).

## Goal
Implement the **Inbox** tab (persisted notifications + interactive Action Needed human-in-the-loop prompts for `await_validation`, `await_input`, and `file_upload`), plus background notification delivery when the app is closed via **UnifiedPush** wake-up pings with an automatic **WorkManager** periodic polling fallback.

---

## Detailed Changes

### 1. Android Notification Channels & Poster (`push/NotificationPoster.kt`)

1. Create notification channels on `CaviarApp.onCreate()` (API 26+):
   - `caviar_info`: General (`IMPORTANCE_DEFAULT`)
   - `caviar_warning`: Warnings (`IMPORTANCE_DEFAULT`)
   - `caviar_error`: Errors (`IMPORTANCE_HIGH`)
   - `caviar_action`: Action Required (`IMPORTANCE_HIGH`)
2. `NotificationPoster.show(context, notification: NotificationDto)`:
   - Maps `severity` to channel ID (`info`/`warning`/`error`/`action`).
   - Builds a `PendingIntent` (`FLAG_UPDATE_CURRENT or FLAG_IMMUTABLE`) targeting `MainActivity` with extras `link_type`, `link_id`, and `notification_id` so tapping opens the exact target screen (or Inbox detail if no link).
   - Uses a stable integer notification ID derived from `notification.id.hashCode()` so repeated syncs never duplicate the same notification in the Android shade.
   - Respects `POST_NOTIFICATIONS` permission cleanly on Android 13+.

### 2. UnifiedPush Receiver & Registration (`push/CaviarPushReceiver.kt`, `push/PushCoordinator.kt`)

1. Implement `CaviarPushReceiver : MessagingReceiver()` (from `org.unifiedpush.android:connector:3.3.6`) and declare it in `AndroidManifest.xml` with the standard UnifiedPush intent filter (`org.unifiedpush.android.connector.MESSAGE`, `NEW_ENDPOINT`, `REGISTRATION_FAILED`, `UNREGISTERED`):
   - `onNewEndpoint(context, endpoint, instance)`:
     - Persists `endpoint` in `SessionStore` and launches a short `OneTimeWorkRequest` (`RegisterPushEndpointWorker`) that calls `POST /api/v1/devices/push` with `client_device_id`, `device_name` (`"${Build.MANUFACTURER} ${Build.MODEL}"`), and `endpoint`, then saves the returned `registeredPushDeviceId` and **cancels** the periodic WorkManager polling fallback (since instant UnifiedPush is active!).
   - `onMessage(context, message, instance)`:
     - Receives the wake-up ping (`{"type":"wake","notification_id":"..."}`—even when the Caviar app is completely closed!).
     - Enqueues an expedited `OneTimeWorkRequest` (`NotificationSyncWorker`, `OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST`) so network I/O runs safely within Android background execution rules.
     - `NotificationSyncWorker` fetches `GET /api/v1/notifications?unread_only=true&since=<lastNotificationSyncIso>` (falling back to latest unread if first sync), updates Room, posts unseen unread notifications via `NotificationPoster`, and advances `lastNotificationSyncIso` to the newest `created_at`.
   - `onUnregistered(context, instance)` & `onRegistrationFailed(...)`:
     - Clears saved UnifiedPush state, attempts `DELETE /api/v1/devices/push/{id}` if online, and **re-enables** the 15-minute WorkManager polling fallback.
2. Implement `PushCoordinator.kt`:
   - Called on pairing completion, app launch (if paired), and from the **Settings → Notifications** card:
     - Checks `UnifiedPush.getDistributors(context)`.
     - If a distributor is available (or saved), calls `UnifiedPush.registerAppWithDialog(...)` (interactive from Settings) or `UnifiedPush.registerApp(context)` (silent re-verify on startup).
     - If no distributor is installed, schedules `PeriodicWorkRequest` (`NotificationPollWorker`, 15-minute interval, `NetworkType.CONNECTED`, `ExistingPeriodicWorkPolicy.KEEP`) using the same fetch-and-post logic as `NotificationSyncWorker`.
   - Wire `PushCoordinator` into `SettingsViewModel` (Task 05's Notifications card) so the user can view active distributor status, pick/switch a UnifiedPush distributor, test/re-register, or see that WorkManager fallback is active.

### 3. Inbox Screen (`ui/inbox/`)

Implement `InboxScreen.kt` + `InboxViewModel.kt` using `CaviarListDetailScaffold`:
- **List pane**:
  - Segmented filter chips at the top: **All**, **Action Needed (`N`)**, **Notifications (`M` unread)**, plus a **"Mark all read"** action button when unread notifications exist.
  - Pull-to-refresh (`PullToRefreshBox`) calling `SyncRepository.refreshInbox()` (refreshes notifications + live `waiting_user` jobs).
  - **Action Needed section/items**: live jobs with `status == waiting_user` showing workflow name, `waiting_title`, prompt kind badge (`Validation` / `Input` / `Upload`), and relative timestamp.
  - **Notifications section/items**: persisted notifications from Room showing severity icon/color, title, body preview, unread dot, relative timestamp, and swipe-to-dismiss / mark-read action.
- **Detail pane** (side-by-side on unfolded Z Fold 7; full screen on cover screen):
  - **When a Notification is selected**:
    - Automatically marks it read (`POST /api/v1/notifications/{id}/read`) if unread and online.
    - Displays full title, severity badge, timestamp, full body text, **"Delete"** button, and—when `link_type` & `link_id` are set—a prominent **"Open <Job / Invoice / Package / Event>"** button dispatching `DeepLinkTarget`.
  - **When an Action Needed job is selected** (loads full `JobDetailDto` from `GET /api/v1/jobs/{id}` with offline cache fallback):
    - Displays `waiting_prompt.title`, `waiting_prompt.message`, clickable `waiting_prompt.links` (open in browser), optional formatted `waiting_prompt.details` (highlighting `details.error` in an error banner if a previous submission was rejected by the node!).
    - Renders the exact interactive prompt UI by `waiting_prompt.kind`:
      1. **`validation`** (`await_validation`): optional `note` text field + **"Approve"** (`{"approved": true, "note": ...}`) and **"Reject"** (`{"approved": false, "note": ...}`) buttons.
      2. **`input`** (`await_input`): dynamically renders all `waiting_prompt.fields` preserving state across Z Fold 7 fold/unfold:
         - `text` → `OutlinedTextField`
         - `number` → decimal `OutlinedTextField` (parsed as JSON number)
         - `bool` → `Switch` row
         - `select` → Material 3 `ExposedDropdownMenuBox` with `field.options`
         - `date` → Material 3 `DatePickerDialog` formatting `"YYYY-MM-DD"`
         - `datetime` → Date + Time picker formatting `"YYYY-MM-DDTHH:MM"` (accepted by Caviar's `coerce_datetime` in server timezone)
         - Required-field validation + **"Submit"** (`{"values": {...}}`) and **"Cancel job prompt"** (`{"cancelled": true}`) buttons.
      3. **`file_upload`**: Android Storage Access Framework picker (`ActivityResultContracts.OpenDocument` / `OpenMultipleDocuments` filtered by `accepted_extensions` if specified, plus optional camera/photo picker) showing selected file names & sizes, streaming files from `content://` `ContentResolver` into multipart `POST /api/v1/jobs/{id}/resume` (`files` parts) + **"Cancel"** (`{"cancelled": true}`).
    - When offline, shows cached prompt details with submit controls disabled and an inline `"Connect to submit response"` hint.

### 4. Unit Tests (`android/app/src/test/`)
1. `ActionPromptPayloadTest.kt`: verifies JSON payload construction for `await_validation` (approve/reject + note), `await_input` (all 6 field types: text, number, bool, select, date, datetime + cancel), and `file_upload` cancel payload.
2. `NotificationSyncLogicTest.kt`: verifies `since` cursor advancement, deduplication of already-seen unread notifications, and empty-list handling.

---

## Verification

```bash
(cd android && ./gradlew testDebugUnitTest lintDebug assembleDebug)
```
