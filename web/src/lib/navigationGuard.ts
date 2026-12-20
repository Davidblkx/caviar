// Asks before an in-app link drops unsaved work. `<BrowserRouter>` has no `useBlocker`, so the
// page with the work registers a guard and whatever navigates away checks it first (the toasts
// and dialogs that do are outside that page's tree, hence a module rather than a context).

import type { MouseEvent } from "react";

interface Guard {
  /** Paths under this one keep the work: going there needs no question. */
  within: string;
  confirm: () => boolean;
}

let guard: Guard | null = null;

/** Registers the guard and returns a function that removes it. */
export function setNavigationGuard(next: Guard): () => void {
  guard = next;
  return () => {
    if (guard === next) guard = null;
  };
}

/** Whether navigating to `to` may go ahead, asking the user if it would drop unsaved work. */
export function canLeave(to: string): boolean {
  const path = to.split(/[?#]/)[0] ?? "";
  if (!guard || path === guard.within || path.startsWith(`${guard.within}/`)) return true;
  return guard.confirm();
}

/** For a link's `onClick`. Returns whether the click goes ahead (a new browser tab always does). */
export function guardLinkClick(e: MouseEvent, to: string): boolean {
  if (e.ctrlKey || e.metaKey || e.shiftKey || e.altKey || canLeave(to)) return true;
  e.preventDefault();
  return false;
}
