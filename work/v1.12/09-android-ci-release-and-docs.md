# Task 09: Android CI, GitHub Releases Workflow & Documentation

## Dependencies
- [Task 08](./08-android-events-tickets-and-jobs.md) (Complete Android app passing `./gradlew testDebugUnitTest lintDebug assembleDebug`).

## Goal
Add path-filtered Android CI and signed GitHub Releases workflows (`android-v*`) running on GitHub Actions Free, document the Android release process in `docs/create-release.md`, write a user setup guide (`docs/android.md` covering installation, Obtainium, QR pairing, and UnifiedPush), and update `AGENTS.md` and `README.md`.

---

## Detailed Changes

### 1. Path-Filtered Android CI (`.github/workflows/android-ci.yml`)

Create `.github/workflows/android-ci.yml`:
- Triggers:
  ```yaml
  on:
    push:
      branches: [main]
      paths:
        - "android/**"
        - ".github/workflows/android-ci.yml"
    pull_request:
      paths:
        - "android/**"
        - ".github/workflows/android-ci.yml"
  ```
- Concurrency group `android-ci-${{ github.ref }}` (`cancel-in-progress: true`), `permissions: { contents: read }`.
- Job `android` on `ubuntu-latest`:
  1. `actions/checkout@v4`
  2. `actions/setup-java@v4` (`distribution: temurin`, `java-version: 21`)
  3. `gradle/actions/setup-gradle@v4` (handles Gradle caching automatically)
  4. Verify Android SDK / licenses if needed, then run under `working-directory: android`:
     ```bash
     ./gradlew testDebugUnitTest lintDebug assembleDebug
     ```
  5. Upload lint report artifact on failure for easy debugging.

### 2. Android Signed APK Release Workflow (`.github/workflows/release-android.yml`)

Create `.github/workflows/release-android.yml` following the independent-tag pattern of `.github/workflows/release-proton-bridge.yml`:
- Triggers:
  ```yaml
  on:
    release:
      types: [published]
    workflow_dispatch:
      inputs:
        tag:
          description: "Release tag to build and attach APK to (e.g. android-v0.1.0)"
          required: true
  ```
  (Filter job with `if: github.event_name == 'workflow_dispatch' || startsWith(github.event.release.tag_name, 'android-v')` so `v*` server releases and `proton-bridge-v*` releases do **not** run Android builds!)
- Permissions: `contents: write` (to attach the signed APK and SHA-256 checksum to the GitHub Release).
- Steps on `ubuntu-latest`:
  1. Checkout the release tag ref (`github.event.release.tag_name` or `inputs.tag`).
  2. Set up JDK 21 (`actions/setup-java@v4`) + `gradle/actions/setup-gradle@v4`.
  3. Decode signing keystore from GitHub Actions Secrets:
     - `ANDROID_KEYSTORE_BASE64` → `$RUNNER_TEMP/caviar-release.jks`
     - `ANDROID_KEYSTORE_PASSWORD` → `CAVIAR_KEYSTORE_PASSWORD`
     - `ANDROID_KEY_ALIAS` → `CAVIAR_KEY_ALIAS`
     - `ANDROID_KEY_PASSWORD` → `CAVIAR_KEY_PASSWORD`
     - Fail with a clear message if any signing secret is missing.
  4. Build signed release APK:
     ```bash
     cd android
     CAVIAR_KEYSTORE_PATH="$RUNNER_TEMP/caviar-release.jks" ./gradlew assembleRelease
     ```
  5. Rename output APK deterministically to `caviar-${TAG}.apk` (e.g. `caviar-android-v0.1.0.apk`) and generate `caviar-${TAG}.apk.sha256`.
  6. Attach both files to the GitHub Release via `gh release upload "$TAG" ... --clobber` using `GH_TOKEN: ${{ secrets.GITHUB_TOKEN }}`.
  7. Always delete `$RUNNER_TEMP/caviar-release.jks` in an `if: always()` cleanup step.

### 3. Release Process Documentation (`docs/create-release.md`)

1. Add **Android companion app** row to the **Release Matrix** table:
   - Target: **Android companion app**
   - Artifact: Signed GitHub Release APK (`caviar-android-vX.Y.Z.apk` + `.sha256`)
   - Workflow: `.github/workflows/release-android.yml`
   - Tag Format: `android-vX.Y.Z`
   - Mark as Repo "Latest" Release?: **No** (`--latest=false`)
2. Add a new numbered section **"3. Releasing the Android Companion App (`android-v*`)"**:
   - One-time setup: generating the release keystore locally, backing it up safely (needed for future F-Droid Reproducible Builds / IzzyOnDroid), and adding the 4 GitHub Actions Secrets (`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`).
   - Release steps: bump `versionCode` (+1) and `versionName` (`X.Y.Z`) in `android/app/build.gradle.kts`, run `(cd android && ./gradlew testDebugUnitTest lintDebug assembleDebug)`, commit and push to `main`, wait for `android-ci.yml`, then publish via `gh release create android-vX.Y.Z --target main --latest=false --title "Android vX.Y.Z" --notes "..."` (never raw `git tag`), and verify the signed APK is attached to the release.

### 4. User & Developer Documentation (`docs/android.md`, `README.md`, `AGENTS.md`)

1. Create `docs/android.md`:
   - Installing from GitHub Releases (direct APK sideload or automatic updates with **Obtainium** pointing to the repository with tag filter `android-v`).
   - Pairing with Caviar (creating a `full`-scoped API token in Settings → scanning the pairing QR code, or manual URL/token entry; notes for Tailscale/LAN and self-signed HTTPS).
   - Setting up instant background push notifications via **UnifiedPush**:
     - Installing **Sunup** or **ntfy** (from F-Droid / GitHub) on Android.
     - Selecting the distributor in Caviar Android Settings → Notifications.
     - Explaining the privacy-preserving wake-up ping model and the automatic 15-minute WorkManager fallback.
     - Example workflow snippet using the `notify` node before `await_validation`.
   - Galaxy Z Fold 7 & offline ticket usage notes.
   - Local development instructions (`ANDROID_HOME`, JDK 21, `./gradlew testDebugUnitTest lintDebug assembleDebug`).
2. Update `README.md`:
   - Add `android/` to the **Repository Structure** table.
   - Add `[Android Companion App](docs/android.md)` to the **Documentation** section.
3. Update `AGENTS.md`:
   - Mention `android/` under **Workspace Structure & Crate Boundaries** (pure Kotlin + Jetpack Compose, 100% FOSS / F-Droid-ready, released independently via `android-v*`).
   - Add `(cd android && ./gradlew testDebugUnitTest lintDebug assembleDebug)` to the **Verification Checklist** when touching `android/`.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
(cd android && ./gradlew testDebugUnitTest lintDebug assembleDebug)
```
