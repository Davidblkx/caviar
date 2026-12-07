# M0.3 — React + TypeScript Frontend Skeleton & Zed OneDark Theme

## Goal
Scaffold the `web/` desktop SPA using Vite, React, TypeScript, Tailwind CSS, React Router, and TanStack Query with the Zed OneDark default theme, OneLight alternate theme, and collapsible lateral sidebar shell.

## Prerequisites
- M0.1

## Files to Create / Modify
- **Modify**: `.gitignore` (ensure `web/node_modules`, `web/dist` are ignored)
- **Create**:
  - `web/package.json`, `web/tsconfig.json`, `web/vite.config.ts`, `web/index.html`, `web/eslint.config.js`
  - `web/src/main.tsx`, `web/src/App.tsx`
  - `web/src/themes/tokens.css` (Zed OneDark default + OneLight theme tokens)
  - `web/src/themes/ThemeContext.tsx`
  - `web/src/components/AppShell.tsx` (collapsible lateral sidebar + top bar + responsive layout)
  - Placeholder route pages under `web/src/pages/`: `DashboardPage.tsx`, `ActionNeededPage.tsx`, `WorkflowsPage.tsx`, `JobsPage.tsx`, `FinancePage.tsx`, `PackagesPage.tsx`, `SettingsPage.tsx`, `LoginPage.tsx`

## Detailed Specification

1. **Tooling & Dependencies (`web/package.json`)**:
   - Runtime deps: `react`, `react-dom`, `react-router-dom`, `@tanstack/react-query`, `lucide-react`
   - Dev deps: `vite`, `@vitejs/plugin-react`, `typescript`, `@types/react`, `@types/react-dom`, `tailwindcss`, `@tailwindcss/vite`, `eslint`, `@eslint/js`, `typescript-eslint`, `eslint-plugin-react-hooks`
   - Scripts:
     - `"dev": "vite"`
     - `"build": "vite build"`
     - `"typecheck": "tsc --noEmit"`
     - `"lint": "eslint src"`
   - `vite.config.ts`:
     - Proxy `/api` and `/healthz` to `http://127.0.0.1:8080` during `vite dev`.
     - Build output to `web/dist`.

2. **Semantic Theme Tokens (`web/src/themes/tokens.css`)**:
   - Default `[data-theme="zed-onedark"]`:
     - `--bg-canvas: #1e222a;`
     - `--bg-surface: #282c34;`
     - `--bg-chrome: #21252b;`
     - `--bg-elevated: #2c313c;`
     - `--bg-hover: #323842;`
     - `--border-subtle: #383e4a;`
     - `--border-strong: #4b5263;`
     - `--text-primary: #abb2bf;`
     - `--text-bright: #dcdfe4;`
     - `--text-muted: #7f848e;`
     - `--accent-blue: #61afef;`
     - `--accent-green: #98c379;`
     - `--accent-amber: #e5c07b;`
     - `--accent-red: #e06c75;`
     - `--accent-purple: #c678dd;`
     - `--accent-cyan: #56b6c2;`
   - Alternate `[data-theme="one-light"]`: clean light counterparts (e.g., `#fafafa` surface, `#f0f0f1` chrome, `#383a42` primary text, `#4078f2` blue, `#50a14f` green, `#c18401` amber, `#e45649` red).
   - `ThemeContext.tsx`: persists selected theme in `localStorage` (`caviar.theme`), sets `document.documentElement.dataset.theme`, defaults to `"zed-onedark"`.

3. **Collapsible Lateral Sidebar (`AppShell.tsx`)**:
   - Left sidebar with collapse toggle (persisted in `localStorage` `caviar.sidebar.collapsed`), width `220px` expanded / `56px` collapsed (icon-only with tooltips).
   - Navigation links:
     1. Dashboard (`/`)
     2. Action Needed (`/action-needed`) — reserves a badge slot for waiting-user count
     3. Workflows (`/workflows`)
     4. Jobs & History (`/jobs`)
     5. Finance (`/finance`)
     6. Packages (`/packages`)
     7. Settings (`/settings`)
   - Footer controls: Theme toggle button + Logout placeholder button.
   - Main content area fills remaining horizontal width smoothly from `768px` up to ultra-wide `3440px+` (no artificial narrow `max-w-4xl` wrapper that wastes ultra-wide monitors!).

## Edge Cases & Gotchas
- Keep Tailwind configuration simple (`@tailwindcss/vite` + `@import "tailwindcss";` in CSS).
- Ensure strict TypeScript (`"strict": true`, `"noUnusedLocals": true`, `"noUnusedParameters": true`) passes cleanly.

## Verification
```bash
cd web
npm install
npm run lint
npm run typecheck
npm run build
```
Once green, check off **M0.3** in `work/index.md`.
