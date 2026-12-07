# M3.4 — Tabbed Settings (Schema Config, Proton Bridge, API Tokens, Dedup)

## Goal
Build the tabbed Settings screen driven dynamically by `GET /api/v1/config`'s schema (avoiding endless scrolling, properly handling `"**HIDDEN**"` secrets), alongside dedicated tabs for **Proton Bridge**, **API Tokens**, and **Deduplication Keys**.

## Prerequisites
- M3.1

## Files to Create / Modify
- **Modify**: `web/src/pages/SettingsPage.tsx`
- **Create**:
  - `web/src/features/settings/ConfigSectionTab.tsx` (renders one schema section's fields cleanly)
  - `web/src/features/settings/ProtonBridgeTab.tsx`
  - `web/src/features/settings/ApiTokensTab.tsx`
  - `web/src/features/settings/DedupKeysTab.tsx`

## Detailed Specification

1. **Tabbed Navigation (`SettingsPage.tsx`)**:
   - Queries `GET /api/v1/config` and groups `schema` entries by unique `section` name in order (e.g., `General`, `Engine`, `Proton Bridge`, `OpenRouter`, `Telegram`, plus any future node sections).
   - Renders clean horizontal/vertical inner tabs:
     - One tab per dynamic config `section` (with unsaved-changes dot if dirty).
     - Dedicated **Proton Bridge Auth** section (either merged cleanly onto the `Proton Bridge` tab right alongside `sidecar_url` / `sidecar_token`, or as its own tab — merging sidecar config + live auth status/login on one `Proton Bridge` tab is super ergonomic!).
     - **API Tokens** tab.
     - **Deduplication** tab.

2. **Schema-Driven Config & `"**HIDDEN**"` Secret UX (`ConfigSectionTab.tsx`)**:
   - Renders each `ConfigFieldSchema` in the selected section:
     - `String` (non-secret): text input.
     - `String` (`is_secret: true`):
       - Shows a clear status pill: **"Configured"** (green) when server returned `"**HIDDEN**"`, or **"Not set"** (muted) when empty.
       - Displays a password input pre-filled with placeholder `"•••••••• (unchanged)"` — unless the user types a new value, the outgoing `PUT /api/v1/config` payload sends `"**HIDDEN**"` so the server preserves the secret.
       - Includes an explicit **"Clear"** button that sets the field to `""` so the user can intentionally remove a saved secret.
     - `Int` / `Float`: numeric input with `min`/`max` validation hints.
     - `Bool`: toggle switch.
     - `Enum`: `<select>` dropdown.
   - Single **Save Changes** + **Reset** bar calling `PUT /api/v1/config` and displaying a success/error toast.

3. **Proton Bridge Tab (`ProtonBridgeTab.tsx`)**:
   - Queries `GET /api/v1/integrations/proton/status` showing reachable/authenticated/IMAP-ready badges, active Proton account email, and any error banner + **Refresh Status** button.
   - When not authenticated: renders ephemeral login form (`email`, `password`, optional `totp`, optional `mailbox_password`) submitting `POST /api/v1/integrations/proton/auth` (explicitly noting credentials are never saved by Caviar).
   - When authenticated: shows **Logout Bridge** button (`POST /api/v1/integrations/proton/logout`).

4. **API Tokens Tab (`ApiTokensTab.tsx`)**:
   - Lists existing tokens (`name`, `scope` badge: `read_only` / `trigger` / `full`, `token_prefix`, `last_used_at`, `expires_at`, `revoked_at`) with **Revoke** button (`DELETE /api/v1/tokens/{id}`).
   - **Create Token** form (`name`, `scope` selector with clear descriptions for mobile read-only vs webhook trigger vs full, optional expiry days) → opens a **Copy-Once Modal** showing the full `cvr_...` token with a Copy button and warning that it cannot be viewed again.

5. **Deduplication Keys Tab (`DedupKeysTab.tsx`)**:
   - Filterable list (`scope` filter) from `GET /api/v1/dedup` showing `scope`, `key`, `created_at`, `expires_at`, and a **Delete** button (`DELETE /api/v1/dedup/{scope}/{key}`) so the user can easily re-process an email or item if needed.

## Verification
```bash
cd web
npm run lint
npm run typecheck
npm run build
```
Once green, check off **M3.4** in `work/index.md`.
