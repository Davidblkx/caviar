# Creating a Release

Caviar has three independent releases: two Docker images on GitHub Container Registry (GHCR) and an Android app.

1. **Main Caviar image**: `ghcr.io/davidblkx/caviar` (`.github/workflows/release.yml`)
2. **Proton Mail Bridge sidecar image**: `ghcr.io/davidblkx/caviar/protonmail-bridge` (`.github/workflows/release-proton-bridge.yml`)
3. **Android companion app**: signed APK attached to its GitHub Release (`.github/workflows/release-android.yml`)

> [!IMPORTANT]
> **Never create and push release tags manually.**
>
> Do **not** run `git tag ...` followed by `git push origin <tag>` (or `git push --tags`) to publish a release.
>
> For visibility and changelog history, **all releases must be created through GitHub's Release mechanism** (GitHub CLI `gh release create`, GitHub REST API, or the GitHub Web UI) targeting `main`. When a GitHub Release is published, GitHub automatically creates the git tag on `main`, which in turn triggers the matching GitHub Actions release workflow to build and publish the versioned Docker image or APK.
>
> Pushing raw tags directly skips GitHub Releases and leaves the repository's Releases page empty or out of sync.

---

## Release Matrix

| Target | Artifact | Built From | Workflow | Tag Format | Published on Release | Mark as Repo "Latest" Release? |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Caviar (main)** | `ghcr.io/davidblkx/caviar` | `deploy/Dockerfile` | `.github/workflows/release.yml` | `vX.Y.Z` | `<X.Y.Z>`, `<X.Y>`, `sha-<shortsha>` *(plus `latest` on `main` pushes)* | **Yes** (default) |
| **Proton Mail Bridge sidecar** | `ghcr.io/davidblkx/caviar/protonmail-bridge` | `deploy/protonmail-bridge/Dockerfile` | `.github/workflows/release-proton-bridge.yml` | `proton-bridge-vX.Y.Z` | `<X.Y.Z>`, `sha-<shortsha>` *(plus `latest` on matching `main` pushes)* | **No** (`--latest=false`) |
| **Android companion app** | Signed APK on the GitHub Release | `android/` | `.github/workflows/release-android.yml` | `android-vX.Y.Z` | `caviar-android-vX.Y.Z.apk`, `caviar-android-vX.Y.Z.apk.sha256` | **No** (`--latest=false`) |

---

## 1. Releasing the Main Caviar Docker Image (`caviar`)

### Step 1 — Verify `main` is ready

Ensure your working tree is clean and synced with `origin/main`, and that all changes intended for the release are already merged into `main`:

```bash
git checkout main
git pull --ff-only origin main
git status
```

### Step 2 — Bump versions and regenerate derived files

Replace `X.Y.Z` with the target SemVer version (for example, `1.5.0`):

