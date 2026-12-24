# Task 04: Android Project Scaffold, Networking, Keystore Auth & Offline Room Cache

## Dependencies
- [Task 01](./01-notifications-storage-and-api.md) (finalized `/api/v1/notifications` and `/api/v1/devices/push` shapes).

## Goal
Scaffold the pure-Kotlin Android project in `android/` (FOSS-only, F-Droid-ready from day 1) and build the foundational data layer: Android Keystore-encrypted credential storage, Retrofit/OkHttp API client + `kotlinx.serialization` DTOs matching Caviar's `/api/v1/*`, SSE live stream client, Room offline cache database, local ticket file cache, and Koin DI graph.

---

## Detailed Changes

### 1. Gradle Project Scaffold (`android/`)

Create a clean single-module Gradle Kotlin DSL project under `android/`:
- `android/settings.gradle.kts` (`rootProject.name = "caviar-android"`, `include(":app")`, repositories: `google()` and `mavenCentral()` only—no proprietary repos).
- `android/gradle/libs.versions.toml` (Version Catalog) with **100% FOSS dependencies**:
  - Android Gradle Plugin (AGP 8.x/9.x compatible with JDK 21 and `compileSdk = 36`)
  - Kotlin 2.x + Compose Compiler plugin + `kotlin-serialization` + KSP (for Room)
  - Jetpack Compose BOM + `material3` + `material-icons-extended`
  - Material 3 Adaptive: `androidx.compose.material3:material3-adaptive-navigation-suite`, `androidx.compose.material3.adaptive:adaptive`, `androidx.compose.material3.adaptive:adaptive-layout`, `androidx.compose.material3.adaptive:adaptive-navigation`, `androidx.window:window`
  - Navigation Compose (`androidx.navigation:navigation-compose`)
  - Lifecycle / ViewModel (`androidx.lifecycle:lifecycle-runtime-compose`, `lifecycle-viewmodel-compose`)
  - Room (`androidx.room:room-runtime`, `room-ktx`, `room-compiler` via KSP)
  - DataStore (`androidx.datastore:datastore-preferences`)
  - WorkManager (`androidx.work:work-runtime-ktx`)
  - Networking: `com.squareup.okhttp3:okhttp`, `okhttp-sse`, `com.squareup.retrofit2:retrofit`, `converter-kotlinx-serialization`, `org.jetbrains.kotlinx:kotlinx-serialization-json`
  - DI: `io.insert-koin:koin-android`, `koin-androidx-compose`
  - UnifiedPush: `org.unifiedpush.android:connector:3.3.6`
  - CameraX + ZXing (100% FOSS QR scan & render—**no** Google ML Kit / Play Services): `androidx.camera:camera-camera2`, `camera-lifecycle`, `camera-view`, `com.google.zxing:core`
  - Images: `io.coil-kt.coil3:coil-compose`, `coil-network-okhttp`
  - Unit testing: `junit`, `kotlinx-coroutines-test`, `com.squareup.okhttp3:mockwebserver`
- Gradle Wrapper (`android/gradlew`, `android/gradlew.bat`, `android/gradle/wrapper/gradle-wrapper.properties`, `android/gradle/wrapper/gradle-wrapper.jar`).
- `android/gradle.properties`: enable AndroidX, Kotlin official code style, non-transitive R classes, reasonable JVM heap (`-Xmx2048m`).
- `android/.gitignore` (or root `.gitignore` entries for `android/.gradle/`, `android/local.properties`, `android/**/build/`, `android/*.jks`, `android/*.keystore`).
- `android/app/build.gradle.kts`:
  - `namespace = "pt.davidpires.caviar"`
  - `applicationId = "pt.davidpires.caviar"`
  - `minSdk = 28`, `compileSdk = 36`, `targetSdk = 36`
  - `versionCode = 1`, `versionName = "0.1.0"` (deterministic—no build timestamps in `BuildConfig` or resources)
  - F-Droid requirement:
    ```kotlin
    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }
    ```
  - Release signing config wired optionally from environment variables (`CAVIAR_KEYSTORE_PATH`, `CAVIAR_KEYSTORE_PASSWORD`, `CAVIAR_KEY_ALIAS`, `CAVIAR_KEY_PASSWORD`) so unsigned local builds still succeed while CI signs releases cleanly.
