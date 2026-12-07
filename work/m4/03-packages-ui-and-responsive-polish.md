# M4.3 — Package Tracking UI & Multi-Viewport / Theme Polish

## Goal
Build the Package Tracking screen (active vs delivered views, quick status transitions, invoice links, create/edit drawer) and perform a cohesive visual, theme, and viewport responsiveness pass across ultra-wide (`3440×1440`), standard (`1920×1080`), and minimum (`768×700`) screens.

## Prerequisites
- M4.2, M3.3, M3.4

## Files to Create / Modify
- **Modify**: `web/src/pages/PackagesPage.tsx` (and minor CSS/layout polish across existing pages where needed)
- **Create**:
  - `web/src/features/packages/PackageFormDrawer.tsx`
  - `web/src/features/packages/PackageCardOrRow.tsx`

## Detailed Specification

1. **Packages View (`PackagesPage.tsx`)**:
   - Top toggle tabs: **Active Deliveries** (`active_only=true`) vs **All / History** (including `Delivered` & `Cancelled`), plus User filter and search input (`description`, `provider`, `tracking_id`).
   - **+ Add Package** opens `PackageFormDrawer`:
     - `description` (required), `provider` (carrier/store, required), `tracking_id`, `url` (validated http/https), `status`, `expected_delivery` (date), `invoice_id` (searchable selector of recent invoices!), `user_id` (`Shared` or user), `notes`.
   - Each package row/card shows:
     - Description & Provider badge.
     - Tracking ID (monospace with one-click copy button) + external tracking URL link button when `url` is set.
     - Status selector dropdown (`Ordered` → `Shipped` → `InTransit` → `OutForDelivery` → `Delivered` → `Cancelled`) calling `POST /api/v1/packages/{id}/status`.
     - One-click **"Mark Delivered"** button on active packages.
     - Expected delivery / Delivered date + clickable **Invoice** badge (navigating to Finance → Invoices if linked).
     - Edit & Delete actions.

2. **Theme & Viewport Polish Pass**:
   - Audit every page (`Login`, `Dashboard`, `Action Needed`, `Workflows List`, `Workflow Studio`, `Jobs & History`, `Job Detail`, `Finance`, `Packages`, `Settings`) in BOTH **`zed-onedark`** and **`one-light`** themes:
     - Verify zero hard-coded hex colors that become unreadable in `one-light` (all colors come from `tokens.css` variables).
     - Verify horizontal table scroll containers & collapsible drawers keep every control visible and clickable at `768×700`.
     - Verify ultra-wide (`2560px+` / `3440px`) makes full horizontal use of screen space with clean spacing and zero awkward stretched single-column forms (cap form input max widths inside drawers/tabs while letting tables, grids, and the canvas expand naturally!).

## Verification
```bash
cd web
npm run lint
npm run typecheck
npm run build
```
Once green, check off **M4.3** in `work/index.md`.
