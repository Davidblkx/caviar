# Task 03: Web Settings QR Code Pairing for API Tokens

## Dependencies
- None.

## Goal
Reuse Caviar's existing QR code SVG renderer to show an optional mobile pairing QR code inside the one-time "Token created" modal in Web Settings (`ApiTokensTab`), encoding the server URL (pre-filled from `window.location.origin` and editable before scanning) and the newly created Bearer token.

---

## Detailed Changes

### 1. Promote `QrCodeSvg` to Shared Component (`web/src/components/QrCodeSvg.tsx`)

1. Move `web/src/features/tickets/QrCodeSvg.tsx` to `web/src/components/QrCodeSvg.tsx` (or keep a thin re-export if convenient, updating `web/src/features/tickets/` imports directly).
2. Add an optional `ariaLabel?: string` prop defaulting to `"QR code"` (pass `ariaLabel="Ticket QR code"` from the tickets caller and `ariaLabel="Mobile pairing QR code"` from `ApiTokensTab`).

### 2. Pairing QR Inside `CopyOnceModal` (`web/src/features/settings/ApiTokensTab.tsx`)

1. Pass `scope` alongside `name` and `token` into `CopyOnceModal` (from `CreateTokenForm`'s `onCreated(res.name, res.token, res.scope)`).
2. Add a clean "Pair Android app" section below the copyable token input in `CopyOnceModal`:
   - State `serverUrl` initialized to `window.location.origin.replace(/\/+$/, "")`.
   - Editable text input labeled **"Server URL"** with helper hint `"Change this if your phone reaches Caviar via a different URL (e.g. Tailscale or LAN IP)."`
   - Validate that trimmed `serverUrl` starts with `http://` or `https://` (show inline validation text if invalid and hide the QR code until valid).
   - Build the pairing URI:
     ```ts
     const normalizedUrl = serverUrl.trim().replace(/\/+$/, "");
     const pairingUri = `caviar://pair?url=${encodeURIComponent(normalizedUrl)}&token=${encodeURIComponent(token)}`;
     ```
   - Render `<QrCodeSvg value={pairingUri} size={184} ariaLabel="Mobile pairing QR code" />` centered on a crisp white card so it scans reliably in dark and light themes.
   - If `scope !== "full"`, display a subtle muted note: `"Tip: The Android app needs a Full-scope token to approve prompts, mark items read, and register push notifications."` (still showing the QR code for all scopes per locked-in decision).
3. Update `SCOPES` description in `ApiTokensTab.tsx` slightly if needed so `full` mentions the mobile app alongside the dashboard (e.g. `"Everything the dashboard and Android app can do (browser-only settings excluded)."`).

### 3. Tests / Checks
- Verify TypeScript compilation, ESLint, and Vite production build pass cleanly.
- Manually verify (or add a small unit test if a test runner exists; `web/` currently uses `lint`, `typecheck`, `build`) that `pairingUri` encodes special characters in URL/token cleanly and strips trailing slashes from `serverUrl`.

---

## Verification

```bash
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