- `android/app/src/main/AndroidManifest.xml`:
  - Permissions: `INTERNET`, `ACCESS_NETWORK_STATE`, `POST_NOTIFICATIONS`, `CAMERA` (optional feature `android:required="false"` so devices without cameras can still use manual token paste).
  - `MainActivity` with `android:resizeableActivity="true"` and `android:launchMode="singleTop"` (for Galaxy Z Fold 7 multi-window/fold continuity and notification deep links).
  - `FileProvider` (`${applicationId}.fileprovider`) pointing to `res/xml/file_paths.xml` (`cache-path` for cached ticket/invoice PDFs so external viewers can open them safely).
  - `android:usesCleartextTraffic="true"` (or a `network_security_config.xml` allowing cleartext for private LAN/Tailscale self-hosted servers + trusting user-installed CA certificates for self-signed HTTPS!). Specifically, create `res/xml/network_security_config.xml` trusting both `system` and `user` certificates and permitting cleartext so local/Tailscale HTTP and self-signed HTTPS Caviar instances work seamlessly.

### 2. Encrypted Credential & App Settings Store (`data/auth/`)

1. Implement `KeystoreCrypto.kt` using standard Android Keystore (`AES/GCM/NoPadding`, 256-bit key stored in `"AndroidKeyStore"` under alias `"caviar_credentials_v1"`), behind a small `SecretCipher` interface so unit tests can inject a plain/mock cipher without an Android device.
2. Implement `SessionStore.kt` backed by `DataStore<Preferences>`:
   - Stores: `serverUrl: String?`, encrypted `apiToken: String?`, `clientDeviceId: String` (auto-generated UUIDv4 persisted once per install), `registeredPushDeviceId: String?`, `registeredPushEndpoint: String?`, `lastNotificationSyncIso: String?`.
   - Exposes `sessionFlow: Flow<StoredSession?>`, `saveSession(url, token)`, `clearSession()`, and push registration state helpers.
3. Implement `PairingUriParser.kt`:
   - Parses `caviar://pair?url=<encoded>&token=<encoded>`, validates `http://` or `https://` scheme and non-blank token, trims trailing slashes from `url`, and returns `Result<PairingCredentials>`.

### 3. API Client, DTOs & SSE Stream (`data/api/`)

1. Hand-maintained `kotlinx.serialization` DTOs (`ignoreUnknownKeys = true`, `explicitNulls = false`) under `data/api/dto/` matching Caviar's exact `/api/v1/*` JSON shapes:
   - `AuthDtos.kt`: `AuthMeResponse`, `HealthResponse`, `ApiErrorResponse`.
   - `NotificationDtos.kt`: `NotificationDto`, `NotificationListResponse`, `MarkAllReadResponse`, `RegisterPushDeviceRequest`, `PushDeviceDto`.
   - `JobDtos.kt`: `JobSummaryDto`, `JobListResponse`, `JobDetailDto`, `HistoryEntryDto`, `HistoryDetailDto`, `RetryJobRequest`, `UploadedFileDto`, plus typed parser models for `waiting_prompt` (`UserPromptSpec`: `kind`, `title`, `message`, `links`, `fields`, `accepted_extensions`, `allow_multiple_files`, `details`).
   - `FinanceDtos.kt`: `InvoiceDto`, `InvoiceAllocationDto`, `InvoiceInput`, `PayInvoiceRequest`, `PayInvoiceResponse`, `LedgerRowDto`, `BudgetDto`, `BudgetStatusDto`, `AccountDto`, `CategoryDto`, `FinanceUserDto`.
   - `PackageDtos.kt`: `PackageDto`, `UpdatePackageStatusRequest`.
   - `TicketDtos.kt`: `TicketEventDto`, `EventTicketDto`, `UpdateTicketEventStatusRequest`.
2. `DynamicBaseUrlInterceptor.kt` & `BearerAuthInterceptor.kt`:
   - Dynamically rewrites every Retrofit request's scheme/host/port/path-prefix from the active `StoredSession.serverUrl` and attaches `Authorization: Bearer <token>`, so switching servers or re-pairing works immediately without rebuilding Koin/Retrofit.