1. Update `[workspace.package].version` in `Cargo.toml` to `"X.Y.Z"` (all workspace crates inherit `version.workspace = true`).
2. Update `"version"` in `web/package.json` to `"X.Y.Z"` (`web/bun.lock` does not duplicate the root package version, so it stays unchanged unless dependencies changed).
3. Refresh `Cargo.lock` and regenerate the OpenAPI spec and TypeScript schema (required because `web/openapi.json` embeds `info.version` from Cargo, and CI's `api-schema` job fails if stale):

   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   (cd web && bun --bun run gen:api)
   ```

4. Note the GitHub issues that ship in this release, from `work/next_release.md` and `work/vX.Y/index.md`. Step 7 closes them.
5. Reset `work/next_release.md` for the next version: remove everything that ships in this release and keep anything that does not (a patch release may ship none of it). When nothing is left, the file is just:

   ```markdown
   # Next release (vX.Y.Z)

   High-level view of the next release. See [`docs/development-workflow.md`](../docs/development-workflow.md) for how it is used.

   # Features
   ```

### Step 3 — Run all verification checks

Run the full Rust and Web verification checks before committing:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

### Step 4 — Commit and push the version bump to `main` (no tags)

Commit the version bump and generated files, then push to `main`:

```bash
git add Cargo.toml Cargo.lock web/package.json web/openapi.json web/src/api/schema.d.ts work/next_release.md
git commit -m "vX.Y.Z: <short release summary>"
git push origin main
```

Do not write `Closes #N` in the commit message: it would close the issue on push, before the release exists.

Wait for `.github/workflows/ci.yml` to pass on `main` before publishing the release.

### Step 5 — Create and publish the GitHub Release

Publish the release through GitHub so GitHub creates the `vX.Y.Z` tag on `main`:

**Option A — GitHub CLI (`gh`)**

```bash
gh release create vX.Y.Z \
  --target main \
  --title "vX.Y.Z" \
  --notes "<changelog / summary of changes since the previous v* release>"
```

*(You can also pass `--notes-file <path>` or `--generate-notes`.)*

**Option B — GitHub Web UI**

1. Open `https://github.com/Davidblkx/caviar/releases/new`.
2. Click **Choose a tag**, enter `vX.Y.Z`, and select **Create new tag: vX.Y.Z on publish**.
3. Set **Target** to `main`.
4. Set the **Release title** (e.g., `vX.Y.Z`) and write clear release notes summarizing the changes.
5. Keep **Set as the latest release** checked.
6. Click **Publish release**.

### Step 6 — Verify the published release and Docker build

1. Confirm `vX.Y.Z` is visible on the GitHub **Releases** page and its tag points to the release commit on `main`.
2. Confirm the **Release Caviar Docker Image** workflow (`.github/workflows/release.yml`) ran for tag `vX.Y.Z` and pushed `ghcr.io/davidblkx/caviar:X.Y.Z` and `ghcr.io/davidblkx/caviar:X.Y` (and that `deploy-vps` succeeded if `VPS_DEPLOY_ENABLED` is enabled).

### Step 7 — Close the shipped issues

Only once the release is published, close each issue noted in Step 2 whose fix or feature is in it:

```bash
gh issue close <number> --reason completed
```

Leave an issue open if only part of it shipped.

---

## 2. Releasing the Proton Mail Bridge Sidecar Image (`caviar/protonmail-bridge`)

The Proton Mail Bridge sidecar image (`ghcr.io/davidblkx/caviar/protonmail-bridge`) is released independently from the main Caviar image using `proton-bridge-v*` tags.

### Step 1 — Verify `main` is ready

Ensure your working tree is clean and up to date with `origin/main`, with all intended changes under `crates/caviar-proton-sidecar/` and `deploy/protonmail-bridge/` merged:

```bash
git checkout main
git pull --ff-only origin main
git status
```

### Step 2 — Update upstream version (if applicable)

- If you are updating the bundled upstream Proton Mail Bridge binary, update `ARG PROTON_BRIDGE_VERSION=v...` in `deploy/protonmail-bridge/Dockerfile`.
- **Do not bump `[workspace.package].version` in root `Cargo.toml`** for a standalone sidecar release. `crates/caviar-proton-sidecar/Cargo.toml` inherits the workspace version, and modifying root `Cargo.toml` would also trigger the main Caviar release workflow on `main`.

### Step 3 — Run verification checks

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p caviar-proton-sidecar
```

### Step 4 — Commit and push any pending changes to `main` (no tags)

If you made changes (such as bumping `PROTON_BRIDGE_VERSION` or sidecar code), commit and push them to `main` and wait for CI to pass:

```bash
git push origin main
```

### Step 5 — Create and publish the GitHub Release

Publish the release through GitHub so GitHub creates the `proton-bridge-vX.Y.Z` tag on `main`.

> [!WARNING]
> **Do not mark `proton-bridge-v*` releases as the repository's "Latest" release.**
> Always pass `--latest=false` (or uncheck **Set as the latest release** in the GitHub UI) so the main `caviar` release (`vX.Y.Z`) stays the repository's Latest release on GitHub.

**Option A — GitHub CLI (`gh`)**

```bash
gh release create proton-bridge-vX.Y.Z \
  --target main \
  --title "proton-bridge-vX.Y.Z" \
  --latest=false \
  --notes "<summary of sidecar changes and/or bundled PROTON_BRIDGE_VERSION update>"
```

**Option B — GitHub Web UI**

1. Open `https://github.com/Davidblkx/caviar/releases/new`.
2. Click **Choose a tag**, enter `proton-bridge-vX.Y.Z`, and select **Create new tag: proton-bridge-vX.Y.Z on publish**.
3. Set **Target** to `main`.
4. Set the **Release title** (e.g., `proton-bridge-vX.Y.Z`) and write release notes (include the bundled `PROTON_BRIDGE_VERSION` if relevant).
5. **Uncheck** **Set as the latest release**.
6. Click **Publish release**.

### Step 6 — Verify the published release and Docker build

1. Confirm `proton-bridge-vX.Y.Z` is visible on the GitHub **Releases** page, is **not** marked as the repo's Latest release, and its tag points to the intended commit on `main`.
2. Confirm the **Release Proton Mail Bridge Sidecar Image** workflow (`.github/workflows/release-proton-bridge.yml`) ran for tag `proton-bridge-vX.Y.Z` and pushed `ghcr.io/davidblkx/caviar/protonmail-bridge:X.Y.Z`.

---

## 3. Releasing the Android Companion App (`android-v*`)

The app in `android/` has its own version, independent of the server's.

### One-time setup — the signing key

Android only installs an update that is signed with the same key as the installed app. **If the key is lost, everyone has to uninstall the app before they can install a new version.**

1. Create the keystore on your own computer, outside the repository. `keytool` asks for one password, which protects both the keystore and the key:

   ```bash
   keytool -genkeypair -keystore caviar-release.jks -alias caviar \
     -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Caviar"
   ```

2. Back up `caviar-release.jks` and its password in two safe places, such as a password manager and an offline disk. Publishing on F-Droid or IzzyOnDroid later needs the same key. Never commit it.
3. Add the secrets the workflow uses. The last three commands ask for the value:

   ```bash
   base64 -w0 caviar-release.jks | gh secret set ANDROID_KEYSTORE_BASE64
   gh secret set ANDROID_KEYSTORE_PASSWORD
   gh secret set ANDROID_KEY_ALIAS      # caviar
   gh secret set ANDROID_KEY_PASSWORD   # the same password
   ```

### Step 1 — Bump the version

In `android/app/build.gradle.kts`, add 1 to `versionCode` and set `versionName` to `"X.Y.Z"`. Android refuses updates whose `versionCode` is not higher, and the workflow fails if `versionName` does not match the tag. The first release (`0.1.0`, code `1`) needs no bump.

Do not bump `Cargo.toml` or `web/package.json` for a release of the app only.

### Step 2 — Run verification checks

```bash
(cd android && ./gradlew testDebugUnitTest lintDebug assembleDebug)
```

If the app needs new server endpoints, release the server first.

### Step 3 — Commit and push to `main` (no tags)

```bash
git add android/app/build.gradle.kts
git commit -m "android vX.Y.Z: <short release summary>"
git push origin main
```

Wait for `.github/workflows/android-ci.yml` to pass on `main`.

### Step 4 — Create and publish the GitHub Release

```bash
gh release create android-vX.Y.Z \
  --target main \
  --title "Android vX.Y.Z" \
  --latest=false \
  --notes "<summary of changes, and the server version it needs>"
```

Keep the title in this form: Obtainium users filter the releases by it. In the GitHub Web UI, enter the tag `android-vX.Y.Z`, target `main`, and **uncheck** **Set as the latest release**.

### Step 5 — Verify the published release

1. Confirm the **Release Android App** workflow passed and attached `caviar-android-vX.Y.Z.apk` and its `.sha256` file to the release, and that the release is **not** marked as Latest.
2. Install the APK over the previous version on a phone: this proves that it was signed with the right key.

If the workflow failed for a reason outside the code, such as a missing secret, fix that and run it again for the same tag: `gh workflow run release-android.yml -f tag=android-vX.Y.Z`.

---

## 4. If `gh` CLI or GitHub API Access Is Unavailable (Agent Rule)

If an AI agent or contributor does not have an authenticated `gh` CLI or GitHub API token in the current environment:

1. **Never fall back to `git tag` + `git push origin <tag>`.**
2. Complete all preparation steps (version bumps if applicable, verification checks, committing and pushing to `main`).
3. Stop and ask the maintainer to publish the GitHub Release, providing:
   - Exact tag name (`vX.Y.Z`, `proton-bridge-vX.Y.Z` or `android-vX.Y.Z`)
   - Target branch (`main`) and commit SHA
   - Whether **Set as the latest release** should be enabled (`true` for `caviar`, `false` for `caviar/protonmail-bridge` and the Android app)
   - Release title and ready-to-paste release notes
   - The exact `gh release create` command and link (`https://github.com/Davidblkx/caviar/releases/new`)
   - The issues to close once it is published

---

## Common Mistakes to Avoid

- **Closing issues before the release is published**: Includes `Closes #N` in a commit message. An open issue means "not released yet".
- **Creating/pushing tags locally (`git tag` + `git push`)**: Bypasses GitHub Releases and hides releases from the repository's Releases page.
- **Marking `proton-bridge-v*` or `android-v*` as "Latest"**: Replaces the main Caviar release as the repository's highlighted Latest release.
- **Skipping `export_openapi` after a Caviar version bump**: `web/openapi.json` embeds the workspace version and will fail the CI `api-schema` freshness check.
- **Bumping root `Cargo.toml` for a standalone sidecar release**: Unnecessarily triggers `.github/workflows/release.yml` for the main Caviar image.
- **Forgetting `versionCode` in an Android release**: Phones refuse to install an APK whose `versionCode` is not higher than the installed one.
