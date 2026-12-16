# Task 02: Mascot Favicon & Brand Icon

## Dependencies
None.

## Goal
Use the new Caviar mascot (`assets/favicon.ico` and `assets/caviar-256.png`) as the webapp favicon and replace the placeholder `Briefcase` Lucide SVG icon next to the "Caviar" title in both the sidebar (`AppShell`) and the login screen (`LoginPage`).

---

## Part 1: Copy Web Assets into `web/public/`

Note: `deploy/Dockerfile` copies only `web/` (`COPY web ./`) into the `web-builder` stage, so Vite must serve these from `web/public/` (keep `assets/` at the repo root untouched as the source masters).

1. Create `web/public/` and copy:
   - `assets/favicon.ico` → `web/public/favicon.ico`
   - `assets/caviar-256.png` → `web/public/caviar-256.png`
   - Do **not** copy the 5.6 MB `assets/caviar.png` into `web/public/` so the built static bundle stays lean.

---

## Part 2: Wire Favicon in `web/index.html`

In `web/index.html`, inside `<head>`, add favicon and touch-icon links right after `<title>Caviar</title>`:

```html
    <link rel="icon" href="/favicon.ico" sizes="any" />
    <link rel="icon" type="image/png" href="/caviar-256.png" />
    <link rel="apple-touch-icon" href="/caviar-256.png" />
```

Note: Check `crates/caviar-server/src/lib.rs` to confirm `ServeDir` serves `/favicon.ico` and `/caviar-256.png` from `web/dist/` before falling back to `index.html` (it already uses `ServeDir::new(dir).fallback(ServeFile::new(index))`, which serves any real file in `web/dist/` directly).

---

## Part 3: Replace Brand Icon in `AppShell.tsx` and `LoginPage.tsx`

1. **`web/src/components/AppShell.tsx`**:
   - Remove the unused `Briefcase` import from `lucide-react`.
   - In the sidebar header (around line 87–90):
     ```tsx
     <div className="flex h-12 items-center gap-2 border-b border-subtle px-4">
       <img
         src="/caviar-256.png"
         alt=""
         aria-hidden="true"
         className="size-6 shrink-0 rounded object-contain"
       />
       {!collapsed && <span className="font-semibold tracking-wide text-bright">Caviar</span>}
     </div>
     ```
   - Verify the collapsed sidebar (`w-14` = 56px, `px-4` = 32px horizontal padding → 24px content width = `size-6`) centers the 24px icon cleanly without horizontal overflow.

2. **`web/src/pages/LoginPage.tsx`**:
   - Remove the unused `Briefcase` import from `lucide-react`.
   - In the login form header (around line 49–52):
     ```tsx
     <div className="flex items-center gap-2.5">
       <img
         src="/caviar-256.png"
         alt=""
         aria-hidden="true"
         className="size-7 shrink-0 rounded object-contain"
       />
       <h1 className="text-lg font-semibold text-bright">Caviar</h1>
     </div>
     ```

3. Search `web/src/` for any other `Briefcase` usages to verify no other brand-title icon was missed.

---

## Files to Touch
- `web/public/favicon.ico` (new, copied from `assets/favicon.ico`)
- `web/public/caviar-256.png` (new, copied from `assets/caviar-256.png`)
- `web/index.html`
- `web/src/components/AppShell.tsx`
- `web/src/pages/LoginPage.tsx`

## Verification
```bash
cd web && npm run typecheck && npm run lint && npm run build
ls -la web/dist/favicon.ico web/dist/caviar-256.png
```