3. `CaviarApi.kt` (Retrofit interface) covering all endpoints needed by Tasks 05–08:
   - `GET /api/v1/auth/me`
   - `GET /api/v1/notifications`, `POST /api/v1/notifications/{id}/read`, `POST /api/v1/notifications/read-all`, `DELETE /api/v1/notifications/{id}`
   - `POST /api/v1/devices/push`, `DELETE /api/v1/devices/push/{id}`, `GET /api/v1/devices/push`
   - `GET /api/v1/jobs`, `GET /api/v1/jobs/{id}`, `POST /api/v1/jobs/{id}/resume` (JSON body + `@Multipart` overload for `file_upload`), `POST /api/v1/jobs/{id}/retry`, `POST /api/v1/jobs/{id}/cancel`, `POST /api/v1/jobs/{id}/dismiss`
   - `GET /api/v1/history`, `GET /api/v1/history/{id}`
   - `GET /api/v1/finance/invoices`, `PUT /api/v1/finance/invoices/{id}`, `POST /api/v1/finance/invoices/{id}/pay`, `GET /api/v1/finance/ledger`, `GET /api/v1/finance/budgets/status`, `GET /api/v1/finance/accounts`, `GET /api/v1/finance/categories`, `GET /api/v1/finance/users`
   - `GET /api/v1/packages`, `POST /api/v1/packages/{id}/status`
   - `GET /api/v1/tickets/events`, `POST /api/v1/tickets/events/{id}/status`
   - `GET /api/v1/files/{id}` (`@Streaming ResponseBody`)
4. `SseClient.kt` (using `okhttp-sse`):
   - Connects to `GET /api/v1/stream` while the app is in the foreground, emits parsed `SseSignal` (`DomainChanged(domain)`, `JobChanged`, `Resync`) into a `SharedFlow`, with exponential backoff reconnect (2s → 30s) when connectivity drops.

### 4. Offline Room Cache & Ticket File Cache (`data/local/`)

1. `CaviarDatabase.kt` (Room database, `version = 1`) with entities & DAOs storing offline read snapshots of all 5 sections:
   - `CachedNotificationEntity` & `NotificationDao`
   - `CachedJobEntity` & `CachedHistoryEntity` & `JobDao` (stores summary columns + JSON detail blob for `waiting_prompt`, `trace`, `last_error`)
   - `CachedInvoiceEntity`, `CachedLedgerRowEntity`, `CachedBudgetStatusEntity`, `CachedFinanceMetaEntity` (accounts/categories/users) & `FinanceDao`
   - `CachedPackageEntity` & `PackageDao`
   - `CachedEventEntity` & `CachedTicketEntity` (including `localFilePath: String?` for downloaded ticket PDFs/images) & `EventDao`
2. `OfflineFileCache.kt`:
   - Downloads files via `GET /api/v1/files/{id}` into `context.filesDir/ticket_cache/<file_id>.<ext>` (persistent for tickets) and `context.cacheDir/invoice_cache/<file_id>.<ext>` (for invoice PDFs).
   - Provides `downloadTicketFile(fileId, fileName, mimeType)`, `getCachedTicketFile(fileId)`, and `clearCache()`.
   - When syncing Events, automatically pre-downloads `file`-kind tickets for `upcoming` events (bounded, e.g., up to 20 MB per file, skipping already-cached IDs) so tickets open with zero signal at venues/airports.
3. `SyncRepository.kt`:
   - Exposes `Flow`s straight from Room DAOs (offline-first UI reads!) and `refreshAll()`, `refreshInbox()`, `refreshFinance()`, `refreshPackages()`, `refreshEvents()`, `refreshJobs()` methods that update Room atomically inside transactions and swallow/return network errors cleanly without wiping cached data.
   - `clearAllLocalData()` clears Room tables + cached files on Disconnect.
4. `CaviarApp.kt` (`Application` subclass) initializing Koin modules (`networkModule`, `storageModule`, `repositoryModule`).

### 5. Unit Tests (`android/app/src/test/`)
1. `PairingUriParserTest.kt`: valid URIs (with ports, subpaths, trailing slashes, special chars), invalid schemes, missing token/url.
2. `DtoSerializationTest.kt`: deserialize realistic JSON payloads matching Caviar's OpenAPI fixtures for `NotificationListResponse`, `JobDetailDto` (including all 3 `waiting_prompt` kinds), `InvoiceDto`, `LedgerRowDto`, `BudgetStatusDto`, `PackageDto`, `TicketEventDto`.
3. `CaviarApiMockTest.kt` (using `MockWebServer`): verifies `DynamicBaseUrlInterceptor`, `BearerAuthInterceptor`, `GET /api/v1/notifications`, `POST /api/v1/devices/push`, and error parsing.

---

## Verification

```bash
(cd android && ./gradlew testDebugUnitTest lintDebug assembleDebug)
```
